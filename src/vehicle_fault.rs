use super::*;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum FaultCode {
    DriveFault,
    LocalizationLost,
    BatteryDepleted,
}

impl FaultCode {
    fn label(self) -> &'static str {
        match self {
            Self::DriveFault => "DRIVE_FAULT · 驅動故障",
            Self::LocalizationLost => "LOCALIZATION_LOST · 定位失效",
            Self::BatteryDepleted => "BATTERY_DEPLETED · 電量耗盡",
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Fault {
    code: FaultCode,
    at: u64,
    x: f64,
    y: f64,
    node: Option<String>,
    road_edge: Option<(String, String)>,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "SCREAMING_SNAKE_CASE")]
enum SimulationAction {
    Trigger { task_id: String, code: FaultCode },
    Clear { task_id: String },
}

pub(super) fn simulate(shared: &Shared<Vehicle>, request: &Request) -> Response {
    let action: SimulationAction = match parse(request) {
        Ok(value) => value,
        Err(response) => return response,
    };
    let mut vehicle = shared.lock().unwrap();
    match action {
        SimulationAction::Trigger { task_id, code } => {
            if code == FaultCode::BatteryDepleted {
                return error(400, "電量耗盡由模擬耗電自動回報");
            }
            if let Some(event) = &vehicle.execution_fault {
                if event.task_id == task_id && event.fault.as_ref().is_some_and(|f| f.code == code)
                {
                    return ok(vehicle_json(&vehicle));
                }
                return error(409, "已有模擬故障待處理");
            }
            let Some(active) = vehicle
                .active
                .as_ref()
                .filter(|a| a.mission.task_id == task_id)
            else {
                return error(409, "目前執行中的任務已變更，請重新確認");
            };
            let seq = active.seq + 1;
            stop(&mut vehicle, task_id, seq, code);
        }
        SimulationAction::Clear { task_id } => {
            if vehicle.execution_fault.is_none()
                && vehicle
                    .last_task
                    .as_ref()
                    .is_some_and(|c| c.task_id == task_id && c.status == "FAULTED")
            {
                return ok(vehicle_json(&vehicle));
            }
            if !vehicle
                .execution_fault
                .as_ref()
                .is_some_and(|c| c.task_id == task_id)
            {
                return error(409, "待清除的故障任務已變更");
            }
            if !vehicle.pending.is_empty() {
                return error(409, "等待 RCS 保存故障回報後再清除");
            }
            vehicle.execution_fault = None;
            vehicle.phase = "模擬故障已清除，等待 RCS 核對位置與路權".into();
        }
    }
    ok(vehicle_json(&vehicle))
}

pub(super) fn battery_depleted(vehicle: &mut Vehicle, task_id: String, seq: u64) {
    stop(vehicle, task_id, seq, FaultCode::BatteryDepleted);
}

fn stop(vehicle: &mut Vehicle, task_id: String, seq: u64, code: FaultCode) {
    let fault = Fault {
        code,
        at: now(),
        x: vehicle.x,
        y: vehicle.y,
        node: navigation::at(vehicle.x, vehicle.y).map(str::to_owned),
        road_edge: vehicle.road_edge.clone(),
    };
    let event = Callback {
        task_id,
        vehicle_id: vehicle_id().into(),
        seq,
        status: "FAULTED".into(),
        progress: vehicle.progress,
        phase: code.label().into(),
        boot_id: Some(fleet_health::boot_id().into()),
        fault: Some(fault),
    };
    vehicle.phase = event.phase.clone();
    vehicle.active = None;
    vehicle.waiting_for = None;
    vehicle.last_task = Some(event.clone());
    vehicle.execution_fault = Some(event.clone());
    vehicle.pending.push_back(event);
}

pub(super) fn receive(state: &mut RcsState, index: usize, event: &Callback) -> Response {
    let Some(fault) = event.fault.as_ref() else {
        return error(400, "FAULTED 須包含故障資料");
    };
    if event.seq == 0
        || fault.at == 0
        || ![fault.x, fault.y]
            .into_iter()
            .all(|v| (0. ..=100.).contains(&v))
        || fault.node.as_deref() != navigation::at(fault.x, fault.y)
        || fault
            .road_edge
            .as_ref()
            .is_some_and(|(a, b)| !navigation::legal(a, b))
    {
        return error(400, "故障位置、路段或回報序號無效");
    }
    let task = &mut state.tasks[index];
    if task.execution_fault.is_some()
        || event.seq <= task.last_seq
        || matches!(task.status.as_str(), "FAILED" | "CANCELED" | "COMPLETED")
    {
        // A previous save may have failed after the state was updated in memory.
        return acknowledge(state, true);
    }
    if !state.traffic.observations.iter().any(|v| {
        v["vehicle_id"] == event.vehicle_id
            && event.boot_id.as_deref().is_some()
            && v["boot_id"].as_str() == event.boot_id.as_deref()
    }) {
        return error(409, "故障回報的車端啟動識別無法核對");
    }
    let at = now();
    task.status = "INTERRUPTED".into();
    task.phase = "車端執行故障，等待人工確認".into();
    task.note = format!(
        "{} {}，保留作業用車與未確認路權。",
        event.vehicle_id,
        fault.code.label()
    );
    task.updated_at = at;
    task.timing.accepted_at.get_or_insert(at);
    task.timing.interrupted_at.get_or_insert(at);
    task.last_seq = event.seq;
    task.progress = event.progress;
    task.wait_reason = None;
    task.wait_since = None;
    task.execution_fault = Some(fault.clone());
    log_event(
        state,
        &event.task_id,
        &format!("{} {}", event.vehicle_id, fault.code.label()),
    );
    save(state);
    if state.storage_error.is_some() {
        return error(503, "故障回報尚未保存");
    }
    ok(json!({"ok":true}))
}

fn acknowledge(state: &mut RcsState, ignored: bool) -> Response {
    if state.storage_error.is_some() {
        save(state);
    }
    if state.storage_error.is_some() {
        return error(503, "故障回報尚未保存");
    }
    ok(json!({"ok":true,"ignored":ignored}))
}

pub(super) fn reason(car: &Value) -> Option<String> {
    let code = car["execution_fault"]["fault"]["code"].as_str()?;
    Some(format!("原車執行故障 [{code}]，等待人工核對"))
}
