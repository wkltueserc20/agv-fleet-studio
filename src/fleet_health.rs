//! RCS connection checks. Retain a disconnected vehicle's last trusted position.
use super::*;

const STALE_MS: u64 = 5000;

pub fn boot_id() -> &'static str {
    static BOOT: OnceLock<String> = OnceLock::new();
    BOOT.get_or_init(|| uuid::Uuid::new_v4().to_string())
}

pub fn fresh(car: &Value) -> bool {
    car["online"] == true
        && car["sample_at"]
            .as_u64()
            .is_some_and(|at| now().saturating_sub(at) <= STALE_MS)
}

fn observation<'a>(s: &'a RcsState, id: &str) -> Option<&'a Value> {
    s.traffic
        .observations
        .iter()
        .find(|v| v["vehicle_id"] == id)
}

fn unresolved(s: &RcsState, id: &str) -> bool {
    let reviewed = observation(s, id)
        .and_then(|v| v["reconciled_at"].as_u64())
        .unwrap_or(0);
    s.charging.reserved(id) || s.job_locks.iter().any(|l| l.vehicle_id == id)
        || s.roads.leases.iter().any(|l| l.vehicle_id == id)
        || s.traffic.leases.iter().any(|l| l.vehicle_id == id)
        || s.tasks.iter().any(|t| {
            t.assigned_vehicle.as_deref() == Some(id)
                && (matches!(t.status.as_str(), "DISPATCHING" | "RUNNING")
                    || t.status == "INTERRUPTED" && t.updated_at > reviewed)
        })
}

pub fn session_matches(s: &RcsState, car: &Value) -> bool {
    car["vehicle_id"].as_str().is_some_and(|id| {
        observation(s, id).is_some_and(|old| {
            old["boot_id"].as_str().is_some()
                && old["boot_id"] == car["boot_id"]
                && old["reconnect_pending"] != true
        })
    })
}

fn idle_at_node(car: &Value) -> bool {
    car["execution_fault"].is_null()
        && car["active"].is_null()
        && car["charging"].is_null()
        && car["road_edge"].is_null()
        && car["pending_callbacks"] == 0
        && car["current_node"]
            .as_str()
            .and_then(navigation::xy)
            .is_some_and(|(x, y)| car["x"].as_f64() == Some(x) && car["y"].as_f64() == Some(y))
}

pub fn observe(s: &mut RcsState, fleet: &[Value]) {
    let mut changed = false;
    for car in fleet {
        let Some(id) = car["vehicle_id"].as_str() else {
            continue;
        };
        let old = observation(s, id).cloned();
        if !fresh(car) {
            if old.as_ref().is_some_and(|v| v["online"] == true) {
                changed = true;
            }
            s.traffic
                .refresh(&[json!({"vehicle_id":id,"online":false,"error":car["error"]})]);
            continue;
        }
        if session_matches(s, car) {
            changed |= old.as_ref().is_some_and(|v| v["online"] != true);
            s.traffic.refresh(std::slice::from_ref(car));
            continue;
        }
        // Old databases have no boot ID. Establish a baseline when no resources
        // need reconciliation; otherwise treat it like an unverified restart.
        let first = old
            .as_ref()
            .is_none_or(|v| v["boot_id"].is_null() && v["reconnect_pending"] != true);
        let same_node = old
            .as_ref()
            .is_some_and(|v| v["current_node"] == car["current_node"]);
        if car["boot_id"].is_string()
            && idle_at_node(car)
            && (first || same_node)
            && !unresolved(s, id)
        {
            accept(s, car);
            changed = true;
            continue;
        }
        let mut retained = old.unwrap_or_else(|| json!({"vehicle_id":id,"port":car["port"]}));
        let newly_pending = retained["reconnect_pending"] != true;
        retained["online"] = json!(false);
        retained["reconnect_pending"] = json!(true);
        let candidate = if idle_at_node(car) {
            car["current_node"].clone()
        } else {
            Value::Null
        };
        changed |= retained["reconnect_node"] != candidate;
        retained["reconnect_node"] = candidate;
        retained["error"] = json!("車端重啟或啟動身分未確認，保留最後位置與資源");
        replace_observation(s, retained);
        let mut interrupted = vec![];
        for task in &mut s.tasks {
            if task.assigned_vehicle.as_deref() == Some(id)
                && !is_map_task_id(&task.id)
                && matches!(task.status.as_str(), "DISPATCHING" | "RUNNING")
            {
                task.status = "INTERRUPTED".into();
                task.phase = "車端重啟，待人工核對".into();
                task.note = "車端啟動身分改變，保留任務及交管預約；請核對原任務與實際車況。".into();
                task.updated_at = now();
                task.timing.interrupted_at = Some(task.updated_at);
                interrupted.push(task.id.clone());
            }
        }
        changed |= newly_pending || !interrupted.is_empty();
        for task_id in interrupted {
            log_event(s, &task_id, "車端重啟，原任務中斷待確認，未釋放預約");
        }
    }
    if changed {
        save(s);
    }
}

fn replace_observation(s: &mut RcsState, car: Value) {
    if let Some(old) = s
        .traffic
        .observations
        .iter_mut()
        .find(|v| v["vehicle_id"] == car["vehicle_id"])
    {
        *old = car;
    } else {
        s.traffic.observations.push(car);
    }
}

pub fn accept(s: &mut RcsState, car: &Value) {
    let mut car = car.clone();
    if car["reconciled_at"].is_null() {
        car["reconciled_at"] = car["vehicle_id"]
            .as_str()
            .and_then(|id| observation(s, id))
            .map(|previous| previous["reconciled_at"].clone())
            .unwrap_or(Value::Null);
    }
    car["observed_at"] = car["sample_at"].clone();
    car["reconnect_pending"] = json!(false);
    replace_observation(s, car);
}

