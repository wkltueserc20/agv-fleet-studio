use super::*;
use std::collections::HashMap;

pub(super) const VERSION: u32 = 1;
const DEFAULT_TIMEOUT_MS: u64 = 5_000;
static TIMEOUT_MS: OnceLock<u64> = OnceLock::new();

pub(super) fn configure() -> Result<(), String> {
    let value = match std::env::var("RCS_HEARTBEAT_TIMEOUT_MS") {
        Ok(value) => value
            .parse::<u64>()
            .ok()
            .filter(|n| (2_000..=60_000).contains(n))
            .ok_or("RCS_HEARTBEAT_TIMEOUT_MS must be an integer from 2000 to 60000")?,
        Err(std::env::VarError::NotPresent) => DEFAULT_TIMEOUT_MS,
        Err(error) => return Err(error.to_string()),
    };
    let _ = TIMEOUT_MS.set(value);
    Ok(())
}

fn timeout_ms() -> u64 {
    TIMEOUT_MS.get().copied().unwrap_or(DEFAULT_TIMEOUT_MS)
}

#[derive(Serialize, Deserialize)]
struct Report {
    vehicle_id: String,
    boot_id: String,
    version: u32,
    seq: u64,
    sample_at: u64,
    battery: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    battery_percent: Option<f64>,
    x: f64,
    y: f64,
    current_node: Option<String>,
    paused: bool,
    task_id: Option<String>,
    faulted: bool,
    #[serde(default)]
    charging: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    readiness: Option<readiness::Readiness>,
}

pub(super) struct Receipt {
    report: Report,
    received: Instant,
    received_at: u64,
}

pub(super) type Receipts = HashMap<String, Receipt>;

pub(super) fn send_loop(vehicle: Shared<Vehicle>) {
    thread::spawn(move || {
        let mut seq = 0u64;
        loop {
            let started = Instant::now();
            seq += 1;
            let report = {
                let vehicle = vehicle.lock().unwrap();
                Report {
                    vehicle_id: vehicle_id().into(),
                    boot_id: fleet_health::boot_id().into(),
                    version: VERSION,
                    seq,
                    sample_at: now(),
                    battery: vehicle.energy.whole_percent(),
                    battery_percent: Some(vehicle.energy.percent()),
                    x: vehicle.x,
                    y: vehicle.y,
                    current_node: navigation::at(vehicle.x, vehicle.y).map(str::to_owned),
                    paused: vehicle.paused,
                    task_id: vehicle
                        .active
                        .as_ref()
                        .map(|active| active.mission.task_id.clone()),
                    faulted: vehicle.execution_fault.is_some(),
                    charging: vehicle.charging.is_some(),
                    readiness: Some(vehicle.readiness),
                }
            };
            let _ = http(RCS, "POST", "/api/heartbeat", json!(report));
            // After an outage send the latest state, never a backlog of heartbeats.
            thread::sleep(Duration::from_secs(1).saturating_sub(started.elapsed()));
        }
    });
}

pub(super) fn receive(state: &Shared<RcsState>, request: &Request) -> Response {
    let report: Report = match parse(request) {
        Ok(report) => report,
        Err(response) => return response,
    };
    if vehicle_port(&report.vehicle_id).is_none() || request.source != report.vehicle_id {
        return error(403, "心跳來源與車號不符");
    }
    let received_at = now();
    if report.version != VERSION
        || report.seq == 0
        || report.battery > 100
        || report.battery_percent.is_some_and(|p| !(0.0..=100.0).contains(&p))
        || ![report.x, report.y]
            .into_iter()
            .all(|v| (0. ..=100.).contains(&v))
        || report.current_node.as_deref() != navigation::at(report.x, report.y)
        || report.sample_at > received_at.saturating_add(2_000)
        || received_at.saturating_sub(report.sample_at) >= timeout_ms()
    {
        return error(400, "心跳版本、時間或資料格式無效");
    }
    let mut state = state.lock().unwrap();
    if state.maps.custom_map_id().is_none() {
        let Some(current) = state
            .traffic
            .observations
            .iter()
            .find(|car| car["vehicle_id"] == report.vehicle_id)
        else {
            return error(409, "等待 RCS 核對車端啟動識別");
        };
        if current["telemetry_version"] != VERSION
            || current["boot_id"] != report.boot_id
            || current["reconnect_pending"] == true
        {
            return error(409, "等待 RCS 核對車端啟動識別");
        }
    }
    if let Some(previous) = state.heartbeats.get(&report.vehicle_id) {
        if previous.report.boot_id == report.boot_id && report.seq <= previous.report.seq {
            return ok(json!({"ok":true,"ignored":true,"seq":previous.report.seq}));
        }
    }
    let receipt = Receipt {
        report,
        received: Instant::now(),
        received_at,
    };
    let response = ok(
        json!({"ok":true,"seq":receipt.report.seq,"received_at":received_at,"timeout_ms":timeout_ms()}),
    );
    state
        .heartbeats
        .insert(receipt.report.vehicle_id.clone(), receipt);
    response
}

fn receipt<'a>(state: &'a RcsState, car: &Value) -> Option<&'a Receipt> {
    state
        .heartbeats
        .get(car["vehicle_id"].as_str()?)
        .filter(|receipt| car["boot_id"] == receipt.report.boot_id)
}

fn status(state: &RcsState, car: &Value) -> &'static str {
    if car["telemetry_version"].is_null() {
        return "POLL_ONLY";
    }
    if car["telemetry_version"] != VERSION {
        return "UNSUPPORTED";
    }
    match receipt(state, car) {
        None => "WAITING",
        Some(receipt) if receipt.received.elapsed() >= Duration::from_millis(timeout_ms()) => {
            "STALE"
        }
        Some(_) => "FRESH",
    }
}

pub(super) fn ready(state: &RcsState, car: &Value) -> bool {
    matches!(status(state, car), "FRESH" | "POLL_ONLY")
}

pub(super) fn waiting(car: &Value) -> bool {
    matches!(
        car["heartbeat_status"].as_str(),
        Some("WAITING" | "STALE" | "UNSUPPORTED")
    )
}

pub(super) fn decorate(state: &RcsState, car: &mut Value) {
    car["heartbeat_status"] = json!(status(state, car));
    car["heartbeat_timeout_ms"] = json!(timeout_ms());
    if let Some(receipt) = receipt(state, car) {
        car["heartbeat_at"] = json!(receipt.received_at);
        car["heartbeat_seq"] = json!(receipt.report.seq);
    }
}
