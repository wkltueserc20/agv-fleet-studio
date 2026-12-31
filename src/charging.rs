use super::*;

const STATIONS: [&str; 2] = ["CHG1", "CHG2"];
const EXIT_POINTS: [&str; 8] = ["P1", "P2", "P3", "I1", "I2", "HOME", "S1", "S2"];

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Policy {
    pub forced_below: u8,
    pub general_below: u8,
    pub target: u8,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            forced_below: 20,
            general_below: 35,
            target: 80,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum Stage {
    ToCharger,
    Charging,
    Leaving,
    Review,
}

#[derive(Clone, Serialize, Deserialize)]
struct Cycle {
    id: String,
    vehicle_id: String,
    boot_id: String,
    station: String,
    target: u8,
    stage: Stage,
    task_id: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Charging {
    pub policy: Policy,
    cycles: Vec<Cycle>,
    forced: Vec<String>,
}

impl Charging {
    pub fn reserved(&self, id: &str) -> bool {
        self.cycles.iter().any(|cycle| cycle.vehicle_id == id)
    }

    pub fn owns_move(&self, task: &Task, car: &Value) -> bool {
        self.cycles.iter().any(|c| {
            car["vehicle_id"] == c.vehicle_id
                && c.task_id.as_deref() == Some(task.id.as_str())
                && matches!(c.stage, Stage::ToCharger | Stage::Leaving)
        })
    }

    pub fn blocked_new(&self, car: &Value) -> bool {
        car["vehicle_id"]
            .as_str()
            .is_some_and(|id| self.reserved(id) || self.forced.iter().any(|v| v == id))
            || readiness::low_battery(car, self.policy.forced_below).is_some()
    }

    pub fn reason(&self, car: &Value) -> Option<readiness::Block> {
        let id = car["vehicle_id"].as_str()?;
        if let Some(cycle) = self.cycles.iter().find(|c| c.vehicle_id == id) {
            return Some(match cycle.stage {
                Stage::ToCharger => ("TO_CHARGER", "前往充電站"),
                Stage::Charging => ("CHARGING", "正在充電或等候充電條件"),
                Stage::Leaving => ("LEAVING_CHARGER", "充電完成，等待駛離充電站"),
                Stage::Review => ("CHARGE_REVIEW", "回充待人工核對，保留充電站"),
            });
        }
        if self.forced.iter().any(|v| v == id) {
            return Some(("FORCED_CHARGE", "強制回充：等待作業結束或可用充電站"));
        }
        readiness::low_battery(car, self.policy.forced_below)
    }

    pub fn view(&self) -> Value {
        json!({"policy":self.policy,"cycles":self.cycles,"forced":self.forced})
    }

    pub fn can_recover(&self, id: &str) -> bool {
        self.cycles
            .iter()
            .filter(|c| c.vehicle_id == id)
            .all(|c| c.stage == Stage::Review)
    }

    pub fn recover(&mut self, id: &str) {
        self.cycles.retain(|c| c.vehicle_id != id);
    }
}

pub(super) fn policy(shared: &Shared<RcsState>, r: &Request) -> Response {
    let mut state = shared.lock().unwrap();
    if r.method == "GET" {
        return ok(state.charging.view());
    }
    let p: Policy = match parse(r) {
        Ok(v) => v,
        Err(e) => return e,
    };
    if p.forced_below == 0
        || p.forced_below >= p.general_below
        || p.general_below >= p.target
        || p.target > 100
    {
        return error(400, "請設定 0 < 強制門檻 < 一般門檻 < 完成目標 ≤ 100");
    }
    if state.storage_error.is_some() {
        return error(503, "RCS 儲存異常");
    }
    let old = state.charging.policy;
    state.charging.policy = p;
    save(&mut state);
    if state.storage_error.is_some() {
        state.charging.policy = old;
        return error(503, "充電設定未保存");
    }
    ok(state.charging.view())
}

pub(super) fn needs_demand_check(state: &RcsState, fleet: &[Value]) -> bool {
    state.auto_dispatch
        && fleet.iter().any(|car| {
            car["battery"].as_u64().is_some_and(|b| {
                b >= u64::from(state.charging.policy.forced_below)
                    && b < u64::from(state.charging.policy.general_below)
            }) && !state.charging.blocked_new(car)
                && fleet_health::movement_ready(state, car)
        })
}

pub(super) fn demand_clear() -> bool {
    http(workflow::WCS, "GET", "/api/charging-demand", Value::Null)
        .is_ok_and(|v| v["pending"] == false)
}

pub(super) fn plan(
    state: &mut RcsState,
    fleet: &[Value],
    allow_general: bool,
) -> Vec<(u16, Value)> {
    if state.storage_error.is_some() {
        return vec![];
    }
    let mut changed = false;
    for car in fleet {
        let Some(id) = car["vehicle_id"].as_str() else {
            continue;
        };
        if fleet_health::fresh(car)
            && fleet_health::session_matches(state, car)
            && battery(car).is_some_and(|b| b < state.charging.policy.forced_below)
            && !state.charging.forced.iter().any(|v| v == id)
        {
            state.charging.forced.push(id.into());
            changed = true;
        }
    }
    let mut starts = vec![];
    for index in (0..state.charging.cycles.len()).rev() {
        let mut cycle = state.charging.cycles[index].clone();
        let Some(car) = fleet.iter().find(|v| v["vehicle_id"] == cycle.vehicle_id) else {
            continue;
        };
        let status = cycle
            .task_id
            .as_deref()
            .and_then(|id| state.tasks.iter().find(|t| t.id == id))
            .map(|t| t.status.as_str());
        if car["online"] == true && car["boot_id"] != cycle.boot_id
            || matches!(status, Some("FAILED" | "CANCELED" | "INTERRUPTED"))
        {
            if cycle.stage != Stage::Review {
                cycle.stage = Stage::Review;
                state.charging.cycles[index] = cycle;
                changed = true;
            }
            continue;
        }
        if !fleet_health::fresh(car)
            || !fleet_health::session_matches(state, car)
            || !heartbeat::ready(state, car)
        {
            continue;
        }
        let stopped =
            car["active"].is_null() && car["road_edge"].is_null() && car["pending_callbacks"] == 0;
        match cycle.stage {
            Stage::ToCharger
                if status == Some("COMPLETED")
                    && stopped
                    && car["current_node"] == cycle.station =>
            {
                cycle.stage = Stage::Charging;
                cycle.task_id = None;
            }
            Stage::Charging if stopped && car["current_node"] == cycle.station => {
                if !can_move(state, car) || !state.auto_dispatch || !car["charging"].is_null() {
                    continue;
                }
                let exit = choose_station(
                    state,
                    &cycle.station,
                    &cycle.vehicle_id,
                    &EXIT_POINTS,
                    100.0,
                );
                let target = exit.map_or(cycle.target, |(_, spent)| {
                    let departure = f64::from(state.charging.policy.general_below) + spent;
                    cycle.target.max(departure.ceil().min(100.0) as u8)
                });
                let Some(level) = battery(car) else {
                    continue;
                };
                if level < target {
                    starts.push((vehicle_port(&cycle.vehicle_id).unwrap(),
                        json!({"session":cycle.id,"station":cycle.station,"target":target,"boot_id":cycle.boot_id})));
                    continue;
                }
                let Some((exit, _)) = exit.filter(|_| state.tasks.len() < 10000) else {
                    continue;
                };
                cycle.task_id = Some(add_move(state, &cycle, &cycle.station, exit, "離開充電站"));
                cycle.stage = Stage::Leaving;
            }
            Stage::Leaving
                if status == Some("COMPLETED")
                    && stopped
                    && car["current_node"].is_string()
                    && car["current_node"] != cycle.station =>
            {
                state.traffic.leases.retain(|l| l.task_id != cycle.id);
                state.charging.cycles.remove(index);
                // The recorded departure was issued only after target was reached at the dock.
                state.charging.forced.retain(|id| id != &cycle.vehicle_id);
                log_event(
                    state,
                    "SYSTEM",
                    &format!("{} 已駛離 {}，釋放充電站", cycle.vehicle_id, cycle.station),
                );
                changed = true;
                continue;
            }
            _ => continue,
        }
        state.charging.cycles[index] = cycle;
        changed = true;
    }
    if state.auto_dispatch {
        let pending = state
            .tasks
            .iter()
            .any(|t| t.status == "QUEUED" && !t.charge_move);
        for force in [true, false] {
            if !force && (!allow_general || pending) {
                break;
            }
            for car in fleet {
                let (Some(id), Some(from), Some(boot), Some(level)) = (
                    car["vehicle_id"].as_str(),
                    traffic::location(car),
                    car["boot_id"].as_str(),
                    battery(car),
                ) else {
                    continue;
                };
                let forced = state.charging.forced.iter().any(|v| v == id);
                if forced != force
                    || !force && level >= state.charging.policy.general_below
                    || state.charging.reserved(id)
                    || state.tasks.len() >= 10000
                    || !idle_for_charge(state, car, id)
                {
                    continue;
                }
                let available = car["battery_percent"].as_f64().unwrap_or(f64::from(level));
                let Some((station, _)) = choose_station(state, from, id, &STATIONS, available)
                else {
                    continue;
                };
                let mut cycle = Cycle {
                    id: format!("CHG-{}", uuid::Uuid::new_v4()),
                    vehicle_id: id.into(),
                    boot_id: boot.into(),
                    station: station.into(),
                    target: state.charging.policy.target,
                    stage: Stage::Charging,
                    task_id: None,
                };
                state.traffic.leases.push(traffic::Lease {
                    node: station.into(),
                    vehicle_id: id.into(),
                    task_id: cycle.id.clone(),
                    stage: "charger".into(),
                    at: now(),
                });
                if from != station {
                    cycle.stage = Stage::ToCharger;
                    cycle.task_id = Some(add_move(state, &cycle, from, station, "前往充電站"));
                }
                log_event(
                    state,
                    "SYSTEM",
                    &format!(
                        "{id} 預約 {station}，{}",
                        if forced {
                            "強制回充"
                        } else {
                            "一般回充"
                        }
                    ),
                );
                state.charging.cycles.push(cycle);
                changed = true;
            }
        }
    }
    if changed {
        save(state);
    }
    if state.storage_error.is_some() {
        vec![]
    } else {
        starts
    }
}

fn battery(car: &Value) -> Option<u8> {
    car["battery"]
        .as_u64()
        .filter(|v| *v <= 100)
        .map(|v| v as u8)
}

fn can_move(state: &RcsState, car: &Value) -> bool {
    fleet_health::movement_ready(state, car) && readiness::condition(car, false).is_none()
}

fn idle_for_charge(state: &RcsState, car: &Value, id: &str) -> bool {
    can_move(state, car)
        && !state.job_locks.iter().any(|lock| lock.vehicle_id == id)
        && !state
            .roads
            .leases
            .iter()
            .any(|lease| lease.vehicle_id == id)
        && !state
            .traffic
            .leases
            .iter()
            .any(|lease| lease.vehicle_id == id)
        && !state
            .tasks
            .iter()
            .any(|t| !terminal(&t.status) && t.assigned_vehicle.as_deref() == Some(id))
}

fn choose_station<'a>(
    state: &RcsState,
    from: &str,
    id: &str,
    points: &[&'a str],
    available: f64,
) -> Option<(&'a str, f64)> {
    points
        .iter()
        .copied()
        .filter(|target| {
            state.traffic.blockers(target, id).is_empty()
                && state.roads.conflict(&[(*target).into()], id).is_empty()
                && !state
                    .charging
                    .cycles
                    .iter()
                    .any(|c| c.station == *target && c.vehicle_id != id)
        })
        .filter_map(|target| {
            let path = navigation::route_for_vehicle(state, from, target, id)?;
            if !state.roads.conflict(&path, id).is_empty() {
                return None;
            }
            let spent = path
                .windows(2)
                .map(|pair| navigation::length(&pair[0], &pair[1]))
                .sum::<f64>()
                * energy::USE_PER_UNIT;
            (from == target || spent < available).then_some((target, spent))
        })
        .min_by(|(_, a), (_, b)| a.total_cmp(b))
}

fn add_move(state: &mut RcsState, cycle: &Cycle, from: &str, to: &str, phase: &str) -> String {
    let id = format!(
        "{}-{}",
        cycle.id,
        if to == cycle.station { "IN" } else { "OUT" }
    );
    let at = now();
    state.tasks.push(Task {
        id: id.clone(),
        kind: "MOVE".into(),
        priority: "URGENT".into(),
        request_id: id.clone(),
        from: from.into(),
        to: to.into(),
        status: "QUEUED".into(),
        progress: 0,
        phase: phase.into(),
        created_at: at,
        updated_at: at,
        note: phase.into(),
        last_seq: 0,
        charge_move: true,
        allow_loaded: false,
        execution_fault: None,
        dispatch_issue: None,
        job_id: None,
        parent_task: None,
        assigned_vehicle: None,
        requested_vehicle: Some(cycle.vehicle_id.clone()),
        wait_reason: None,
        wait_since: None,
        timing: TaskTiming::default(),
        routes: vec![],
        created_by: Some("SYSTEM:RCS".into()),
        canceled_by: None,
    });
    id
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct OnboardCharge {
    session: String,
    station: String,
    target: u8,
    boot_id: String,
}

pub(super) fn start(vehicle: &Shared<Vehicle>, r: &Request) -> Response {
    if r.source != "rcs" {
        return error(403, "充電指令只接受 RCS");
    }
    let command: OnboardCharge = match parse(r) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let mut car = vehicle.lock().unwrap();
    if !STATIONS.contains(&command.station.as_str())
        || command.target == 0
        || command.target > 100
        || command.boot_id != fleet_health::boot_id()
        || navigation::at(car.x, car.y) != Some(command.station.as_str())
        || car.active.is_some()
        || car.road_edge.is_some()
        || car.paused
        || !car.pending.is_empty()
        || car.execution_fault.is_some()
        || car.readiness.condition(false).is_some()
    {
        return error(409, "充電站位置或車況尚未確認");
    }
    if car.charging.as_ref().is_some_and(|c| c != &command) {
        return error(409, "已有其他充電週期");
    }
    if car.energy.whole_percent() < command.target {
        car.charging = Some(command);
        car.phase = "模擬充電中".into();
    }
    ok(vehicle_json(&car))
}

pub(super) fn step(car: &mut Vehicle) {
    let Some(charge) = &car.charging else {
        return;
    };
    if car.paused || car.readiness.condition(false).is_some() {
        return;
    }
    if car.energy.charge(charge.target) {
        car.charging = None;
        car.phase = "充電完成，等待離站".into();
    }
}