pub fn reconcile(s: &mut RcsState, car: &Value) {
    let mut confirmed = car.clone();
    confirmed["reconciled_at"] = json!(now());
    accept(s, &confirmed);
}

pub fn movement_ready(s: &RcsState, car: &Value) -> bool {
    fresh(car)
        && session_matches(s, car)
        && heartbeat::ready(s,car)
        && idle_at_node(car)
        && car["paused"] == false
        && !s.tasks.iter().any(|t| {
            t.status == "INTERRUPTED"
                && t.assigned_vehicle.as_deref() == car["vehicle_id"].as_str()
                && t.updated_at
                    > observation(s, car["vehicle_id"].as_str().unwrap_or(""))
                        .and_then(|v| v["reconciled_at"].as_u64())
                        .unwrap_or(0)
        })
}

pub fn reason(s: &RcsState, car: &Value) -> (&'static str, &'static str) {
    let id = car["vehicle_id"].as_str().unwrap_or("");
    if car["reconnect_pending"] == true || (car["online"] == true && !session_matches(s, car)) {
        return ("RECONNECT_REVIEW", "車端重啟，等待重新核對");
    }
    if car["online"] != true {
        return ("OFFLINE", "車端離線，保留最後有效車況");
    }
    if !fresh(car) {
        return ("STALE", "車況超過 5 秒未更新");
    }
    if !heartbeat::ready(s,car) {
        return ("HEARTBEAT_UNAVAILABLE", "車況心跳未建立、逾時或版本不符");
    }
    if !car["execution_fault"].is_null() {
        return ("FAULTED", "車端故障，等候人工確認");
    }
    if let Some(block)=readiness::condition(car,false).or_else(||s.charging.reason(car)) {
        return block;
    }
    if car["paused"] != false {
        return ("PAUSED", "車端已暫停");
    }
    if !car["active"].is_null() {
        return ("BUSY", "車端有執行中的任務");
    }
    if car["pending_callbacks"] != 0 {
        return ("CALLBACK_PENDING", "等待車端補送回報");
    }
    if unresolved(s, id) {
        return ("RESERVED", "原任務或交管資源尚有保留");
    }
    if !idle_at_node(car) {
        return ("POSITION_UNKNOWN", "車輛未確認停在有效節點");
    }
    if s.storage_error.is_some() {
        return ("STORAGE_ERROR", "RCS 儲存異常");
    }
    if !s.auto_dispatch {
        return ("DISPATCH_PAUSED", "RCS 已暫停新任務派發");
    }
    ("READY", "可派車")
}

pub fn view(s: &RcsState) -> Vec<Value> {
    crate::fleet_config::active_vehicles()
        .into_iter()
        .map(|cfg| {
            let id = cfg.vehicle_id.as_str();
            let port = cfg.port;
            let mut car = observation(s, id)
                .cloned()
                .unwrap_or_else(|| json!({"vehicle_id":id,"port":port,"host":cfg.host,"color":cfg.color,"fleet_mode":cfg.mode,"mode":if cfg.mode=="REAL"{"REAL_AGV"}else{"SIMULATION"},"online":false}));
            car["host"] = json!(cfg.host);
            car["color"] = json!(cfg.color);
            car["fleet_mode"] = json!(cfg.mode);
            let (code, message) = reason(s, &car);
            heartbeat::decorate(s,&mut car);
            car["dispatch_eligible"] = json!(code == "READY");
            car["dispatch_reason"] = json!(message);
            car["dispatch_code"] = json!(code);
            car["last_valid_at"] = car["observed_at"].clone();
            if code == "STALE" {
                car["online"] = json!(false);
            }
            car
        })
        .collect()
}

pub fn confirm(shared: &Shared<RcsState>, r: &Request) -> Response {
    let input: Value = match parse(r) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let (Some(id), Some(node)) = (
        input["vehicle_id"].as_str(),
        input["confirmed_node"].as_str(),
    ) else {
        return error(400, "請提供車號及已核對點位");
    };
    if vehicle_port(id).is_none() || input["confirmed"] != true {
        return error(400, "請確認車號與本機模擬位置");
    }
    let fleet = fleet_states();
    let mut s = shared.lock().unwrap();
    if s.storage_error.is_some() {
        return error(503, "RCS 儲存異常");
    }
    if unresolved(&s, id) {
        return error(409, "仍有相關任務、作業鎖或交管保留，請先完成原作業對帳");
    }
    let Some(car) = fleet.iter().find(|v| {
        v["vehicle_id"] == id
            && fresh(v)
            && v["boot_id"].is_string()
            && idle_at_node(v)
            && v["current_node"] == node
    }) else {
        return error(409, "原車須已連線、停止於已核對點位，且回報已送完");
    };
    if !observation(&s, id).is_some_and(|v| v["reconnect_pending"] == true) {
        return error(409, "此車目前沒有待核對的重連");
    }
    if s.traffic.observations.iter().any(|v| {
        v["vehicle_id"] != id && (v["current_node"] == node || v["reconnect_node"] == node)
    }) || !s.roads.conflict(&[node.into()], id).is_empty()
        || s.traffic
            .leases
            .iter()
            .any(|l| l.node == node && l.vehicle_id != id)
    {
        return error(409, "點位或道路仍由另一台車占用或保留");
    }
    accept(&mut s, car);
    log_event(
        &mut s,
        "SYSTEM",
        &format!("{id} 重連位置已由操作員核對：{node}"),
    );
    save(&mut s);
    if s.storage_error.is_some() {
        return error(503, "確認尚未保存");
    }
    ok(json!({"vehicle_id":id,"confirmed_node":node,"verified":true}))
}
