use super::*;
use std::time::Instant;

pub(super) const VEHICLE: &str = "CT-SIM-01";
const VEHICLE_PATH: &str = "/api/sim/map";
const SPEED_MM_PER_SECOND: f64 = 500.0;
const MAX_PATH: usize = 512;
type Point = (String, f64, f64);

static SIM_SPEED: OnceLock<Mutex<f64>> = OnceLock::new();
pub(crate) fn sim_speed() -> f64 {
    *SIM_SPEED.get_or_init(|| Mutex::new(1.0)).lock().unwrap()
}
fn set_sim_speed(multiplier: f64) -> f64 {
    let clamped = if multiplier <= 0.5 {
        0.5
    } else if multiplier >= 4.0 {
        4.0
    } else if (multiplier - 2.0).abs() < 0.5 {
        2.0
    } else {
        1.0
    };
    *SIM_SPEED.get_or_init(|| Mutex::new(1.0)).lock().unwrap() = clamped;
    clamped
}
fn effective_speed() -> f64 {
    SPEED_MM_PER_SECOND * sim_speed()
}

pub(crate) fn deadlocks(state: &RcsState) -> Vec<Value> {
    let t = now();
    state
        .tasks
        .iter()
        .filter(|tk| {
            is_map_task_id(&tk.id)
                && tk.status == "QUEUED"
                && !tk
                    .wait_reason
                    .as_deref()
                    .unwrap_or("")
                    .contains("（ECS）")
                && !tk
                    .wait_reason
                    .as_deref()
                    .unwrap_or("")
                    .contains("目前 ECS")
        })
        .filter_map(|tk| {
            let since = tk.wait_since.unwrap_or(tk.created_at);
            let wait_ms = t.saturating_sub(since);
            let threshold = if tk.assigned_vehicle.is_some() { 15_000 } else { 30_000 };
            if wait_ms >= threshold {
                Some(json!({
                    "task_id": tk.id,
                    "vehicle_id": tk.assigned_vehicle.as_deref().unwrap_or("尚未派車"),
                    "from": tk.from,
                    "to": tk.to,
                    "priority": tk.priority,
                    "waiting_sec": wait_ms / 1000,
                    "reason": tk.wait_reason.as_deref().unwrap_or(&tk.phase),
                }))
            } else {
                None
            }
        })
        .collect()
}

#[derive(Deserialize)]
struct RequestMove {
    version: u64,
    revision: u64,
    request_id: String,
    #[serde(default)]
    task_id: Option<String>,
    #[serde(default)]
    vehicle_id: Option<String>,
    #[serde(default)]
    priority: Option<String>,
    #[serde(flatten)]
    action: Action,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum Action {
    Move { target: String },
    Transport { from: String, to: String },
    Cancel,
    Fault { #[serde(default)] reason: Option<String> },
    Recover,
    Reset,
    Speed { speed: f64 },
    SetBattery { battery: f64 },
    ClearCargo,
    PrepEcs { ready: Vec<String>, empty: Vec<String> },
    UnlockDeadlock,
    ResetEnv,
}

#[derive(Serialize, Deserialize, PartialEq)]
struct Command {
    id: String,
    #[serde(default)]
    task_id: Option<String>,
    version: u64,
    revision: u64,
    expected: Option<String>,
    path: Vec<Point>,
    reset: bool,
    map: Option<Graph>,
    #[serde(default)]
    pickup_index: Option<usize>,
    #[serde(default)]
    charging_tags: Option<BTreeSet<String>>,
    #[serde(default)]
    cancel: bool,
    #[serde(default)]
    fault: Option<String>,
    #[serde(default)]
    speed_multiplier: Option<f64>,
    #[serde(default)]
    set_battery: Option<f64>,
    #[serde(default)]
    carry_loaded: bool,
    #[serde(default)]
    clear_cargo: bool,
}

struct Run {
    command: Command,
    started: Instant,
    started_at: u64,
    cumulative: Vec<f64>,
    loaded: Option<Graph>,
    start_battery: f64,
    charging_tags: BTreeSet<String>,
    initial_loaded: bool,
    covered_offset_mm: f64,
    charge_offset_secs: f64,
}

static MOTION: OnceLock<Mutex<Option<Run>>> = OnceLock::new();
static LAST_MILESTONE: OnceLock<Mutex<(String, String, bool, u64)>> = OnceLock::new();

pub(crate) fn vehicle_live_sample() -> Option<Value> {
    let guard = MOTION.get_or_init(|| Mutex::new(None)).lock().ok()?;
    let run = guard.as_ref()?;
    Some(run.sample())
}

pub(crate) fn poll_vehicle_milestone() -> Option<Value> {
    let (sample, formal_task_id) = {
        let guard = MOTION.get_or_init(|| Mutex::new(None)).lock().ok()?;
        let run = guard.as_ref()?;
        if run.command.reset || run.command.id.is_empty() {
            return None;
        }
        (run.sample(), run.command.task_id.clone())
    };
    let cmd_id = sample["id"].as_str()?.to_owned();
    let report_task_id = formal_task_id.unwrap_or_else(|| cmd_id.clone());
    let raw_status = sample["status"].as_str()?;
    let mapped_status = match raw_status {
        "MOVING" => "RUNNING",
        "ARRIVED" => "COMPLETED",
        "CANCELED" => "CANCELED",
        "FAULTED" => "FAULTED",
        _ => return None,
    };
    let loaded = sample["loaded"].as_bool().unwrap_or(false);
    let seq = {
        let mut last = LAST_MILESTONE
            .get_or_init(|| Mutex::new((String::new(), String::new(), false, 0)))
            .lock()
            .ok()?;
        if last.0 == cmd_id && last.1 == mapped_status && last.2 == loaded {
            return None;
        }
        let next_seq = if last.0 == cmd_id { last.3 + 1 } else { 1 };
        *last = (cmd_id.clone(), mapped_status.to_owned(), loaded, next_seq);
        next_seq
    };
    let progress = sample["progress"].as_f64().unwrap_or(0.0).round().clamp(0.0, 100.0) as u32;
    let phase = sample["phase"].as_str().unwrap_or("執行中（場域模擬）");
    let fault = if mapped_status == "FAULTED" {
        Some(json!({
            "code": "MAP_SIM_FAULT",
            "at": now(),
            "x": sample["x"].as_f64().unwrap_or(0.0),
            "y": sample["y"].as_f64().unwrap_or(0.0),
            "node": sample["current_node"].as_str(),
            "road_edge": Value::Null,
        }))
    } else {
        None
    };
    Some(json!({
        "task_id": report_task_id,
        "vehicle_id": vehicle_id(),
        "seq": seq,
        "status": mapped_status,
        "progress": progress,
        "phase": phase,
        "fault": fault,
    }))
}
const BATTERY_DRAIN_PER_MM: f64 = 0.0004;
const BATTERY_CHARGE_PER_SEC: f64 = 2.5;
const DEFAULT_MAP_BATTERY: f64 = 85.0;

fn distance(a: &Point, b: &Point) -> f64 {
    (b.1 - a.1).hypot(b.2 - a.2)
}

impl Run {
    fn new(
        command: Command,
        loaded: Option<Graph>,
        start_battery: f64,
        charging_tags: BTreeSet<String>,
    ) -> Self {
        let mut cumulative = vec![0.0];
        for part in command.path.windows(2) {
            cumulative.push(cumulative.last().unwrap() + distance(&part[0], &part[1]));
        }
        let initial_loaded = command.carry_loaded;
        Self {
            command,
            started: Instant::now(),
            started_at: now(),
            cumulative,
            loaded,
            start_battery,
            charging_tags,
            initial_loaded,
            covered_offset_mm: 0.0,
            charge_offset_secs: 0.0,
        }
    }

    fn freeze_progress(&mut self) {
        self.freeze_progress_with_mult(sim_speed());
    }

    fn freeze_progress_with_mult(&mut self, mult: f64) {
        let total = *self.cumulative.last().unwrap();
        let speed = SPEED_MM_PER_SECOND * mult;
        let elapsed = self.started.elapsed().as_secs_f64();
        let covered = (self.covered_offset_mm + elapsed * speed).min(total);
        if covered >= total {
            let rem_mm = (total - self.covered_offset_mm).max(0.0);
            let travel_secs = rem_mm / speed;
            self.charge_offset_secs += (elapsed - travel_secs).max(0.0) * mult;
        }
        self.covered_offset_mm = covered;
        self.started = Instant::now();
    }

    fn current_battery(&self) -> (f64, bool) {
        let total = *self.cumulative.last().unwrap();
        let speed = effective_speed();
        let elapsed = self.started.elapsed().as_secs_f64();
        let covered = (self.covered_offset_mm + elapsed * speed).min(total);
        let drained = covered * BATTERY_DRAIN_PER_MM;
        let base = (self.start_battery - drained).clamp(0.0, 100.0);
        let complete = covered >= total;
        if complete {
            if let Some(last) = self.command.path.last() {
                if self.charging_tags.contains(&last.0) {
                    let rem_mm = (total - self.covered_offset_mm).max(0.0);
                    let travel_secs = rem_mm / speed;
                    let charge_secs = self.charge_offset_secs + (elapsed - travel_secs).max(0.0) * sim_speed();
                    let charged = (base + charge_secs * BATTERY_CHARGE_PER_SEC).clamp(0.0, 100.0);
                    return (charged, charged < 99.9);
                }
            }
        }
        (base, false)
    }

    fn sample(&self) -> Value {
        let path = &self.command.path;
        let total = *self.cumulative.last().unwrap();
        let speed = effective_speed();
        let covered = (self.covered_offset_mm + self.started.elapsed().as_secs_f64() * speed).min(total);
        let complete = covered >= total;
        let current = self
            .cumulative
            .partition_point(|length| *length <= covered)
            .saturating_sub(1);
        let a = &path[current];
        let (x, y, edge) = if complete {
            (a.1, a.2, None)
        } else {
            let b = &path[current + 1];
            let fraction = (covered - self.cumulative[current])
                / (self.cumulative[current + 1] - self.cumulative[current]);
            (
                a.1 + (b.1 - a.1) * fraction,
                a.2 + (b.2 - a.2) * fraction,
                Some([&a.0, &b.0]),
            )
        };
        let status = if self.command.fault.is_some() {
            "FAULTED"
        } else if self.command.cancel {
            "CANCELED"
        } else if self.command.reset {
            "READY"
        } else if complete {
            "ARRIVED"
        } else {
            "MOVING"
        };
        let (battery_percent, charging) = self.current_battery();
        let battery = battery_percent.round() as u64;
        let (loaded, phase) = if let Some(ref reason) = self.command.fault {
            (self.initial_loaded, reason.as_str())
        } else if self.command.cancel {
            (
                self.initial_loaded,
                if self.initial_loaded {
                    "已取消（安全停靠，車上仍有貨物）"
                } else {
                    "已取消（安全停靠）"
                },
            )
        } else {
            match self.command.pickup_index {
                Some(pi) if !self.command.reset => {
                    if complete {
                        (false, "放料完成（場域搬運）")
                    } else if current >= pi {
                        (true, "載料送往終點（場域搬運）")
                    } else {
                        (self.initial_loaded, "前往取料站（場域搬運）")
                    }
                }
                _ => (
                    self.initial_loaded,
                    if charging {
                        "充電中（場域模擬）"
                    } else if self.initial_loaded {
                        match status {
                            "MOVING" => "載貨移動中（場域模擬）",
                            "ARRIVED" => "已到站（車上有貨）",
                            _ => "待命中（車上有貨，待卸料或確認空車）",
                        }
                    } else {
                        match status {
                            "MOVING" => "行駛中（場域模擬）",
                            "ARRIVED" => "已到站（場域模擬）",
                            _ => "待命中（場域模擬）",
                        }
                    },
                ),
            }
        };
        let pickup_node = self
            .command
            .pickup_index
            .and_then(|idx| path.get(idx))
            .map(|p| &p.0);
        let remaining_path: Vec<&String> = if complete {
            vec![&a.0]
        } else {
            path[current..].iter().map(|point| &point.0).collect()
        };
        json!({
            "id":self.command.id,"version":self.command.version,"revision":self.command.revision,
            "vehicle_id":vehicle_id(),"status":status,"map_loaded":self.loaded.is_some(),"x":x,"y":y,"current_node":if complete {Some(&a.0)} else {None},
            "edge":edge,"path":path.iter().map(|point| &point.0).collect::<Vec<_>>(),
            "remaining_path":remaining_path,
            "loaded":loaded,"phase":phase,"pickup_node":pickup_node,"fault_reason":self.command.fault,
            "battery":battery,"battery_percent":(battery_percent * 10.0).round() / 10.0,"charging":charging,
            "distance_mm":total,"progress":if total == 0.0 {100.0} else {100.0 * covered / total},
            "started_at":self.started_at,"sample_at":now(),
            "arrived_at":if status == "ARRIVED" {Some(self.started_at + (total / speed * 1000.0).ceil() as u64)} else {None}
        })
    }
}

pub(crate) fn vehicle(request: &Request) -> Response {
    if request.source != "rcs" {
        return error(403, "場域模擬由 RCS 讀取與派發。");
    }
    let mut motion = MOTION.get_or_init(|| Mutex::new(None)).lock().unwrap();
    if request.method == "GET" {
        return ok(json!({"simulation":motion.as_ref().map(Run::sample)}));
    }
    let command: Command = match parse(request) {
        Ok(value) => value,
        Err(reply) => return reply,
    };
    // Lightweight simulation tuning commands: speed multiplier or battery override.
    if let Some(mult) = command.speed_multiplier {
        if let Some(current) = motion.as_mut() {
            current.freeze_progress();
        }
        let applied = set_sim_speed(mult);
        return ok(json!({"sim_speed":applied,"simulation":motion.as_ref().map(Run::sample)}));
    }
    if let Some(bat_override) = command.set_battery {
        let clamped = bat_override.clamp(1.0, 100.0);
        if let Some(current) = motion.as_mut() {
            current.start_battery = clamped;
            return ok(json!({"simulation":current.sample()}));
        }
        return error(409, "車端尚未載入啟用中的場域地圖。");
    }
    if command.clear_cargo {
        if let Some(current) = motion.as_mut() {
            let sample_now = current.sample();
            if sample_now["status"] == "MOVING" {
                return error(409, "車輛行駛中不可清空載貨狀態，請先停車或取消。");
            }
            current.initial_loaded = false;
            current.command.carry_loaded = false;
            return ok(json!({"simulation":current.sample()}));
        }
        return error(409, "車端尚未載入啟用中的場域地圖。");
    }
    // Special immediate control commands: cancel moving task or inject simulated fault.
    if command.cancel || command.fault.is_some() {
        let Some(current) = motion.as_ref() else {
            return error(409, "車端尚未載入啟用中的場域地圖。");
        };
        let was_loaded = current.sample()["loaded"] == true;
        let (bat, _) = current.current_battery();
        let path = &current.command.path;
        let total = *current.cumulative.last().unwrap();
        let covered = (current.started.elapsed().as_secs_f64() * effective_speed()).min(total);
        let idx = current
            .cumulative
            .partition_point(|l| *l <= covered)
            .saturating_sub(1);
        let stop_idx = if covered >= total { idx } else { (idx + 1).min(path.len() - 1) };
        let stop_point = path[stop_idx].clone();
        let next_cmd = Command {
            id: command.id,
            task_id: command.task_id.or_else(|| current.command.task_id.clone()),
            version: current.command.version,
            revision: current.command.revision,
            expected: Some(current.command.id.clone()),
            path: vec![stop_point],
            reset: false,
            map: None,
            pickup_index: None,
            charging_tags: Some(current.charging_tags.clone()),
            cancel: command.cancel,
            fault: command.fault,
            speed_multiplier: None,
            set_battery: None,
            carry_loaded: was_loaded,
            clear_cargo: false,
        };
        let run = Run::new(next_cmd, current.loaded.clone(), bat, current.charging_tags.clone());
        let sample = run.sample();
        *motion = Some(run);
        return ok(json!({"simulation":sample}));
    }
    if command.path.is_empty()
        || command.path.len() > MAX_PATH
        || command.path.iter().any(|(tag, x, y)| {
            tag.parse::<u64>().is_err()
                || !x.is_finite()
                || !y.is_finite()
                || x.abs() > 10_000_000.0
                || y.abs() > 10_000_000.0
        })
        || command.reset != (command.path.len() == 1)
    {
        return error(400, "場域模擬路徑資料無效。");
    }
    if let Some(current) = motion.as_ref() {
        if current.command.id == command.id {
            return if current.command == command {
                ok(json!({"simulation":current.sample()}))
            } else {
                error(409, "請求編號已使用。")
            };
        }
        let sample = current.sample();
        if sample["status"] == "MOVING" {
            return error(409, "AGV01 正在執行模擬移動。");
        }
        if !command.reset
            && current.command.version == command.version
            && current.command.revision == command.revision
            && sample["current_node"] != command.path[0].0
        {
            return error(409, "AGV01 的模擬位置已更新，請重新讀取。");
        }
    }
    if motion.as_ref().map(|current| &current.command.id) != command.expected.as_ref() {
        return error(409, "AGV01 的模擬狀態已更新，請重新讀取。");
    }
    let loaded = if command.reset {
        command
            .map
            .as_ref()
            .filter(|map| map.validate().is_ok())
            .cloned()
    } else {
        motion
            .as_ref()
            .filter(|run| {
                run.command.version == command.version && run.command.revision == command.revision
            })
            .and_then(|run| run.loaded.clone())
    };
    let Some(map) = loaded.as_ref() else {
        return error(409, "AGV01 尚未載入對應的 場域地圖。");
    };
    if !command
        .path
        .iter()
        .all(|(tag, x, y)| map.nodes.get(tag) == Some(&(*x, *y)))
        || !command.path.windows(2).all(|pair| {
            map.directions
                .contains(&(pair[0].0.clone(), pair[1].0.clone()))
        })
    {
        return error(409, "派送路徑與 AGV01 已載入的 場域地圖不符。");
    }
    let start_battery = if command.reset {
        DEFAULT_MAP_BATTERY
    } else {
        motion
            .as_ref()
            .map(|run| run.current_battery().0)
            .unwrap_or(DEFAULT_MAP_BATTERY)
    };
    let charging_tags = command
        .charging_tags
        .clone()
        .or_else(|| motion.as_ref().map(|run| run.charging_tags.clone()))
        .unwrap_or_default();
    let run = Run::new(command, loaded, start_battery, charging_tags);
    let sample = run.sample();
    *motion = Some(run);
    ok(json!({"simulation":sample}))
}

fn shortest_avoiding(
    graph: &Graph,
    start: &str,
    end: &str,
    blocked: &BTreeSet<String>,
) -> Option<Vec<Point>> {
    let mut distances = BTreeMap::from([(start, 0.0_f64)]);
    let mut previous = BTreeMap::new();
    let mut open = graph
        .nodes
        .keys()
        .map(String::as_str)
        .filter(|id| *id == start || *id == end || !blocked.contains(*id))
        .collect::<BTreeSet<_>>();
    let mut adjacency = BTreeMap::<&str, Vec<&str>>::new();
    for (from, to) in &graph.directions {
        adjacency.entry(from).or_default().push(to);
    }
    while let Some((&node, &cost)) = distances
        .iter()
        .filter(|(key, _)| open.contains(*key))
        .min_by(|a, b| a.1.total_cmp(b.1))
    {
        if node == end {
            let mut tags = vec![end];
            while *tags.last().unwrap() != start {
                tags.push(*previous.get(tags.last().unwrap())?);
            }
            return Some(
                tags.into_iter()
                    .rev()
                    .map(|tag| {
                        let (x, y) = graph.nodes[tag];
                        (tag.to_owned(), x, y)
                    })
                    .collect(),
            );
        }
        open.remove(node);
        let (x, y) = graph.nodes[node];
        for &next in adjacency.get(node).into_iter().flatten() {
            if !open.contains(next) {
                continue;
            }
            let (nx, ny) = graph.nodes[next];
            let candidate = cost + (nx - x).hypot(ny - y);
            if candidate < distances.get(next).copied().unwrap_or(f64::INFINITY) {
                distances.insert(next, candidate);
                previous.insert(next, node);
            }
        }
    }
    None
}

#[cfg(test)]
fn shortest(graph: &Graph, start: &str, end: &str) -> Option<Vec<Point>> {
    shortest_avoiding(graph, start, end, &BTreeSet::new())
}

fn relay_vehicle(vid: &str, method: &str, payload: Value) -> Response {
    match crate::http_vehicle_response(vid, method, VEHICLE_PATH, payload) {
        Ok((code, data)) => response(code, data),
        Err(_) => error(502, "無法連線到車端的 場域模擬服務。"),
    }
}

static MAP_DISPATCH_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static LAST_KNOWN_NODE: OnceLock<Mutex<BTreeMap<String, String>>> = OnceLock::new();

fn dispatch_guard() -> std::sync::MutexGuard<'static, ()> {
    MAP_DISPATCH_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn remember_node(vid: &str, sample: &Value) {
    let tag = sample["current_node"].as_str().or_else(|| {
        sample["remaining_path"]
            .as_array()
            .and_then(|p| p.first())
            .and_then(Value::as_str)
    });
    if let Some(tag) = tag {
        if let Ok(mut map) = LAST_KNOWN_NODE.get_or_init(|| Mutex::new(BTreeMap::new())).lock() {
            map.insert(vid.to_owned(), tag.to_owned());
        }
    }
}

fn last_known_node(vid: &str) -> Option<String> {
    LAST_KNOWN_NODE
        .get_or_init(|| Mutex::new(BTreeMap::new()))
        .lock()
        .ok()
        .and_then(|map| map.get(vid).cloned())
}

pub(super) fn vehicle_state_for(vid: &str) -> Result<Value, String> {
    if vehicle_port(vid).is_none() {
        return Err(format!("找不到指定的車輛 {vid}。"));
    }
    crate::http_vehicle(vid, "GET", VEHICLE_PATH, Value::Null)
        .map(|data| {
            let sim = data["simulation"].clone();
            remember_node(vid, &sim);
            sim
        })
        .map_err(|_| format!("無法讀取 {vid} 的 場域模擬位置。"))
}

pub(super) fn vehicle_state() -> Result<Value, String> {
    vehicle_state_for(VEHICLE)
}

fn synced(current: &Value, version: &Version) -> bool {
    current["version"] == version.id
        && current["revision"] == version.stations.revision
        && current["map_loaded"] == true
}

fn spawn_tag_for(version: &Version, vid: &str) -> Option<String> {
    version.effective_spawns().remove(vid)
}

fn configured_vehicles(version: &Version) -> Vec<(String, String)> {
    let spawns = version.effective_spawns();
    let fallback_tags: Vec<String> = version
        .stations
        .by_tag
        .iter()
        .filter(|(_, m)| m.purpose != StationPurpose::Waypoint)
        .map(|(tag, _)| tag.clone())
        .collect();
    let mut used_tags: BTreeSet<String> = spawns.values().cloned().collect();
    crate::fleet_config::active_vehicles()
        .into_iter()
        .filter_map(|cfg| {
            if let Some(tag) = spawns.get(&cfg.vehicle_id) {
                Some((cfg.vehicle_id, tag.clone()))
            } else {
                let tag = fallback_tags
                    .iter()
                    .find(|t| !used_tags.contains(*t))
                    .or_else(|| fallback_tags.first())
                    .cloned()?;
                used_tags.insert(tag.clone());
                Some((cfg.vehicle_id, tag))
            }
        })
        .collect()
}

pub(super) fn switch_blocker(version: &Version) -> Option<String> {
    for (vid, _) in configured_vehicles(version) {
        match vehicle_state_for(&vid) {
            Ok(sample) => {
                if sample["status"] == "MOVING" {
                    return Some(format!("切換地圖前請先等候 {vid} 停止移動。"));
                }
                if sample["status"] == "FAULTED" {
                    return Some(format!("切換地圖前請先解除 {vid} 車端故障。"));
                }
                if sample["loaded"] == true {
                    return Some(format!("切換地圖前請先卸料或於車況卡確認 {vid} 已空車。"));
                }
            }
            Err(_) => {
                return Some(format!("切換地圖前請先確認 {vid} 已連線且停止。"));
            }
        }
    }
    None
}

pub(super) fn any_moving(version: &Version) -> bool {
    configured_vehicles(version).into_iter().any(|(vid, _)| {
        match vehicle_state_for(&vid) {
            Ok(sample) => sample["status"] == "MOVING",
            Err(_) => true,
        }
    })
}

fn send_to(vid: &str, command: Command) -> Response {
    if vehicle_port(vid).is_none() {
        return error(400, "找不到指定的模擬車。");
    }
    let payload = json!(command);
    if serde_json::to_vec(&payload).is_ok_and(|bytes| bytes.len() > 1_048_576) {
        return error(409, "場域地圖或路徑超過車端模擬的 1 MiB 傳輸容量。");
    }
    relay_vehicle(vid, "POST", payload)
}

pub(crate) fn auto_sync_idle(version: &Version) {
    for (vid, _) in configured_vehicles(version) {
        if let Ok(current) = vehicle_state_for(&vid) {
            if current.is_null() {
                let _ = initialize_vehicle(version, &vid);
            }
        }
    }
}

fn initialize_vehicle(version: &Version, vid: &str) -> Result<(), String> {
    let current = vehicle_state_for(vid)?;
    if current["status"] == "MOVING" {
        return Err(format!("{vid} 正在場域地圖中移動，請等候到站。"));
    }
    let spawn = spawn_tag_for(version, vid).ok_or_else(|| format!("請先設定 {vid} 起始 Tag。"))?;
    let reply = reset_vehicle(version, vid, &spawn, &current, uuid::Uuid::new_v4().to_string());
    let data: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
    let sample = &data["simulation"];
    if reply.code == 200 && synced(sample, version) && sample["current_node"] == spawn {
        Ok(())
    } else {
        Err(data["error"]
            .as_str()
            .unwrap_or("車端未確認 場域地圖與起始點。")
            .into())
    }
}

pub(super) fn initialize(version: &Version) -> Result<(), String> {
    let list = configured_vehicles(version);
    if list.is_empty() {
        return Err("請先設定 AGV 起始 Tag。".into());
    }
    if let Ok(mut map) = LAST_KNOWN_NODE.get_or_init(|| Mutex::new(BTreeMap::new())).lock() {
        map.clear();
    }
    for (vid, _) in list {
        initialize_vehicle(version, &vid)?;
    }
    Ok(())
}

const MAP_CLEARANCE_MM: f64 = 1250.0;

fn point_at_distance(path: &[Point], dist_mm: f64) -> (f64, f64) {
    if path.is_empty() {
        return (0.0, 0.0);
    }
    if path.len() == 1 || dist_mm <= 0.0 {
        return (path[0].1, path[0].2);
    }
    let mut acc = 0.0;
    for pair in path.windows(2) {
        let seg = distance(&pair[0], &pair[1]);
        if acc + seg >= dist_mm && seg > 1e-6 {
            let frac = ((dist_mm - acc) / seg).clamp(0.0, 1.0);
            return (
                pair[0].1 + (pair[1].1 - pair[0].1) * frac,
                pair[0].2 + (pair[1].2 - pair[0].2) * frac,
            );
        }
        acc += seg;
    }
    let last = path.last().unwrap();
    (last.1, last.2)
}

fn paths_space_time_clear(path_a: &[Point], path_b: &[Point], min_sep_mm: f64) -> bool {
    let len_a = path_length_mm(path_a);
    let len_b = path_length_mm(path_b);
    let max_len = len_a.max(len_b);
    let step = 125.0;
    let steps = (max_len / step).ceil() as usize + 1;
    for i in 0..=steps {
        let d = (i as f64 * step).min(max_len);
        let (ax, ay) = point_at_distance(path_a, d.min(len_a));
        let (bx, by) = point_at_distance(path_b, d.min(len_b));
        if (ax - bx).hypot(ay - by) < min_sep_mm {
            return false;
        }
    }
    for d in [len_a, len_b] {
        let (ax, ay) = point_at_distance(path_a, d.min(len_a));
        let (bx, by) = point_at_distance(path_b, d.min(len_b));
        if (ax - bx).hypot(ay - by) < min_sep_mm {
            return false;
        }
    }
    true
}

fn moving_polyline(graph: &Graph, other: &Value) -> Option<Vec<Point>> {
    let x = other["x"].as_f64()?;
    let y = other["y"].as_f64()?;
    let active_nodes = other["remaining_path"]
        .as_array()
        .or_else(|| other["path"].as_array())?;
    let mut pts: Vec<Point> = Vec::with_capacity(active_nodes.len() + 1);
    let cur_tag = other["current_node"].as_str().unwrap_or("").to_owned();
    pts.push((cur_tag, x, y));
    for node in active_nodes.iter().skip(1).filter_map(Value::as_str) {
        if let Some(&(nx, ny)) = graph.nodes.get(node) {
            pts.push((node.to_owned(), nx, ny));
        }
    }
    Some(pts)
}

fn plan_path_with_avoid(
    graph: &Graph,
    start: &str,
    leg_from: Option<&str>,
    target: &str,
    avoid: &BTreeSet<String>,
) -> Option<(Vec<Point>, Option<usize>)> {
    if avoid.contains(target) {
        return None;
    }
    if let Some(pickup) = leg_from {
        if avoid.contains(pickup) {
            return None;
        }
        let leg1 = if start == pickup {
            let &(x, y) = graph.nodes.get(start)?;
            vec![(start.to_owned(), x, y)]
        } else {
            shortest_avoiding(graph, start, pickup, avoid)?
        };
        let leg2 = shortest_avoiding(graph, pickup, target, avoid)?;
        let pi = leg1.len() - 1;
        let mut combined = leg1;
        combined.extend(leg2.into_iter().skip(1));
        Some((combined, Some(pi)))
    } else {
        let p = shortest_avoiding(graph, start, target, avoid)?;
        Some((p, None))
    }
}

fn clearance_radius_mm(graph: &Graph) -> f64 {
    let (mut min_x, mut max_x) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut min_y, mut max_y) = (f64::INFINITY, f64::NEG_INFINITY);
    for (x, y) in graph.nodes.values() {
        min_x = min_x.min(*x);
        max_x = max_x.max(*x);
        min_y = min_y.min(*y);
        max_y = max_y.max(*y);
    }
    if (max_x - min_x).max(max_y - min_y) >= 5000.0 {
        MAP_CLEARANCE_MM
    } else {
        1.0
    }
}

fn expand_clearance(graph: &Graph, blocked: &mut BTreeSet<String>, center_tag: &str, radius_mm: f64) {
    blocked.insert(center_tag.to_owned());
    let Some(&(cx, cy)) = graph.nodes.get(center_tag) else {
        return;
    };
    if radius_mm <= 1.0 {
        return;
    }
    for (tag, &(x, y)) in &graph.nodes {
        if (x - cx).hypot(y - cy) < radius_mm {
            blocked.insert(tag.clone());
        }
    }
}

fn yield_candidates(version: &Version) -> Vec<(u8, String)> {
    let mut ranked: Vec<(u8, String)> = version
        .stations
        .by_tag
        .iter()
        .filter_map(|(tag, s)| {
            let prio = match s.purpose {
                StationPurpose::Yield => 0,
                StationPurpose::Standby => 1,
                StationPurpose::Idle => 2,
                _ => return None,
            };
            Some((prio, tag.clone()))
        })
        .collect();
    ranked.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    ranked
}

fn better_yield_candidate(best: &Option<(u8, f64, String)>, prio: u8, len: f64) -> bool {
    best.as_ref().is_none_or(|(bp, bl, _)| prio < *bp || (prio == *bp && len < *bl))
}

fn charging_tags_of(version: &Version) -> BTreeSet<String> {
    version
        .stations
        .by_tag
        .iter()
        .filter(|(_, s)| s.purpose == StationPurpose::Charging)
        .map(|(tag, _)| tag.clone())
        .collect()
}

fn reset_vehicle(version: &Version, vid: &str, spawn: &str, current: &Value, id: String) -> Response {
    let (x, y) = version.graph.nodes[spawn];
    send_to(
        vid,
        Command {
            id,
            task_id: None,
            version: version.id,
            revision: version.stations.revision,
            expected: current["id"].as_str().map(str::to_owned),
            path: vec![(spawn.to_owned(), x, y)],
            reset: true,
            map: Some(version.graph.clone()),
            pickup_index: None,
            charging_tags: Some(charging_tags_of(version)),
            cancel: false,
            fault: None,
            speed_multiplier: None,
            set_battery: None,
            carry_loaded: false,
            clear_cargo: false,
        },
    )
}

fn recover_vehicle(version: &Version, vid: &str, current: &Value, id: String) -> Response {
    let stop_tag = current["current_node"]
        .as_str()
        .filter(|t| version.graph.nodes.contains_key(*t))
        .map(str::to_owned)
        .or_else(|| spawn_tag_for(version, vid));
    let Some(tag) = stop_tag else {
        return error(409, "無法確認復歸停靠點。");
    };
    let (x, y) = version.graph.nodes[&tag];
    let was_loaded = current["loaded"].as_bool().unwrap_or(false);
    send_to(
        vid,
        Command {
            id,
            task_id: None,
            version: version.id,
            revision: version.stations.revision,
            expected: current["id"].as_str().map(str::to_owned),
            path: vec![(tag, x, y)],
            reset: true,
            map: Some(version.graph.clone()),
            pickup_index: None,
            charging_tags: Some(charging_tags_of(version)),
            cancel: false,
            fault: None,
            speed_multiplier: None,
            set_battery: None,
            carry_loaded: was_loaded,
            clear_cargo: false,
        },
    )
}

fn submit(
    version: &Version,
    vid: &str,
    movement: RequestMove,
    required_origin: Option<&str>,
    allow_initial_sync: bool,
) -> Response {
    if uuid::Uuid::parse_str(&movement.request_id).is_err() {
        return error(400, "請提供有效的模擬任務編號。");
    }
    if version.stations.revision != movement.revision {
        return error(409, "站點設定已有更新，請重新載入版本。");
    }
    let Some(spawn) = spawn_tag_for(version, vid) else {
        return error(409, "請先在這個地圖版本設定該模擬車的起始 Tag。");
    };
    let mut current = match vehicle_state_for(vid) {
        Ok(state) => state,
        Err(reason) => return error(502, &reason),
    };
    if current["id"] == movement.request_id {
        let same_action = match &movement.action {
            Action::Reset => current["status"] == "READY",
            Action::Move { target } => {
                current["path"].as_array().is_some_and(|path| {
                    path.last().is_some_and(|tag| tag == target)
                        && required_origin
                            .is_none_or(|start| path.first().is_some_and(|tag| tag == start))
                }) && current["status"] != "READY"
            }
            Action::Transport { from, to } => {
                current["pickup_node"].as_str() == Some(from.as_str())
                    && current["path"]
                        .as_array()
                        .is_some_and(|path| path.last().is_some_and(|tag| tag == to))
                    && current["status"] != "READY"
            }
            Action::Cancel => current["status"] == "CANCELED",
            Action::Fault { .. } => current["status"] == "FAULTED",
            Action::Recover => current["status"] == "READY",
            Action::Speed { .. } | Action::SetBattery { .. } | Action::ClearCargo | Action::PrepEcs { .. } | Action::UnlockDeadlock | Action::ResetEnv => true,
        };
        return if synced(&current, version) && same_action {
            ok(json!({"simulation":current}))
        } else {
            error(409, "請求編號已使用。")
        };
    }
    match &movement.action {
        Action::Cancel => {
            return send_to(
                vid,
                Command {
                    id: movement.request_id,
                    task_id: movement.task_id,
                    version: version.id,
                    revision: version.stations.revision,
                    expected: current["id"].as_str().map(str::to_owned),
                    path: Vec::new(),
                    reset: false,
                    map: None,
                    pickup_index: None,
                    charging_tags: None,
                    cancel: true,
                    fault: None,
                    speed_multiplier: None,
                    set_battery: None,
                    carry_loaded: false,
                    clear_cargo: false,
                },
            );
        }
        Action::Fault { reason } => {
            let msg = reason
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("場域模擬異常（安全停機）")
                .to_owned();
            return send_to(
                vid,
                Command {
                    id: movement.request_id,
                    task_id: movement.task_id,
                    version: version.id,
                    revision: version.stations.revision,
                    expected: current["id"].as_str().map(str::to_owned),
                    path: Vec::new(),
                    reset: false,
                    map: None,
                    pickup_index: None,
                    charging_tags: None,
                    cancel: false,
                    fault: Some(msg),
                    speed_multiplier: None,
                    set_battery: None,
                    carry_loaded: false,
                    clear_cargo: false,
                },
            );
        }
        Action::Recover => {
            return recover_vehicle(version, vid, &current, movement.request_id);
        }
        Action::SetBattery { battery } => {
            return send_to(
                vid,
                Command {
                    id: movement.request_id,
                    task_id: movement.task_id,
                    version: version.id,
                    revision: version.stations.revision,
                    expected: current["id"].as_str().map(str::to_owned),
                    path: Vec::new(),
                    reset: false,
                    map: None,
                    pickup_index: None,
                    charging_tags: None,
                    cancel: false,
                    fault: None,
                    speed_multiplier: None,
                    set_battery: Some(*battery),
                    carry_loaded: false,
                    clear_cargo: false,
                },
            );
        }
        Action::ClearCargo => {
            return send_to(
                vid,
                Command {
                    id: movement.request_id,
                    task_id: movement.task_id,
                    version: version.id,
                    revision: version.stations.revision,
                    expected: current["id"].as_str().map(str::to_owned),
                    path: Vec::new(),
                    reset: false,
                    map: None,
                    pickup_index: None,
                    charging_tags: None,
                    cancel: false,
                    fault: None,
                    speed_multiplier: None,
                    set_battery: None,
                    carry_loaded: false,
                    clear_cargo: true,
                },
            );
        }
        Action::Speed { .. } | Action::PrepEcs { .. } | Action::UnlockDeadlock | Action::ResetEnv => {
            return ok(json!({"ok":true}));
        }
        Action::Reset => {
            if current["status"] == "MOVING" {
                return error(409, "該模擬車正在執行模擬移動，請先取消任務再重置。");
            }
            return reset_vehicle(version, vid, &spawn, &current, movement.request_id);
        }
        _ => {}
    }
    if current["status"] == "FAULTED" {
        return error(409, "該模擬車處於異常狀態，請先執行故障復歸。");
    }
    if current["status"] == "MOVING" {
        return error(409, "該模擬車正在執行模擬移動。");
    }
    if !synced(&current, version) {
        if !allow_initial_sync {
            return error(
                409,
                "車端尚未確認啟用版本，請在 RCS 即時調度按「回到模擬起點」。",
            );
        }
        if let Err(reason) = initialize_vehicle(version, vid) {
            return error(409, &reason);
        }
        current = match vehicle_state_for(vid) {
            Ok(state) => state,
            Err(reason) => return error(502, &reason),
        };
    }
    let Some(start) = current["current_node"].as_str() else {
        return error(409, "車端尚未確認停靠 Tag。");
    };
    let (leg_from, target, is_transport) = match movement.action {
        Action::Move { target } => {
            if required_origin.is_some_and(|origin| origin != start) {
                return error(409, "起點與車輛目前停靠點不一致。");
            }
            if !version.graph.nodes.contains_key(&target) || start == target {
                return error(400, "請選擇與車輛目前位置不同的有效 Tag。");
            }
            (None, target, false)
        }
        Action::Transport { from, to } => {
            if !version.graph.nodes.contains_key(&from)
                || !version.graph.nodes.contains_key(&to)
                || from == to
            {
                return error(400, "請選擇不同的有效取料站與放料站 Tag。");
            }
            (Some(from), to, true)
        }
        Action::Reset
        | Action::Cancel
        | Action::Fault { .. }
        | Action::Recover
        | Action::Speed { .. }
        | Action::SetBattery { .. }
        | Action::ClearCargo
        | Action::PrepEcs { .. }
        | Action::UnlockDeadlock
        | Action::ResetEnv => unreachable!(),
    };
    let clearance = clearance_radius_mm(&version.graph);
    let mut blocked = BTreeSet::new();
    let mut static_blocked = BTreeSet::new();
    let mut moving_polylines: Vec<Vec<Point>> = Vec::new();
    for (other_id, spawn_tag) in configured_vehicles(version) {
        if other_id == vid {
            continue;
        }
        let Ok(other) = vehicle_state_for(&other_id) else {
            // Conservative lock: offline vehicle retains its last known position + clearance envelope.
            let fallback = last_known_node(&other_id).unwrap_or(spawn_tag);
            expand_clearance(&version.graph, &mut blocked, &fallback, clearance);
            expand_clearance(&version.graph, &mut static_blocked, &fallback, clearance);
            continue;
        };
        if !synced(&other, version) {
            let fallback = last_known_node(&other_id).unwrap_or(spawn_tag);
            expand_clearance(&version.graph, &mut blocked, &fallback, clearance);
            expand_clearance(&version.graph, &mut static_blocked, &fallback, clearance);
            continue;
        }
        if other["status"] == "MOVING" {
            // Progressive segment release + safety clearance envelope on remaining unpassed nodes.
            let active_nodes = other["remaining_path"]
                .as_array()
                .or_else(|| other["path"].as_array());
            if let Some(other_path) = active_nodes {
                for node in other_path.iter().filter_map(Value::as_str) {
                    expand_clearance(&version.graph, &mut blocked, node, clearance);
                }
            }
            if let Some(poly) = moving_polyline(&version.graph, &other) {
                moving_polylines.push(poly);
            }
        } else if let Some(occupied) = other["current_node"].as_str() {
            expand_clearance(&version.graph, &mut blocked, occupied, clearance);
            expand_clearance(&version.graph, &mut static_blocked, occupied, clearance);
        }
    }
    // Fast path: strict static + remaining_path clearance.
    // Fallback for one-way ring loops: if blocked ONLY by moving vehicle(s) whose final
    // destination does not conflict, verify full space-time separation (>= 1.2x clearance)
    // across the entire simultaneous trip so both vehicles glide smoothly without stuttering.
    let space_time_sep = clearance * 1.2;
    let planned = plan_path_with_avoid(&version.graph, start, leg_from.as_deref(), &target, &blocked)
        .or_else(|| {
            if moving_polylines.is_empty() {
                return None;
            }
            let (cand_path, cand_pi) =
                plan_path_with_avoid(&version.graph, start, leg_from.as_deref(), &target, &static_blocked)?;
            if moving_polylines
                .iter()
                .all(|mp| paths_space_time_clear(&cand_path, mp, space_time_sep))
            {
                Some((cand_path, cand_pi))
            } else {
                None
            }
        });
    let (path, pickup_index) = match planned {
        Some(ok_plan) => ok_plan,
        None => {
            if blocked.contains(&target) {
                return error(
                    409,
                    &format!("目的地 Tag {target} 目前被其他模擬車占用或位於其安全干涉區內。"),
                );
            }
            if let Some(ref pickup) = leg_from {
                if blocked.contains(pickup) {
                    return error(
                        409,
                        &format!("取料站 Tag {pickup} 目前被其他模擬車占用或位於其安全干涉區內。"),
                    );
                }
                if start != pickup
                    && shortest_avoiding(&version.graph, start, pickup, &blocked).is_none()
                {
                    return if shortest_avoiding(&version.graph, start, pickup, &BTreeSet::new()).is_some() {
                        error(409, "前往取料站的路徑目前被其他模擬車占用，請稍候再派車。")
                    } else {
                        error(409, "依此版本的道路方向，無法從目前位置前往取料站。")
                    };
                }
                return if shortest_avoiding(&version.graph, pickup, &target, &BTreeSet::new()).is_some() {
                    error(409, "前往放料站的路徑目前被其他模擬車占用，請稍候再派車。")
                } else {
                    error(409, "依此版本的道路方向，無法從取料站前往放料站。")
                };
            }
            return if shortest_avoiding(&version.graph, start, &target, &BTreeSet::new()).is_some() {
                error(409, "可行路徑目前被其他模擬車占用或保留，請稍候再派車。")
            } else {
                error(409, "依此版本的道路方向，無法抵達指定 Tag。")
            };
        }
    };
    let _ = is_transport;
    send_to(
        vid,
        Command {
            id: movement.request_id,
            task_id: movement.task_id,
            version: version.id,
            revision: version.stations.revision,
            expected: current["id"].as_str().map(str::to_owned),
            path,
            reset: false,
            map: None,
            pickup_index,
            charging_tags: Some(charging_tags_of(version)),
            cancel: false,
            fault: None,
            speed_multiplier: None,
            set_battery: None,
            carry_loaded: false,
            clear_cargo: false,
        },
    )
}

fn station_code_of(version: &Version, tag: &str) -> String {
    version
        .stations
        .by_tag
        .get(tag)
        .map(|s| if s.code.is_empty() { format!("Tag {tag}") } else { s.code.clone() })
        .unwrap_or_else(|| format!("Tag {tag}"))
}

fn sync_wcs_map_job(
    job_id: &str,
    request_id: &str,
    from: &str,
    to: &str,
    vehicle_id: Option<&str>,
    step: &str,
    status: &str,
    loaded: bool,
    wait_reason: Option<&str>,
    message: &str,
) {
    let _ = http(
        workflow::WCS,
        "POST",
        "/api/map-job-sync",
        json!({
            "job_id": job_id,
            "request_id": request_id,
            "from": from,
            "to": to,
            "vehicle_id": vehicle_id,
            "step": step,
            "status": status,
            "loaded": loaded,
            "wait_reason": wait_reason,
            "message": message,
        }),
    );
}

fn check_ecs_ready(version: &Version, from_tag: &str, to_tag: &str) -> Result<(), (String, &'static str)> {
    let Ok(eq) = http(workflow::ECS, "GET", "/api/equipment", Value::Null) else {
        return Ok(());
    };
    let Some(devices) = eq["devices"].as_array() else {
        return Ok(());
    };
    let from_code = station_code_of(version, from_tag);
    if let Some(dev) = devices.iter().find(|d| d["id"].as_str() == Some(from_code.as_str())) {
        if dev["fault"] == true {
            return Err((format!("等待 {from_code} 解除設備故障（ECS）"), "WAIT_SOURCE"));
        }
        if dev["material_ready"] == false {
            return Err((format!("等待 {from_code} 有料信號（ECS）"), "WAIT_SOURCE"));
        }
    }
    let to_code = station_code_of(version, to_tag);
    if let Some(dev) = devices.iter().find(|d| d["id"].as_str() == Some(to_code.as_str())) {
        if dev["fault"] == true {
            return Err((format!("等待 {to_code} 解除設備故障（ECS）"), "WAIT_DEST"));
        }
        if dev["can_receive"] == false {
            return Err((format!("等待 {to_code} 允許收料信號（ECS）"), "WAIT_DEST"));
        }
        if dev["material_ready"] == true {
            return Err((format!("等待 {to_code} 清空移料（目前 ECS 顯示已有料，防疊料）"), "WAIT_DEST"));
        }
    }
    Ok(())
}

fn validate_map_route_reachable(
    version: &Version,
    kind: &str,
    from_tag: Option<&str>,
    to_tag: &str,
    explicit_vid: Option<&str>,
) -> Result<(), String> {
    if !version.graph.nodes.contains_key(to_tag) {
        return Err(format!("目標站點 Tag {to_tag} 不在目前啟用的地圖版本上。"));
    }
    if kind == "TRANSPORT" {
        let pickup = from_tag.ok_or_else(|| "搬運任務缺少取料站。".to_owned())?;
        if !version.graph.nodes.contains_key(pickup) {
            return Err(format!("取料站 Tag {pickup} 不在目前啟用的地圖版本上。"));
        }
        if pickup == to_tag {
            return Err("取料站與放料站不能相同。".to_owned());
        }
        if shortest_avoiding(&version.graph, pickup, to_tag, &BTreeSet::new()).is_none() {
            return Err(format!(
                "依此版本的道路方向，無法從取料站（{}）前往放料站（{}），已拒絕建單。",
                station_code_of(version, pickup),
                station_code_of(version, to_tag)
            ));
        }
    }
    let first_goal = if kind == "TRANSPORT" {
        from_tag.unwrap_or(to_tag)
    } else {
        to_tag
    };
    let goal_label = if kind == "TRANSPORT" { "取料站" } else { "目的地" };
    if let Some(vid) = explicit_vid {
        if let Ok(cur) = vehicle_state_for(&vid) {
            if synced(&cur, version) {
                if let Some(start) = cur["current_node"].as_str() {
                    if start != first_goal
                        && shortest_avoiding(&version.graph, start, first_goal, &BTreeSet::new()).is_none()
                    {
                        return Err(format!(
                            "依此版本的道路方向，{vid}（目前在 Tag {start}）無法抵達{goal_label}（{}），已拒絕建單。",
                            station_code_of(version, first_goal)
                        ));
                    }
                }
            }
        }
    } else {
        let mut any_synced = false;
        let mut any_reachable = false;
        for (vid, _) in configured_vehicles(version) {
            if let Ok(cur) = vehicle_state_for(&vid) {
                if synced(&cur, version) {
                    any_synced = true;
                    if let Some(start) = cur["current_node"].as_str() {
                        if start == first_goal
                            || shortest_avoiding(&version.graph, start, first_goal, &BTreeSet::new()).is_some()
                        {
                            any_reachable = true;
                            break;
                        }
                    }
                }
            }
        }
        if any_synced && !any_reachable {
            return Err(format!(
                "依此版本的道路方向，目前車隊皆無法抵達{goal_label}（{}），已拒絕建單。",
                station_code_of(version, first_goal)
            ));
        }
    }
    Ok(())
}

fn queue_unassigned_task(
    shared: &Shared<RcsState>,
    version: &Version,
    req_id: &str,
    kind: &str,
    from_tag: &str,
    to_tag: &str,
    priority: &str,
    source_prefix: &str,
    wait_reason_override: Option<&str>,
) -> Response {
    let reason = wait_reason_override
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("所有可用車輛忙碌中，已排入佇列等待空閒車");
    let display_from = if kind == "MOVE" { "待派車" } else { from_tag };
    let tid = {
        let mut state = shared.lock().unwrap();
        let t = now();
        let short = req_id.get(..8).unwrap_or(req_id);
        let tid = format!("{source_prefix}-{short}");
        if !state.tasks.iter().any(|tk| tk.request_id == req_id) {
            state.tasks.push(Task {
                id: tid.clone(),
                kind: kind.to_owned(),
                priority: priority.to_owned(),
                parent_task: None,
                job_id: None,
                allow_loaded: false,
                charge_move: false,
                request_id: req_id.to_owned(),
                from: display_from.to_owned(),
                to: to_tag.to_owned(),
                status: "QUEUED".into(),
                progress: 0,
                phase: reason.into(),
                created_at: t,
                updated_at: t,
                note: "RCS 自動排單佇列".into(),
                dispatch_issue: None,
                execution_fault: None,
                last_seq: 0,
                assigned_vehicle: None,
                requested_vehicle: None,
                wait_reason: Some(reason.into()),
                wait_since: Some(t),
                timing: TaskTiming::default(),
                routes: Vec::new(),
                created_by: None,
                canceled_by: None,
            });
            log_event(&mut state, &tid, &format!("任務已進入排隊佇列（{display_from} → {to_tag}）：{reason}"));
            save(&mut state);
        }
        tid
    };
    if kind == "TRANSPORT" {
        let fc = station_code_of(version, from_tag);
        let tc = station_code_of(version, to_tag);
        sync_wcs_map_job(&tid, req_id, &fc, &tc, None, "WAIT_SOURCE", "QUEUED", false, Some(reason), reason);
    }
    ok(json!({
        "queued": true,
        "task_id": tid,
        "vehicle_id": Value::Null,
        "wait_reason": reason,
    }))
}

fn queue_for_ecs_wait(
    shared: &Shared<RcsState>,
    version: &Version,
    vid: &str,
    req_id: &str,
    from_tag: &str,
    to_tag: &str,
    priority: &str,
    reason: &str,
    wcs_step: &str,
    source_prefix: &str,
) -> Response {
    let tid = {
        let mut state = shared.lock().unwrap();
        let t = now();
        let short = req_id.get(..8).unwrap_or(req_id);
        let tid = format!("{source_prefix}-{short}");
        if !state.tasks.iter().any(|tk| tk.request_id == req_id) {
            state.tasks.push(Task {
                id: tid.clone(),
                kind: "TRANSPORT".into(),
                priority: priority.to_owned(),
                parent_task: None,
                job_id: None,
                allow_loaded: false,
                charge_move: false,
                request_id: req_id.to_owned(),
                from: from_tag.to_owned(),
                to: to_tag.to_owned(),
                status: "QUEUED".into(),
                progress: 0,
                phase: reason.to_owned(),
                created_at: t,
                updated_at: t,
                note: format!("等待 ECS 機台就緒（{vid}）"),
                dispatch_issue: None,
                execution_fault: None,
                last_seq: 0,
                assigned_vehicle: Some(vid.to_owned()),
                requested_vehicle: Some(vid.to_owned()),
                wait_reason: Some(reason.to_owned()),
                wait_since: Some(t),
                timing: TaskTiming::default(),
                routes: Vec::new(),
                created_by: None,
                canceled_by: None,
            });
            log_event(&mut state, &tid, &format!("搬運排隊等待 ECS：{reason}"));
            save(&mut state);
        }
        tid
    };
    let fc = station_code_of(version, from_tag);
    let tc = station_code_of(version, to_tag);
    sync_wcs_map_job(
        &tid,
        req_id,
        &fc,
        &tc,
        Some(vid),
        wcs_step,
        "WAITING",
        false,
        Some(reason),
        reason,
    );
    ok(json!({
        "queued": true,
        "task_id": tid,
        "vehicle_id": vid,
        "wait_reason": reason,
    }))
}

fn record_map_task(
    state: &mut RcsState,
    vid: &str,
    request_id: &str,
    kind: &str,
    from: &str,
    to: &str,
    charge_move: bool,
    phase: &str,
    source_prefix: &str,
) -> String {
    if let Some(existing) = state.tasks.iter().find(|t| t.request_id == request_id) {
        return existing.id.clone();
    }
    let t = now();
    let short = request_id.get(..8).unwrap_or(request_id);
    let prefix = if charge_move {
        "CHG"
    } else if kind == "YIELD" {
        "YLD"
    } else {
        source_prefix
    };
    let task_id = format!("{prefix}-{short}");
    state.tasks.push(Task {
        id: task_id.clone(),
        kind: kind.to_owned(),
        priority: "NORMAL".into(),
        parent_task: None,
        job_id: None,
        allow_loaded: false,
        charge_move,
        request_id: request_id.to_owned(),
        from: from.to_owned(),
        to: to.to_owned(),
        status: "RUNNING".into(),
        progress: 0,
        phase: phase.to_owned(),
        created_at: t,
        updated_at: t,
        note: format!("場域模擬派車（{vid}）"),
        dispatch_issue: None,
        execution_fault: None,
        last_seq: 1,
        assigned_vehicle: Some(vid.to_owned()),
        requested_vehicle: Some(vid.to_owned()),
        wait_reason: None,
        wait_since: None,
        timing: TaskTiming {
            dispatched_at: Some(t),
            accepted_at: Some(t),
            first_progress_at: Some(t),
            ..TaskTiming::default()
        },
        routes: Vec::new(),
        created_by: if charge_move || kind == "YIELD" {
            Some("SYSTEM:RCS".into())
        } else {
            None
        },
        canceled_by: None,
    });
    log_event(
        state,
        "TASK",
        &format!(
            "派發 {}（{}）：{} → {}（{}）",
            if charge_move { "自動回充" } else if kind == "TRANSPORT" { "搬運" } else { "移動" },
            vid,
            from,
            to,
            task_id
        ),
    );
    save(state);
    task_id
}

pub(crate) fn tick_map(shared: &Shared<RcsState>, version: &Version) {
    auto_sync_idle(version);
    let configured = configured_vehicles(version);
    let mut snapshots: Vec<(String, Value)> = Vec::new();
    for (vid, _) in &configured {
        if let Ok(sample) = vehicle_state_for(&vid) {
            if synced(&sample, version) {
                snapshots.push(((*vid).to_owned(), sample));
            }
        }
    }
    let mut auto_charge_plan: Option<(String, String, String, u64)> = None;
    let mut ecs_handshakes: Vec<(String, String, String, String, String, String, String)> = Vec::new();
    let mut wcs_syncs: Vec<(String, String, String, String, String, &'static str, &'static str, bool, Option<String>, String)> = Vec::new();
    {
        let mut state = shared.lock().unwrap();
        let mut dirty = false;
        for (vid, sample) in &snapshots {
            let sim_id = sample["id"].as_str().unwrap_or("");
            let status_str = sample["status"].as_str().unwrap_or("");
            let progress = sample["progress"].as_f64().unwrap_or(0.0).round() as u32;
            let phase = sample["phase"].as_str().unwrap_or("執行中（場域模擬）");
            let loaded = sample["loaded"].as_bool().unwrap_or(false);
            let pickup_node = sample["pickup_node"].as_str().map(str::to_owned);
            if let Some(task) = state
                .tasks
                .iter_mut()
                .find(|t| t.request_id == sim_id && t.status == "RUNNING")
            {
                let tid = task.id.clone();
                let is_transport = task.kind == "TRANSPORT";
                let from_tag = task.from.clone();
                let to_tag = task.to.clone();
                let from_code = station_code_of(version, &from_tag);
                let to_code = station_code_of(version, &to_tag);
                if is_transport && loaded && task.last_seq < 2 {
                    task.last_seq = 2;
                    let station_code = station_code_of(version, pickup_node.as_deref().unwrap_or(&from_tag));
                    ecs_handshakes.push((format!("{sim_id}-PICK"), tid.clone(), vid.clone(), station_code, "PICK".into(), from_code.clone(), to_code.clone()));
                    wcs_syncs.push((tid.clone(), sim_id.to_owned(), from_code.clone(), to_code.clone(), vid.clone(), "TO_DEST", "RUNNING", true, None, format!("{vid} 已於 {from_code} 完成取料，前往 {to_code} 放料")));
                }
                if status_str == "ARRIVED" {
                    let t = now();
                    task.status = "COMPLETED".into();
                    task.progress = 100;
                    task.phase = phase.to_owned();
                    task.updated_at = t;
                    task.timing.completed_at = Some(t);
                    if is_transport {
                        let station_code = station_code_of(version, &to_tag);
                        ecs_handshakes.push((format!("{sim_id}-DROP"), tid.clone(), vid.clone(), station_code, "DROP".into(), from_code.clone(), to_code.clone()));
                        wcs_syncs.push((tid.clone(), sim_id.to_owned(), from_code.clone(), to_code.clone(), vid.clone(), "DONE", "COMPLETED", false, None, format!("{vid} 已於 {to_code} 完成放料，場域搬運作業完成")));
                    }
                    log_event(
                        &mut state,
                        "TASK",
                        &format!("任務完成：{vid} 已抵達 Tag {to_tag}（{tid}）"),
                    );
                    dirty = true;
                } else if task.progress != progress || task.phase != phase {
                    task.progress = progress;
                    task.phase = phase.to_owned();
                    task.updated_at = now();
                }
            }
        }
        if dirty {
            save(&mut state);
        }
        // Check automatic low-battery recharge to a reachable charging Tag (e.g. PS1 / Tag 1).
        // If a reachable charging Tag is occupied by an idle AGV that does NOT need charging
        // (battery >= general_below or >= target), auto-yield it out of the charging station!
        if state.auto_dispatch && state.storage_error.is_none() {
            let policy = state.charging.policy;
            let chg_tags = charging_tags_of(version);
            if !chg_tags.is_empty() {
                let mut occupied_by: BTreeMap<String, (String, &Value)> = BTreeMap::new();
                let mut targeted: BTreeSet<String> = BTreeSet::new();
                for (ov, sample) in &snapshots {
                    if let Some(n) = sample["current_node"].as_str() {
                        occupied_by.insert(n.to_owned(), (ov.clone(), sample));
                    }
                    if sample["status"] == "MOVING" {
                        if let Some(last) = sample["path"].as_array().and_then(|p| p.last()).and_then(Value::as_str) {
                            targeted.insert(last.to_owned());
                        }
                    }
                }
                for (vid, sample) in &snapshots {
                    if sample["status"] == "MOVING" || sample["status"] == "FAULTED" {
                        continue;
                    }
                    if state.tasks.iter().any(|t| {
                        t.assigned_vehicle.as_deref() == Some(vid.as_str())
                            && !terminal(&t.status)
                    }) {
                        continue;
                    }
                    let Some(cur) = sample["current_node"].as_str() else { continue };
                    if chg_tags.contains(cur) {
                        continue;
                    }
                    let bat = sample["battery_percent"].as_f64().unwrap_or(DEFAULT_MAP_BATTERY);
                    if bat >= policy.general_below as f64 {
                        continue;
                    }
                    // Gather all reachable charging tags sorted by shortest path distance.
                    let mut reachable: Vec<(f64, String)> = chg_tags
                        .iter()
                        .filter(|tag| !targeted.contains(*tag))
                        .filter_map(|tag| {
                            shortest_avoiding(&version.graph, cur, tag, &BTreeSet::new())
                                .map(|p| (path_length_mm(&p), tag.clone()))
                        })
                        .collect();
                    reachable.sort_by(|a, b| a.0.total_cmp(&b.0));
                    // Prefer a free reachable charging tag first; otherwise pick one whose occupant does NOT need charging.
                    let chosen = reachable
                        .iter()
                        .find(|(_, tag)| !occupied_by.contains_key(tag))
                        .or_else(|| {
                            reachable.iter().find(|(_, tag)| {
                                occupied_by.get(tag).is_some_and(|(occ_id, occ_sample)| {
                                    occ_id != vid
                                        && occ_sample["status"] != "MOVING"
                                        && occ_sample["status"] != "FAULTED"
                                        && occ_sample["battery_percent"]
                                            .as_f64()
                                            .unwrap_or(DEFAULT_MAP_BATTERY)
                                            >= (policy.general_below.min(policy.target) as f64)
                                })
                            })
                        });
                    if let Some((_, chg_tag)) = chosen {
                        auto_charge_plan = Some((vid.clone(), cur.to_owned(), chg_tag.clone(), bat.round() as u64));
                        break;
                    }
                }
            }
        }
    }
    let mut failed_ecs_jobs: BTreeSet<String> = BTreeSet::new();
    for (command_id, job_id, vehicle_id, station, action, from_code, to_code) in ecs_handshakes {
        if let Err(err) = http(
            workflow::ECS,
            "POST",
            "/api/map-handshake",
            json!({"command_id": command_id, "job_id": job_id, "vehicle_id": vehicle_id, "station": station, "action": action, "vehicle_loaded": action == "DROP"}),
        ) {
            failed_ecs_jobs.insert(job_id.clone());
            let step_name = if action == "PICK" { "PICK" } else { "DROP" };
            sync_wcs_map_job(
                &job_id,
                &command_id,
                &from_code,
                &to_code,
                Some(&vehicle_id),
                step_name,
                "INTERRUPTED",
                action == "DROP",
                Some(&err),
                &format!("ECS 設備交接失敗（{station} {action}）：{err}"),
            );
        }
    }
    for (tid, req_id, from_code, to_code, vid, step_name, st_name, loaded, wait_r, msg) in wcs_syncs {
        if failed_ecs_jobs.contains(&tid) {
            continue;
        }
        sync_wcs_map_job(
            &tid,
            &req_id,
            &from_code,
            &to_code,
            Some(&vid),
            step_name,
            st_name,
            loaded,
            wait_r.as_deref(),
            &msg,
        );
    }
    if let Some((vid, from, chg_tag, bat)) = auto_charge_plan {
        let _guard = dispatch_guard();
        let req_id = uuid::Uuid::new_v4().to_string();
        let reply = submit(
            version,
            &vid,
            RequestMove {
                version: version.id,
                revision: version.stations.revision,
                request_id: req_id.clone(),
                task_id: Some(format!("CHG-{}", req_id.get(..8).unwrap_or(&req_id))),
                vehicle_id: Some(vid.clone()),
                priority: Some("URGENT".into()),
                action: Action::Move { target: chg_tag.clone() },
            },
            None,
            false,
        );
        if reply.code == 200 {
            let mut state = shared.lock().unwrap();
            log_event(
                &mut state,
                "SYSTEM",
                &format!("{vid} 電量 {bat}% 低於回充門檻，自動前往充電站 Tag {chg_tag}"),
            );
            record_map_task(&mut state, &vid, &req_id, "MOVE", &from, &chg_tag, true, "自動前往充電站", "CHG");
        } else if reply.code == 409 {
            // Occupied charging station (by a charged AGV) or corridor blocker: auto-yield & queue!
            let _ = try_auto_yield_and_queue(
                shared,
                version,
                &vid,
                &req_id,
                "MOVE",
                None,
                &chg_tag,
                "CHG",
            );
        }
    }
    // Try dispatching any QUEUED EBD tasks (both unassigned waiting-for-car and assigned waiting-for-yield/ECS).
    let (forced_below_q, mut queued_tasks): (u8, Vec<(String, String, Option<String>, String, String, String, String)>) = {
        let state = shared.lock().unwrap();
        if !state.auto_dispatch || state.storage_error.is_some() {
            (state.charging.policy.forced_below, Vec::new())
        } else {
            let list = state
                .tasks
                .iter()
                .filter(|t| is_map_task_id(&t.id) && t.status == "QUEUED")
                .map(|t| {
                    (t.id.clone(), t.request_id.clone(), t.assigned_vehicle.clone(), t.kind.clone(), t.from.clone(), t.to.clone(), t.priority.clone())
                })
                .collect();
            (state.charging.policy.forced_below, list)
        }
    };
    // URGENT tasks jump ahead of NORMAL tasks while preserving FIFO within the same priority.
    queued_tasks.sort_by_key(|item| if item.6 == "URGENT" { 0u8 } else { 1u8 });
    let chg_tags_q = charging_tags_of(version);
    for (tid, req_id, vid_opt, kind, from_tag, to_tag, prio) in queued_tasks {
        let _guard = dispatch_guard();
        if kind == "TRANSPORT" {
            if let Err((reason, wcs_step)) = check_ecs_ready(version, &from_tag, &to_tag) {
                let mut state = shared.lock().unwrap();
                if let Some(task) = state.tasks.iter_mut().find(|t| t.id == tid && t.status == "QUEUED") {
                    if task.wait_reason.as_deref() != Some(reason.as_str()) {
                        task.wait_reason = Some(reason.clone());
                        task.phase = reason.clone();
                        task.updated_at = now();
                    }
                }
                drop(state);
                let fc = station_code_of(version, &from_tag);
                let tc = station_code_of(version, &to_tag);
                sync_wcs_map_job(&tid, &req_id, &fc, &tc, vid_opt.as_deref(), wcs_step, "WAITING", false, Some(&reason), &reason);
                continue;
            }
        }
        let goal = if kind == "TRANSPORT" { from_tag.as_str() } else { to_tag.as_str() };
        let allow_low_bat = chg_tags_q.contains(&to_tag);
        let vid = if let Some(v) = vid_opt {
            let usable = vehicle_state_for(&v).ok().is_some_and(|cur| {
                synced(&cur, version)
                    && cur["status"] != "FAULTED"
                    && (allow_low_bat
                        || cur["battery_percent"].as_f64().unwrap_or(DEFAULT_MAP_BATTERY)
                            >= forced_below_q as f64)
                    && (kind != "TRANSPORT" || cur["loaded"] != true)
            });
            if usable {
                v
            } else {
                match select_best_vehicle(version, goal, forced_below_q, allow_low_bat, kind == "TRANSPORT", kind == "TRANSPORT", &[]) {
                    Ok(reassigned) => {
                        let mut state = shared.lock().unwrap();
                        if let Some(task) = state.tasks.iter_mut().find(|t| t.id == tid && t.status == "QUEUED") {
                            task.assigned_vehicle = Some(reassigned.clone());
                            task.updated_at = now();
                            log_event(
                                &mut state,
                                &tid,
                                &format!("原綁定車輛 {v} 不可用，自動改派給 {reassigned}"),
                            );
                            save(&mut state);
                        }
                        reassigned
                    }
                    Err(_) => continue,
                }
            }
        } else {
            match select_best_vehicle(version, goal, forced_below_q, allow_low_bat, kind == "TRANSPORT", kind == "TRANSPORT", &[]) {
                Ok(chosen) => chosen,
                Err(_) => continue,
            }
        };
        let action = if kind == "TRANSPORT" {
            Action::Transport { from: from_tag.clone(), to: to_tag.clone() }
        } else {
            Action::Move { target: to_tag.clone() }
        };
        let reply = submit(
            version,
            &vid,
            RequestMove {
                version: version.id,
                revision: version.stations.revision,
                request_id: req_id.clone(),
                task_id: Some(tid.clone()),
                vehicle_id: Some(vid.clone()),
                priority: Some(prio),
                action,
            },
            None,
            false,
        );
        if reply.code == 200 {
            let body: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
            let phase = body["simulation"]["phase"]
                .as_str()
                .unwrap_or("執行中（場域模擬）")
                .to_owned();
            let actual_start = body["simulation"]["path"]
                .as_array()
                .and_then(|p| p.first())
                .and_then(Value::as_str)
                .map(str::to_owned);
            let mut state = shared.lock().unwrap();
            if let Some(task) = state.tasks.iter_mut().find(|t| t.id == tid && t.status == "QUEUED") {
                let t = now();
                task.status = "RUNNING".into();
                task.assigned_vehicle = Some(vid.clone());
                if kind == "MOVE" {
                    if let Some(start_node) = actual_start.as_deref() {
                        task.from = start_node.to_owned();
                    }
                }
                task.wait_reason = None;
                task.wait_since = None;
                task.phase = phase;
                task.updated_at = t;
                task.timing.dispatched_at = Some(t);
                task.timing.accepted_at = Some(t);
                log_event(
                    &mut state,
                    "TASK",
                    &format!("自動續派任務 {tid}（{vid}：{from_tag} → {to_tag}）"),
                );
                save(&mut state);
            }
            if kind == "TRANSPORT" {
                let fc = station_code_of(version, &from_tag);
                let tc = station_code_of(version, &to_tag);
                sync_wcs_map_job(&tid, &req_id, &fc, &tc, Some(&vid), "TO_SOURCE", "RUNNING", false, None, &format!("讓位完成，{vid} 前往 {fc} 取料"));
            }
        } else if reply.code == 400 {
            let err_body: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
            let err_msg = err_body["error"].as_str().unwrap_or("任務參數無效").to_owned();
            let already_there = kind == "MOVE" && (err_msg.contains("已在") || err_msg.contains("相同") || err_msg.contains("目的地"));
            let mut state = shared.lock().unwrap();
            let mut log_msg = None;
            if let Some(task) = state.tasks.iter_mut().find(|t| t.id == tid && t.status == "QUEUED") {
                let t = now();
                if already_there {
                    task.status = "COMPLETED".into();
                    task.progress = 100;
                    task.assigned_vehicle = Some(vid.clone());
                    task.from = to_tag.clone();
                    task.phase = "車輛已在目的地站點（自動完成）".into();
                    task.note = err_msg.clone();
                    task.timing.completed_at = Some(t);
                    log_msg = Some(format!("{vid} 已在目的地 {to_tag}，自動結案"));
                } else {
                    task.status = "FAILED".into();
                    task.phase = err_msg.clone();
                    task.note = err_msg.clone();
                    log_msg = Some(format!("任務中止（參數無效）：{err_msg}"));
                }
                task.wait_reason = None;
                task.wait_since = None;
                task.updated_at = t;
            }
            if let Some(msg) = log_msg {
                log_event(&mut state, &tid, &msg);
                save(&mut state);
            }
            if kind == "TRANSPORT" {
                let fc = station_code_of(version, &from_tag);
                let tc = station_code_of(version, &to_tag);
                sync_wcs_map_job(&tid, &req_id, &fc, &tc, Some(&vid), "FAILED", "FAILED", false, None, &err_msg);
            }
        } else if reply.code == 409 {
            let err_body: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
            let err_msg = err_body["error"].as_str().unwrap_or("等待路權與讓位").to_owned();
            // Permanent topology unreachability: fail immediately instead of hanging in QUEUED.
            if err_msg.contains("依此版本的道路方向，無法") {
                let mut state = shared.lock().unwrap();
                if let Some(task) = state.tasks.iter_mut().find(|t| t.id == tid && t.status == "QUEUED") {
                    task.status = "FAILED".into();
                    task.phase = err_msg.clone();
                    task.note = err_msg.clone();
                    task.wait_reason = None;
                    task.wait_since = None;
                    task.updated_at = now();
                    log_event(&mut state, &tid, &format!("任務中止（路徑不可達）：{err_msg}"));
                    save(&mut state);
                }
                if kind == "TRANSPORT" {
                    let fc = station_code_of(version, &from_tag);
                    let tc = station_code_of(version, &to_tag);
                    sync_wcs_map_job(&tid, &req_id, &fc, &tc, Some(&vid), "FAILED", "FAILED", false, None, &err_msg);
                }
                continue;
            }
            // If an idle blocker is sitting in this queued task's corridor, trigger auto-yield now!
            let yielded_desc = yield_blockers_for_corridor(
                shared,
                version,
                &vid,
                &tid,
                if kind == "TRANSPORT" { Some(from_tag.as_str()) } else { None },
                &to_tag,
            );
            let next_reason = yielded_desc
                .map(|d| format!("等待 {d} 離開干涉區"))
                .unwrap_or(err_msg);
            let mut state = shared.lock().unwrap();
            if let Some(task) = state.tasks.iter_mut().find(|t| t.id == tid && t.status == "QUEUED") {
                if task.wait_reason.as_deref() != Some(next_reason.as_str()) {
                    task.wait_reason = Some(next_reason.clone());
                    task.phase = next_reason;
                    task.updated_at = now();
                    save(&mut state);
                }
            }
        }
    }
}

fn yield_blockers_for_corridor(
    shared: &Shared<RcsState>,
    version: &Version,
    vid: &str,
    parent_tid: &str,
    from_opt: Option<&str>,
    to_tag: &str,
) -> Option<String> {
    let cur = vehicle_state_for(vid).ok()?;
    if !synced(&cur, version) || cur["status"] == "MOVING" || cur["status"] == "FAULTED" {
        return None;
    }
    let start = cur["current_node"].as_str()?;
    let ideal_path: Vec<Point> = if let Some(pickup) = from_opt {
        let mut p1 = if start == pickup {
            let (x, y) = version.graph.nodes[start];
            vec![(start.to_owned(), x, y)]
        } else {
            shortest_avoiding(&version.graph, start, pickup, &BTreeSet::new())?
        };
        let p2 = shortest_avoiding(&version.graph, pickup, to_tag, &BTreeSet::new())?;
        p1.extend(p2.into_iter().skip(1));
        p1
    } else {
        shortest_avoiding(&version.graph, start, to_tag, &BTreeSet::new())?
    };
    let clearance = clearance_radius_mm(&version.graph);
    let mut corridor = BTreeSet::new();
    for (tag, _, _) in &ideal_path {
        expand_clearance(&version.graph, &mut corridor, tag, clearance);
    }
    let mut blockers: Vec<(String, String)> = Vec::new();
    let mut occupied_all = BTreeSet::new();
    for (other_id, _) in configured_vehicles(version) {
        if let Ok(other) = vehicle_state_for(&other_id) {
            if !synced(&other, version) { continue; }
            if let Some(occ) = other["current_node"].as_str() {
                occupied_all.insert(occ.to_owned());
                if other_id != vid && other["status"] != "MOVING" && other["status"] != "FAULTED" && corridor.contains(occ) {
                    blockers.push((other_id.to_owned(), occ.to_owned()));
                }
            }
        }
    }
    if blockers.is_empty() { return None; }
    let candidates = yield_candidates(version);
    if candidates.is_empty() { return None; }
    let mut endpoint_forbidden = BTreeSet::new();
    expand_clearance(&version.graph, &mut endpoint_forbidden, to_tag, clearance);
    if let Some(pickup) = from_opt {
        expand_clearance(&version.graph, &mut endpoint_forbidden, pickup, clearance);
    }
    let mut reserved_targets: BTreeSet<String> = occupied_all.clone();
    let mut yielded = Vec::new();
    for (blocker_id, blocker_tag) in blockers {
        let mut blocker_avoid = BTreeSet::new();
        for (other_id, _) in configured_vehicles(version) {
            if other_id == *blocker_id || other_id == vid { continue; }
            if let Ok(other) = vehicle_state_for(&other_id) {
                if synced(&other, version) && other["status"] != "MOVING" {
                    if let Some(occ) = other["current_node"].as_str() {
                        expand_clearance(&version.graph, &mut blocker_avoid, occ, clearance);
                    }
                }
            }
        }
        let mut best_yield: Option<(u8, f64, String)> = None;
        for (prio, cand) in &candidates {
            if corridor.contains(cand) || reserved_targets.contains(cand) || blocker_avoid.contains(cand) { continue; }
            if let Some(p) = shortest_avoiding(&version.graph, &blocker_tag, cand, &blocker_avoid) {
                let len = path_length_mm(&p);
                if better_yield_candidate(&best_yield, *prio, len) {
                    best_yield = Some((*prio, len, cand.clone()));
                }
            }
        }
        if best_yield.is_none() {
            let min_sep = clearance * 1.2;
            for (prio, cand) in &candidates {
                if endpoint_forbidden.contains(cand) || reserved_targets.contains(cand) || blocker_avoid.contains(cand) { continue; }
                if let Some(p) = shortest_avoiding(&version.graph, &blocker_tag, cand, &blocker_avoid) {
                    if paths_space_time_clear(&ideal_path, &p, min_sep) {
                        let len = path_length_mm(&p);
                        if better_yield_candidate(&best_yield, *prio, len) {
                            best_yield = Some((*prio, len, cand.clone()));
                        }
                    }
                }
            }
        }
        let Some((_, _, y_tag)) = best_yield else { continue; };
        reserved_targets.insert(y_tag.clone());
        let y_req = uuid::Uuid::new_v4().to_string();
        let y_reply = submit(
            version,
            &blocker_id,
            RequestMove {
                version: version.id,
                revision: version.stations.revision,
                request_id: y_req.clone(),
                task_id: Some(format!("YLD-{}", y_req.get(..8).unwrap_or(&y_req))),
                vehicle_id: Some(blocker_id.clone()),
                priority: Some("URGENT".into()),
                action: Action::Move { target: y_tag.clone() },
            },
            None,
            false,
        );
        if y_reply.code == 200 {
            let mut state = shared.lock().unwrap();
            let y_tid = record_map_task(&mut state, &blocker_id, &y_req, "YIELD", &blocker_tag, &y_tag, false, &format!("自動讓位至 Tag {y_tag}"), "YLD");
            if let Some(yt) = state.tasks.iter_mut().find(|t| t.id == y_tid) {
                yt.parent_task = Some(parent_tid.to_owned());
            }
            save(&mut state);
            yielded.push(format!("{blocker_id} → Tag {y_tag}"));
        }
    }
    (!yielded.is_empty()).then(|| yielded.join("、"))
}

fn try_auto_yield_and_queue(
    shared: &Shared<RcsState>,
    version: &Version,
    vid: &str,
    req_id: &str,
    kind: &str,
    from_opt: Option<&str>,
    to_tag: &str,
    source_prefix: &str,
) -> Option<Response> {
    let cur = vehicle_state_for(vid).ok()?;
    if !synced(&cur, version) || cur["status"] == "MOVING" || cur["status"] == "FAULTED" {
        return None;
    }
    let start = cur["current_node"].as_str()?;
    let ideal_path: Vec<Point> = if let Some(pickup) = from_opt {
        let mut p1 = if start == pickup {
            let (x, y) = version.graph.nodes[start];
            vec![(start.to_owned(), x, y)]
        } else {
            shortest_avoiding(&version.graph, start, pickup, &BTreeSet::new())?
        };
        let p2 = shortest_avoiding(&version.graph, pickup, to_tag, &BTreeSet::new())?;
        p1.extend(p2.into_iter().skip(1));
        p1
    } else {
        shortest_avoiding(&version.graph, start, to_tag, &BTreeSet::new())?
    };
    let clearance = clearance_radius_mm(&version.graph);
    let mut corridor = BTreeSet::new();
    for (tag, _, _) in &ideal_path {
        expand_clearance(&version.graph, &mut corridor, tag, clearance);
    }
    // Find idle, online, non-faulted blockers sitting inside the requester's corridor.
    let mut blockers: Vec<(String, String)> = Vec::new();
    let mut occupied_all = BTreeSet::new();
    for (other_id, _) in configured_vehicles(version) {
        if let Ok(other) = vehicle_state_for(&other_id) {
            if !synced(&other, version) {
                continue;
            }
            if let Some(occ) = other["current_node"].as_str() {
                occupied_all.insert(occ.to_owned());
                if other_id != vid
                    && other["status"] != "MOVING"
                    && other["status"] != "FAULTED"
                    && corridor.contains(occ)
                {
                    blockers.push((other_id.to_owned(), occ.to_owned()));
                }
            }
        }
    }
    if blockers.is_empty() {
        return None;
    }
    let candidates = yield_candidates(version);
    if candidates.is_empty() {
        let names: Vec<String> = blockers.iter().map(|(b, t)| format!("{b}（Tag {t}）")).collect();
        return Some(error(
            409,
            &format!(
                "路徑被 {} 阻擋；目前地圖尚未設定「避讓／待命」點位，請先在地圖管理新增避讓點。",
                names.join("、")
            ),
        ));
    }
    let mut endpoint_forbidden = BTreeSet::new();
    expand_clearance(&version.graph, &mut endpoint_forbidden, to_tag, clearance);
    if let Some(pickup) = from_opt {
        expand_clearance(&version.graph, &mut endpoint_forbidden, pickup, clearance);
    }
    let mut yield_plans: Vec<(String, String, String)> = Vec::new();
    let mut reserved_yields = occupied_all.clone();
    for (blocker_id, blocker_tag) in &blockers {
        let mut blocker_avoid = BTreeSet::new();
        for (other_id, _) in configured_vehicles(version) {
            if other_id == *blocker_id || other_id == vid { continue; }
            if let Ok(other) = vehicle_state_for(&other_id) {
                if synced(&other, version) && other["status"] != "MOVING" {
                    if let Some(occ) = other["current_node"].as_str() {
                        expand_clearance(&version.graph, &mut blocker_avoid, occ, clearance);
                    }
                }
            }
        }
        // Tier 1 (Safest): off-corridor branch yield/standby/idle point, respecting Yield > Standby > Idle.
        let mut best_yield: Option<(u8, f64, String)> = None;
        for (prio, cand) in &candidates {
            if corridor.contains(cand) || reserved_yields.contains(cand) || blocker_avoid.contains(cand) {
                continue;
            }
            if let Some(p) = shortest_avoiding(&version.graph, blocker_tag, cand, &blocker_avoid) {
                let len = path_length_mm(&p);
                if better_yield_candidate(&best_yield, *prio, len) {
                    best_yield = Some((*prio, len, cand.clone()));
                }
            }
        }
        // Tier 2 (Fallback for one-way ring loops): forward ring yield to a standby point
        // outside the requester's pickup/drop endpoints, verified by full space-time separation.
        if best_yield.is_none() {
            let min_sep = clearance * 1.2;
            for (prio, cand) in &candidates {
                if endpoint_forbidden.contains(cand) || reserved_yields.contains(cand) || blocker_avoid.contains(cand) {
                    continue;
                }
                if let Some(p) = shortest_avoiding(&version.graph, blocker_tag, cand, &blocker_avoid) {
                    if paths_space_time_clear(&ideal_path, &p, min_sep) {
                        let len = path_length_mm(&p);
                        if better_yield_candidate(&best_yield, *prio, len) {
                            best_yield = Some((*prio, len, cand.clone()));
                        }
                    }
                }
            }
        }
        let Some((_, _, y_tag)) = best_yield else {
            return Some(error(
                409,
                &format!("路徑被 {blocker_id}（Tag {blocker_tag}）阻擋，且目前沒有可達的空閒避讓點。"),
            ));
        };
        reserved_yields.insert(y_tag.clone());
        yield_plans.push((blocker_id.clone(), blocker_tag.clone(), y_tag));
    }
    // Queue the main EBD task first, then dispatch YIELD moves for each blocker.
    let from_tag = from_opt.unwrap_or(start).to_owned();
    let wait_desc = yield_plans
        .iter()
        .map(|(b, _, y)| format!("{b} → Tag {y}"))
        .collect::<Vec<_>>()
        .join("、");
    let parent_tid = {
        let mut state = shared.lock().unwrap();
        let t = now();
        let short = req_id.get(..8).unwrap_or(req_id);
        let tid = format!("{source_prefix}-{short}");
        state.tasks.push(Task {
            id: tid.clone(),
            kind: kind.to_owned(),
            priority: "NORMAL".into(),
            parent_task: None,
            job_id: None,
            allow_loaded: false,
            charge_move: false,
            request_id: req_id.to_owned(),
            from: from_tag.clone(),
            to: to_tag.to_owned(),
            status: "QUEUED".into(),
            progress: 0,
            phase: format!("等待自動讓位（{wait_desc}）"),
            created_at: t,
            updated_at: t,
            note: format!("自動讓位排程（{vid}）"),
            dispatch_issue: None,
            execution_fault: None,
            last_seq: 0,
            assigned_vehicle: Some(vid.to_owned()),
            requested_vehicle: Some(vid.to_owned()),
            wait_reason: Some(format!("等待 {wait_desc} 離開干涉區")),
            wait_since: Some(t),
            timing: TaskTiming::default(),
            routes: Vec::new(),
            created_by: Some("SYSTEM:RCS".into()),
            canceled_by: None,
        });
        log_event(
            &mut state,
            "SYSTEM",
            &format!("場域任務 {tid}（{vid}）觸發自動讓位：{wait_desc}"),
        );
        save(&mut state);
        tid
    };
    if kind == "TRANSPORT" {
        let fc = station_code_of(version, &from_tag);
        let tc = station_code_of(version, to_tag);
        sync_wcs_map_job(
            &parent_tid,
            req_id,
            &fc,
            &tc,
            Some(vid),
            "WAIT_SOURCE",
            "QUEUED",
            false,
            Some(&format!("等待 {wait_desc} 離開干涉區")),
            &format!("已建立 場域搬運作業，等待 {wait_desc} 自動讓位後出發"),
        );
    }
    let mut yielded = Vec::new();
    for (blocker_id, blocker_tag, y_tag) in yield_plans {
        let y_req = uuid::Uuid::new_v4().to_string();
        let y_reply = submit(
            version,
            &blocker_id,
            RequestMove {
                version: version.id,
                revision: version.stations.revision,
                request_id: y_req.clone(),
                task_id: Some(format!("YLD-{}", y_req.get(..8).unwrap_or(&y_req))),
                vehicle_id: Some(blocker_id.clone()),
                priority: Some("URGENT".into()),
                action: Action::Move { target: y_tag.clone() },
            },
            None,
            false,
        );
        if y_reply.code == 200 {
            let mut state = shared.lock().unwrap();
            let y_tid = record_map_task(
                &mut state,
                &blocker_id,
                &y_req,
                "YIELD",
                &blocker_tag,
                &y_tag,
                false,
                &format!("自動讓位前往 Tag {y_tag}"),
                "YLD",
            );
            if let Some(tk) = state.tasks.iter_mut().find(|t| t.id == y_tid) {
                tk.parent_task = Some(parent_tid.clone());
            }
            save(&mut state);
            yielded.push(json!({"vehicle_id": blocker_id, "from": blocker_tag, "to": y_tag, "task_id": y_tid}));
        }
    }
    Some(ok(json!({
        "queued": true,
        "task_id": parent_tid,
        "vehicle_id": vid,
        "wait_reason": format!("等待 {wait_desc} 自動讓位後出發"),
        "yielding": yielded
    })))
}

pub(crate) fn reservations(state: &RcsState) -> Vec<Value> {
    let Some(version) = state.maps.active_custom_map() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (vid, _) in configured_vehicles(version) {
        if let Ok(sample) = vehicle_state_for(&vid) {
            if synced(&sample, version) && sample["status"] == "MOVING" {
                let path = sample["remaining_path"]
                    .as_array()
                    .or_else(|| sample["path"].as_array())
                    .cloned()
                    .unwrap_or_default();
                let sim_id = sample["id"].as_str().unwrap_or("");
                let task_id = state
                    .tasks
                    .iter()
                    .find(|t| t.request_id == sim_id)
                    .map(|t| t.id.clone())
                    .unwrap_or_else(|| sim_id.to_owned());
                if path.len() >= 2 {
                    out.push(json!({"vehicle_id": vid, "task_id": task_id, "path": path}));
                }
            }
        }
    }
    out
}

pub(crate) fn stations_view(state: &RcsState) -> Option<Value> {
    let version = state.maps.active_custom_map()?;
    let vehicles = fleet(state).unwrap_or_default();
    let active_res = reservations(state);
    let mut stations = Vec::new();
    for (tag, mapping) in &version.stations.by_tag {
        if mapping.purpose == StationPurpose::Waypoint {
            continue;
        }
        let occupants: Vec<Value> = vehicles
            .iter()
            .filter(|v| {
                v["current_node"].as_str() == Some(tag.as_str())
                    || v["station"].as_str() == Some(tag.as_str())
            })
            .map(|v| {
                json!({
                    "vehicle_id": v["vehicle_id"],
                    "online": v["online"],
                    "observed_at": v["sample_at"],
                })
            })
            .collect();
        let mut res_list: Vec<Value> = Vec::new();
        for r in &active_res {
            let on_path = r["path"]
                .as_array()
                .is_some_and(|p| p.iter().any(|n| n.as_str() == Some(tag.as_str())));
            if on_path {
                res_list.push(json!({
                    "node": tag,
                    "vehicle_id": r["vehicle_id"],
                    "task_id": r["task_id"],
                }));
            }
        }
        stations.push(json!({
            "node": tag,
            "code": mapping.code,
            "label": mapping.label,
            "purpose": mapping.purpose,
            "occupants": occupants,
            "reservations": res_list,
        }));
    }
    Some(json!({
        "stations": stations,
        "observations": vehicles,
        "scope": "ebd active map stations"
    }))
}

pub(crate) fn cancel_task(shared: &Shared<RcsState>, task_id: &str) -> Response {
    let (vid, version) = {
        let mut state = shared.lock().unwrap();
        let Some(pos) = state.tasks.iter().position(|t| t.id == task_id) else {
            return error(404, "找不到指定的 場域任務。");
        };
        if terminal(&state.tasks[pos].status) {
            return error(409, "此 場域任務已結束。");
        }
        if state.tasks[pos].status == "QUEUED" {
            let t = now();
            let vid = state.tasks[pos].assigned_vehicle.clone().unwrap_or_default();
            state.tasks[pos].status = "CANCELED".into();
            state.tasks[pos].phase = "已取消排隊（等待讓位）".into();
            state.tasks[pos].wait_reason = None;
            state.tasks[pos].wait_since = None;
            state.tasks[pos].updated_at = t;
            state.tasks[pos].timing.canceled_at = Some(t);
            log_event(&mut state, "TASK", &format!("已取消排隊中的 場域任務 {task_id}（{vid}）"));
            save(&mut state);
            return ok(json!({"ok": true, "task_id": task_id, "vehicle_id": vid}));
        }
        let Some(vid) = state.tasks[pos].assigned_vehicle.clone() else {
            return error(409, "此 場域任務沒有指派車輛。");
        };
        let Some(version) = state.maps.active_custom_map().cloned() else {
            return error(409, "目前沒有啟用的 場域地圖版本。");
        };
        (vid, version)
    };
    let reply = submit(
        &version,
        &vid,
        RequestMove {
            version: version.id,
            revision: version.stations.revision,
            request_id: uuid::Uuid::new_v4().to_string(),
            task_id: Some(task_id.to_owned()),
            vehicle_id: Some(vid.clone()),
            priority: None,
            action: Action::Cancel,
        },
        None,
        false,
    );
    if reply.code != 200 {
        return reply;
    }
    let body: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
    let stop_node = body["simulation"]["current_node"]
        .as_str()
        .unwrap_or("未知");
    let mut state = shared.lock().unwrap();
    if let Some(task) = state.tasks.iter_mut().find(|t| t.id == task_id && !terminal(&t.status)) {
        let t = now();
        task.status = "CANCELED".into();
        task.phase = format!("已取消（停靠於 Tag {stop_node}）");
        task.updated_at = t;
        task.timing.canceled_at = Some(t);
        log_event(
            &mut state,
            "TASK",
            &format!("已取消任務 {task_id}（{vid} 停靠於 Tag {stop_node}）"),
        );
        save(&mut state);
    }
    ok(json!({"ok": true, "task_id": task_id, "vehicle_id": vid, "stopped_at": stop_node}))
}

fn path_length_mm(path: &[Point]) -> f64 {
    path.windows(2).map(|w| distance(&w[0], &w[1])).sum()
}

fn select_best_vehicle(
    version: &Version,
    goal_tag: &str,
    forced_below: u8,
    allow_low_battery: bool,
    require_empty: bool,
    allow_same_node: bool,
    exclude_vehicles: &[String],
) -> Result<String, String> {
    let configured = configured_vehicles(version);
    if configured.is_empty() {
        return Err("目前 啟用地圖尚未設定任何模擬車。".into());
    }
    let mut states: Vec<(String, Value)> = Vec::new();
    for (vid, _) in &configured {
        if let Ok(cur) = vehicle_state_for(&vid) {
            if synced(&cur, version) {
                states.push(((*vid).to_owned(), cur));
            }
        }
    }
    let clearance = clearance_radius_mm(&version.graph);
    let mut best_clear: Option<(f64, String)> = None;
    let mut best_ideal: Option<(f64, String)> = None;
    let mut busy_count = 0usize;
    let mut fault_count = 0usize;
    let mut low_bat_count = 0usize;
    let mut loaded_count = 0usize;
    for (vid, cur) in &states {
        if exclude_vehicles.iter().any(|ex| ex == vid) {
            busy_count += 1;
            continue;
        }
        let status = cur["status"].as_str().unwrap_or("");
        if status == "MOVING" {
            busy_count += 1;
            continue;
        }
        if status == "FAULTED" {
            fault_count += 1;
            continue;
        }
        if require_empty && cur["loaded"] == true {
            loaded_count += 1;
            continue;
        }
        let Some(start) = cur["current_node"].as_str() else {
            continue;
        };
        if !allow_same_node && start == goal_tag {
            continue;
        }
        let bat = cur["battery_percent"].as_f64().unwrap_or(DEFAULT_MAP_BATTERY);
        if !allow_low_battery && bat < forced_below as f64 {
            low_bat_count += 1;
            continue;
        }
        let mut blocked = BTreeSet::new();
        for (other_id, other) in &states {
            if other_id == vid {
                continue;
            }
            if other["status"] == "MOVING" {
                let nodes = other["remaining_path"]
                    .as_array()
                    .or_else(|| other["path"].as_array());
                for node in nodes.into_iter().flatten().filter_map(Value::as_str) {
                    expand_clearance(&version.graph, &mut blocked, node, clearance);
                }
            } else if let Some(occ) = other["current_node"].as_str() {
                expand_clearance(&version.graph, &mut blocked, occ, clearance);
            }
        }
        if start == goal_tag {
            if !blocked.contains(goal_tag) {
                best_clear = Some((0.0, vid.clone()));
            } else if best_ideal.is_none() {
                best_ideal = Some((0.0, vid.clone()));
            }
            continue;
        }
        if !blocked.contains(goal_tag) {
            if let Some(p) = shortest_avoiding(&version.graph, start, goal_tag, &blocked) {
                let cost = path_length_mm(&p);
                if best_clear.as_ref().is_none_or(|(best_cost, _)| cost < *best_cost) {
                    best_clear = Some((cost, vid.clone()));
                }
                continue;
            }
        }
        // Fallback: reachable without blockers (allows caller to trigger auto-yield for the blocker!).
        if let Some(p) = shortest_avoiding(&version.graph, start, goal_tag, &BTreeSet::new()) {
            let cost = path_length_mm(&p);
            if best_ideal.as_ref().is_none_or(|(best_cost, _)| cost < *best_cost) {
                best_ideal = Some((cost, vid.clone()));
            }
        }
    }
    if let Some((_, vid)) = best_clear.or(best_ideal) {
        return Ok(vid);
    }
    if loaded_count > 0 && busy_count == 0 && fault_count == 0 && low_bat_count == 0 {
        Err("所有可用車輛目前皆已載貨，禁止重複取料（防雙料碰撞）；請先卸料或於車況卡按「人工確認空車」。".into())
    } else if busy_count > 0 {
        Err("目前沒有空閒的模擬車輛可供自動派車，請等候現有任務完成。".into())
    } else if fault_count > 0 {
        Err("場域車輛處於異常狀態，請先執行故障復歸。".into())
    } else if low_bat_count > 0 {
        Err("可用車輛電量皆低於強制回充門檻，請先前往充電站回充。".into())
    } else if loaded_count > 0 {
        Err("剩餘空閒車輛目前皆已載貨，禁止重複取料；請先卸料或於車況卡按「人工確認空車」。".into())
    } else {
        Err("目前沒有可抵達目標站點的可用 場域車輛。".into())
    }
}

pub(crate) fn rcs(shared: &Shared<RcsState>, request: &Request) -> Response {
    if request.method == "GET" {
        let operating = {
            let state = shared.lock().unwrap();
            state.maps.operating(state.auto_dispatch)
        };
        return match vehicle_state() {
            Ok(simulation) => ok(json!({"simulation":simulation,"operating":operating})),
            Err(reason) => response(502, json!({"error":reason,"operating":operating})),
        };
    }
    let movement: RequestMove = match parse(request) {
        Ok(value) => value,
        Err(reply) => return reply,
    };
    let state = shared.lock().unwrap();
    if state.storage_error.is_some() {
        return error(503, "RCS 儲存異常，暫停派發。");
    }
    let Some(version) = state.maps.find(movement.version).filter(|v| v.ebd) else {
        return error(404, "找不到指定的 場域地圖版本。");
    };
    let active = state.maps.active == version.id;
    let bench = state.maps.active_custom_map().is_none()
        && std::env::var("RCS_EBD_FACTORY_VERSION")
            .ok()
            .and_then(|v| v.parse().ok())
            == Some(version.id);
    if !active && !bench {
        return error(409, "請先在 RCS 啟用這個 場域地圖版本。");
    }
    if active
        && matches!(
            movement.action,
            Action::Move { .. } | Action::Transport { .. }
        )
        && !state.auto_dispatch
    {
        return error(409, "新任務派發已暫停。");
    }
    if let Action::Speed { speed } = movement.action {
        let applied = set_sim_speed(speed);
        let version_clone = version.clone();
        drop(state);
        for (vid, _) in configured_vehicles(&version_clone) {
            let _ = send_to(
                &vid,
                Command {
                    id: uuid::Uuid::new_v4().to_string(),
                    task_id: None,
                    version: version_clone.id,
                    revision: version_clone.stations.revision,
                    expected: None,
                    path: Vec::new(),
                    reset: false,
                    map: None,
                    pickup_index: None,
                    charging_tags: None,
                    cancel: false,
                    fault: None,
                    speed_multiplier: Some(applied),
                    set_battery: None,
                    carry_loaded: false,
                    clear_cargo: false,
                },
            );
        }
        return ok(json!({"ok":true,"sim_speed":applied}));
    }
    if let Action::PrepEcs { ref ready, ref empty } = movement.action {
        let version_clone = version.clone();
        let ready_list = ready.clone();
        let empty_list = empty.clone();
        drop(state);
        for tag in &ready_list {
            let code = station_code_of(&version_clone, tag);
            let _ = http(
                workflow::ECS,
                "POST",
                "/api/equipment/sim/signals",
                json!({"id": code, "material_ready": true, "can_receive": true, "fault": false, "auto_complete": true}),
            );
        }
        for tag in &empty_list {
            let code = station_code_of(&version_clone, tag);
            let _ = http(
                workflow::ECS,
                "POST",
                "/api/equipment/sim/signals",
                json!({"id": code, "material_ready": false, "can_receive": true, "fault": false, "auto_complete": true}),
            );
        }
        return ok(json!({"ok": true, "ready": ready_list.len(), "empty": empty_list.len()}));
    }
    if matches!(movement.action, Action::ResetEnv) {
        let version_clone = version.clone();
        drop(state);
        let _dispatch_lock = dispatch_guard();
        let canceled_list: Vec<(String, String, String, String, bool)> = {
            let mut s = shared.lock().unwrap();
            let t = now();
            let mut list = Vec::new();
            for task in s.tasks.iter_mut() {
                if is_map_task_id(&task.id) && !terminal(&task.status) {
                    task.status = "CANCELED".into();
                    task.phase = "已由操作員重置測試環境".into();
                    task.wait_reason = None;
                    task.wait_since = None;
                    task.updated_at = t;
                    task.timing.canceled_at = Some(t);
                    list.push((
                        task.id.clone(),
                        task.request_id.clone(),
                        task.from.clone(),
                        task.to.clone(),
                        task.kind == "TRANSPORT",
                    ));
                }
            }
            if !list.is_empty() {
                save(&mut s);
            }
            list
        };
        for (tid, req_id, from_t, to_t, is_tr) in &canceled_list {
            if *is_tr {
                let fc = station_code_of(&version_clone, from_t);
                let tc = station_code_of(&version_clone, to_t);
                sync_wcs_map_job(tid, req_id, &fc, &tc, None, "CANCELED", "CANCELED", false, None, "操作員一鍵重置測試環境");
            }
        }
        let mut reset_count = 0usize;
        for (vid, spawn_tag) in configured_vehicles(&version_clone) {
            if let Ok(cur) = vehicle_state_for(&vid) {
                let r = reset_vehicle(&version_clone, &vid, &spawn_tag, &cur, uuid::Uuid::new_v4().to_string());
                if r.code == 200 {
                    reset_count += 1;
                }
            }
        }
        let _ = http(workflow::ECS, "POST", "/api/equipment/sim/batch-material", json!({"material_ready": false}));
        {
            let mut s = shared.lock().unwrap();
            log_event(
                &mut s,
                "SYSTEM",
                &format!(
                    "操作員一鍵重置測試環境：取消 {} 筆未完成任務、{} 台模擬車歸位並清空 ECS 物料狀態",
                    canceled_list.len(),
                    reset_count
                ),
            );
            save(&mut s);
        }
        return ok(json!({"ok": true, "canceled": canceled_list.len(), "reset_vehicles": reset_count}));
    }
    if matches!(movement.action, Action::UnlockDeadlock) {
        let version_clone = version.clone();
        drop(state);
        let _dispatch_lock = dispatch_guard();
        let mut unlocked = 0usize;
        let stuck: Vec<String> = {
            let mut s = shared.lock().unwrap();
            let t = now();
            let mut ids = Vec::new();
            for task in s.tasks.iter_mut() {
                if is_map_task_id(&task.id)
                    && task.status == "QUEUED"
                    && t.saturating_sub(task.wait_since.unwrap_or(task.created_at)) >= 10_000
                {
                    task.status = "CANCELED".into();
                    task.phase = "已由操作員一鍵解除互鎖".into();
                    task.wait_reason = None;
                    task.updated_at = t;
                    task.timing.canceled_at = Some(t);
                    ids.push(task.id.clone());
                    unlocked += 1;
                }
            }
            if unlocked > 0 {
                log_event(
                    &mut s,
                    "SYSTEM",
                    &format!("操作員一鍵解除 {unlocked} 筆互鎖等待任務（{}）", ids.join("、")),
                );
                save(&mut s);
            }
            ids
        };
        let _ = version_clone;
        return ok(json!({"ok":true,"unlocked":unlocked,"tasks":stuck}));
    }
    if matches!(movement.action, Action::Reset)
        && movement.vehicle_id.as_deref().is_none_or(str::is_empty)
    {
        if let Err(reason) = initialize(version) {
            return error(409, &reason);
        }
        return match vehicle_state() {
            Ok(simulation) => ok(json!({"simulation":simulation,"synced_all":true})),
            Err(reason) => error(502, &reason),
        };
    }
    let requested_vid = movement
        .vehicle_id
        .as_deref()
        .filter(|id| !id.is_empty())
        .map(str::to_owned);
    let req_id_copy = movement.request_id.clone();
    let req_priority = if movement.priority.as_deref().is_some_and(|p| p.eq_ignore_ascii_case("URGENT")) {
        "URGENT".to_owned()
    } else {
        "NORMAL".to_owned()
    };
    let task_meta = match &movement.action {
        Action::Move { target } => Some(("MOVE", None, target.clone())),
        Action::Transport { from, to } => Some(("TRANSPORT", Some(from.clone()), to.clone())),
        Action::Reset | Action::Cancel | Action::Fault { .. } | Action::Recover | Action::Speed { .. } | Action::SetBattery { .. } | Action::ClearCargo | Action::PrepEcs { .. } | Action::UnlockDeadlock | Action::ResetEnv => None,
    };
    let is_cancel = matches!(movement.action, Action::Cancel);
    let is_fault = matches!(movement.action, Action::Fault { .. });
    let is_recover = matches!(movement.action, Action::Recover);
    let is_clear_cargo = matches!(movement.action, Action::ClearCargo);
    let version_clone = version.clone();
    let forced_below = state.charging.policy.forced_below;
    drop(state);
    let _dispatch_lock = dispatch_guard();
    if let Some((kind, ref from_opt, ref tgt)) = task_meta {
        if uuid::Uuid::parse_str(&req_id_copy).is_err() {
            return error(400, "請提供有效的模擬任務編號（UUID 格式）。");
        }
        if let Err(reason) = validate_map_route_reachable(
            &version_clone,
            kind,
            from_opt.as_deref(),
            tgt,
            requested_vid.as_deref(),
        ) {
            return error(400, &reason);
        }
    }
    let chg_tags = charging_tags_of(&version_clone);
    let auto_selected = requested_vid.is_none();
    let vid = if let Some(v) = requested_vid {
        v
    } else if let Some((kind, ref from_opt, ref tgt)) = task_meta {
        let goal = from_opt.as_deref().unwrap_or(tgt.as_str());
        match select_best_vehicle(&version_clone, goal, forced_below, chg_tags.contains(tgt), kind == "TRANSPORT", kind == "TRANSPORT", &[]) {
            Ok(chosen) => chosen,
            Err(reason) if reason.contains("目前沒有空閒的模擬車輛") => {
                let f_tag = from_opt.as_deref().unwrap_or(tgt.as_str());
                return queue_unassigned_task(shared, &version_clone, &req_id_copy, kind, f_tag, tgt, &req_priority, "RCS", None);
            }
            Err(reason) => return error(409, &reason),
        }
    } else {
        VEHICLE.to_owned()
    };
    if let Some((kind, _, ref tgt)) = task_meta {
        if let Ok(cur) = vehicle_state_for(&vid) {
            if kind == "TRANSPORT" && cur["loaded"] == true {
                return error(409, &format!("{vid} 目前車上已載貨，禁止重複取料（防雙料碰撞）；請先卸料或於車況卡按「人工確認空車」。"));
            }
            if !chg_tags.contains(tgt) {
                let bat = cur["battery_percent"].as_f64().unwrap_or(DEFAULT_MAP_BATTERY);
                if bat < forced_below as f64 {
                    return error(409, &format!("{vid} 電量低於強制回充門檻（{forced_below}%），請先前往充電站回充。"));
                }
            }
        }
    }
    if let Some(("TRANSPORT", Some(ref from_tag), ref to_tag)) = task_meta {
        if let Err((reason, wcs_step)) = check_ecs_ready(&version_clone, from_tag, to_tag) {
            return queue_for_ecs_wait(
                shared,
                &version_clone,
                &vid,
                &req_id_copy,
                from_tag,
                to_tag,
                &req_priority,
                &reason,
                wcs_step,
                "RCS",
            );
        }
    }
    let mut movement = movement;
    if movement.task_id.is_none() && task_meta.is_some() {
        movement.task_id = Some(format!(
            "RCS-{}",
            movement.request_id.get(..8).unwrap_or(&movement.request_id)
        ));
    }
    let reply = submit(&version_clone, &vid, movement, None, bench);
    if reply.code == 409 {
        if let Some((kind, ref from_opt, ref to_tag)) = task_meta {
            if let Some(yield_resp) = try_auto_yield_and_queue(
                shared,
                &version_clone,
                &vid,
                &req_id_copy,
                kind,
                from_opt.as_deref(),
                to_tag,
                "RCS",
            ) {
                if req_priority == "URGENT" {
                    let mut s = shared.lock().unwrap();
                    if let Some(t) = s.tasks.iter_mut().find(|tk| tk.request_id == req_id_copy) {
                        t.priority = "URGENT".into();
                        save(&mut s);
                    }
                }
                return yield_resp;
            }
            if auto_selected {
                let err_body: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
                let err_msg = err_body["error"].as_str().unwrap_or("");
                if err_msg.contains("被其他模擬車占用") || err_msg.contains("正在執行模擬移動") {
                    let f_tag = from_opt.as_deref().unwrap_or(to_tag.as_str());
                    return queue_unassigned_task(shared, &version_clone, &req_id_copy, kind, f_tag, to_tag, &req_priority, "RCS", Some(err_msg));
                }
            }
        }
    }
    if reply.code == 200 && is_clear_cargo {
        let mut state = shared.lock().unwrap();
        log_event(&mut state, "SYSTEM", &format!("操作員人工確認 {vid} 現場已清空貨物（空車）"));
        save(&mut state);
        return reply;
    }
    if reply.code == 200 && (is_cancel || is_fault || is_recover) {
        let body: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
        let stop_node = body["simulation"]["current_node"].as_str().unwrap_or("未知");
        let mut state = shared.lock().unwrap();
        let t = now();
        let mut changed = false;
        let mut wcs_updates: Vec<(String, String, String, String, &'static str, String)> = Vec::new();
        for task in state.tasks.iter_mut().filter(|tk| {
            tk.assigned_vehicle.as_deref() == Some(vid.as_str())
                && is_map_task_id(&tk.id)
                && !terminal(&tk.status)
        }) {
            if is_cancel {
                task.status = "CANCELED".into();
                task.phase = format!("已取消（停靠於 Tag {stop_node}）");
                task.timing.canceled_at = Some(t);
                if task.kind == "TRANSPORT" {
                    wcs_updates.push((task.id.clone(), task.request_id.clone(), task.from.clone(), task.to.clone(), "CANCELED", task.phase.clone()));
                }
            } else if is_fault {
                task.status = "INTERRUPTED".into();
                task.phase = body["simulation"]["phase"]
                    .as_str()
                    .unwrap_or("場域模擬異常")
                    .to_owned();
                task.timing.interrupted_at = Some(t);
                if task.kind == "TRANSPORT" {
                    wcs_updates.push((task.id.clone(), task.request_id.clone(), task.from.clone(), task.to.clone(), "INTERRUPTED", task.phase.clone()));
                }
            } else if is_recover {
                task.status = "CANCELED".into();
                task.phase = format!("已人工復歸（停靠於 Tag {stop_node}）");
                task.timing.canceled_at = Some(t);
                if task.kind == "TRANSPORT" {
                    wcs_updates.push((task.id.clone(), task.request_id.clone(), task.from.clone(), task.to.clone(), "CANCELED", task.phase.clone()));
                }
            }
            task.updated_at = t;
            changed = true;
        }
        if changed || is_fault || is_recover {
            let msg = if is_cancel {
                format!("已取消 {vid} 的 場域任務（停靠於 Tag {stop_node}）")
            } else if is_fault {
                format!("{vid} 觸發 場域模擬異常（停靠於 Tag {stop_node}）")
            } else {
                format!("{vid} 已完成故障復歸（停靠於 Tag {stop_node}）")
            };
            log_event(&mut state, "SYSTEM", &msg);
            save(&mut state);
        }
        drop(state);
        for (tid, rid, ft, tt, st, ph) in wcs_updates {
            let fc = station_code_of(&version_clone, &ft);
            let tc = station_code_of(&version_clone, &tt);
            sync_wcs_map_job(&tid, &rid, &fc, &tc, Some(&vid), "TO_SOURCE", st, false, if st == "INTERRUPTED" { Some(&ph) } else { None }, &ph);
        }
        return reply;
    }
    if reply.code == 200 {
        if let Some((kind, from_opt, to_tag)) = task_meta {
            let mut body: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
            let from_tag = from_opt.unwrap_or_else(|| {
                body["simulation"]["path"]
                    .as_array()
                    .and_then(|p| p.first())
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned()
            });
            let phase = body["simulation"]["phase"]
                .as_str()
                .unwrap_or("執行中（場域模擬）")
                .to_owned();
            let chg = charging_tags_of(&version_clone).contains(&to_tag) && kind == "MOVE";
            let mut state = shared.lock().unwrap();
            let tid = record_map_task(&mut state, &vid, &req_id_copy, kind, &from_tag, &to_tag, chg, &phase, "RCS");
            if req_priority == "URGENT" {
                if let Some(t) = state.tasks.iter_mut().find(|tk| tk.id == tid) {
                    t.priority = "URGENT".into();
                    save(&mut state);
                }
            }
            drop(state);
            if kind == "TRANSPORT" {
                let fc = station_code_of(&version_clone, &from_tag);
                let tc = station_code_of(&version_clone, &to_tag);
                sync_wcs_map_job(&tid, &req_id_copy, &fc, &tc, Some(&vid), "TO_SOURCE", "RUNNING", false, None, &format!("RCS 已指派 {vid} 執行 場域搬運，前往 {fc} 取料"));
            }
            body["task_id"] = json!(tid);
            return ok(body);
        }
    }
    reply
}

#[derive(Deserialize)]
struct ExternalMove {
    version: u64,
    request_id: String,
    #[serde(default)]
    from: String,
    to: String,
    #[serde(default)]
    vehicle_id: Option<String>,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    priority: Option<String>,
    #[serde(default)]
    job_id: Option<String>,
    #[serde(default)]
    created_by: Option<String>,
    #[serde(default)]
    require_empty: bool,
    #[serde(default)]
    exclude_vehicles: Vec<String>,
}

fn resolve_tag<'a>(version: &'a Version, key: &str) -> Option<&'a str> {
    version
        .stations
        .by_tag
        .iter()
        .find(|(_, station)| !station.code.is_empty() && station.code.eq_ignore_ascii_case(key))
        .map(|(tag, _)| tag.as_str())
        .or_else(|| {
            version
                .graph
                .nodes
                .get_key_value(key)
                .map(|(tag, _)| tag.as_str())
        })
}

pub(crate) fn external_move(shared: &Shared<RcsState>, request: &Request) -> Response {
    let input: ExternalMove = match parse(request) {
        Ok(value) => value,
        Err(reply) => return reply,
    };
    let state = shared.lock().unwrap();
    if state.storage_error.is_some() {
        return error(503, "RCS 儲存異常，暫停派發。");
    }
    let Some(version) = state.maps.active_custom_map().filter(|v| v.id == input.version) else {
        return error(409, "啟用地圖已變更，請重新載入可下單的點位。");
    };
    if !state.auto_dispatch {
        return error(409, "新任務派發已暫停。");
    }
    let is_transport = input.kind.as_deref().is_some_and(|k| k.eq_ignore_ascii_case("TRANSPORT"));
    let Some(to) = resolve_tag(version, &input.to) else {
        return error(400, "目的地必須是啟用版本上的站點代號或 Tag。");
    };
    let has_explicit_from = !input.from.trim().is_empty();
    let from = if has_explicit_from {
        match resolve_tag(version, &input.from) {
            Some(f) => f,
            None => return error(400, "起點必須是啟用版本上的站點代號或 Tag。"),
        }
    } else if is_transport {
        return error(400, "搬運任務必須指定有效的取料站代號或 Tag。");
    } else {
        to
    };
    let from_owned = from.to_owned();
    let to_owned = to.to_owned();
    let req_id_copy = input.request_id.clone();
    let job_id_opt = input
        .job_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 120)
        .map(str::to_owned);
    let actor_opt = security::actor_label(request)
        .or_else(|| {
            if security::is_internal_verified(request) {
                input
                    .created_by
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && s.len() <= 120)
                    .map(str::to_owned)
            } else {
                None
            }
        })
        .or_else(|| Some("本機操作".into()));
    let stamp_job_id = |resp: Response| -> Response {
        if resp.code < 400 {
            let mut s = shared.lock().unwrap();
            if let Some(t) = s.tasks.iter_mut().find(|tk| tk.request_id == req_id_copy) {
                let mut changed = false;
                if let Some(ref jid) = job_id_opt {
                    if t.job_id.is_none() {
                        t.job_id = Some(jid.clone());
                        changed = true;
                    }
                }
                if t.created_by.is_none() {
                    t.created_by = actor_opt.clone();
                    changed = true;
                }
                if changed {
                    save(&mut s);
                }
            }
        }
        resp
    };
    let version_clone = version.clone();
    let forced_below = state.charging.policy.forced_below;
    let explicit_vid = input
        .vehicle_id
        .as_deref()
        .filter(|id| !id.is_empty())
        .map(str::to_owned);
    drop(state);
    let _dispatch_lock = dispatch_guard();
    if uuid::Uuid::parse_str(&req_id_copy).is_err() {
        return error(400, "請提供有效的模擬任務編號（UUID 格式）。");
    }
    let kind_str = if is_transport { "TRANSPORT" } else { "MOVE" };
    if let Err(reason) = validate_map_route_reachable(
        &version_clone,
        kind_str,
        if is_transport { Some(from_owned.as_str()) } else { None },
        &to_owned,
        explicit_vid.as_deref(),
    ) {
        return error(400, &reason);
    }
    let chg_tags = charging_tags_of(&version_clone);
    let vid = if let Some(v) = explicit_vid.clone() {
        v
    } else {
        let goal = if is_transport { from_owned.as_str() } else { to_owned.as_str() };
        match select_best_vehicle(
            &version_clone,
            goal,
            forced_below,
            chg_tags.contains(&to_owned),
            is_transport || input.require_empty,
            is_transport,
            &input.exclude_vehicles,
        ) {
            Ok(chosen) => chosen,
            Err(reason) if reason.contains("目前沒有空閒的模擬車輛") => {
                let prio = if input.priority.as_deref().is_some_and(|p| p.eq_ignore_ascii_case("URGENT")) {
                    "URGENT"
                } else {
                    "NORMAL"
                };
                let kind = if is_transport { "TRANSPORT" } else { "MOVE" };
                return stamp_job_id(queue_unassigned_task(shared, &version_clone, &req_id_copy, kind, &from_owned, &to_owned, prio, "EXT", None));
            }
            Err(reason) => return error(409, &reason),
        }
    };
    if is_transport {
        if let Ok(cur) = vehicle_state_for(&vid) {
            if cur["loaded"] == true {
                return error(409, &format!("{vid} 目前車上已載貨，禁止重複取料（防雙料碰撞）；請先卸料或人工確認空車。"));
            }
        }
    }
    if !chg_tags.contains(&to_owned) {
        if let Ok(cur) = vehicle_state_for(&vid) {
            let bat = cur["battery_percent"].as_f64().unwrap_or(DEFAULT_MAP_BATTERY);
            if bat < forced_below as f64 {
                return error(409, &format!("{vid} 電量低於強制回充門檻（{forced_below}%），請先前往充電站回充。"));
            }
        }
    }
    let (action, req_origin) = if is_transport {
        (
            Action::Transport {
                from: from_owned.clone(),
                to: to_owned.clone(),
            },
            None,
        )
    } else {
        let origin_check = if explicit_vid.is_some() && has_explicit_from {
            Some(from_owned.as_str())
        } else {
            None
        };
        (Action::Move { target: to_owned.clone() }, origin_check)
    };
    if is_transport {
        if let Err((reason, wcs_step)) = check_ecs_ready(&version_clone, &from_owned, &to_owned) {
            let prio = if input.priority.as_deref().is_some_and(|p| p.eq_ignore_ascii_case("URGENT")) {
                "URGENT"
            } else {
                "NORMAL"
            };
            return stamp_job_id(queue_for_ecs_wait(
                shared,
                &version_clone,
                &vid,
                &req_id_copy,
                &from_owned,
                &to_owned,
                prio,
                &reason,
                wcs_step,
                "EXT",
            ));
        }
    }
    let reply = submit(
        &version_clone,
        &vid,
        RequestMove {
            version: version_clone.id,
            revision: version_clone.stations.revision,
            request_id: input.request_id,
            task_id: Some(format!(
                "EXT-{}",
                req_id_copy.get(..8).unwrap_or(&req_id_copy)
            )),
            vehicle_id: Some(vid.clone()),
            priority: input.priority.clone(),
            action,
        },
        req_origin,
        false,
    );
    if reply.code == 409 {
        let kind = if is_transport { "TRANSPORT" } else { "MOVE" };
        let prio = if input.priority.as_deref().is_some_and(|p| p.eq_ignore_ascii_case("URGENT")) {
            "URGENT"
        } else {
            "NORMAL"
        };
        if let Some(yield_resp) = try_auto_yield_and_queue(
            shared,
            &version_clone,
            &vid,
            &req_id_copy,
            kind,
            if is_transport { Some(from_owned.as_str()) } else { None },
            &to_owned,
            "EXT",
        ) {
            if prio == "URGENT" {
                let mut s = shared.lock().unwrap();
                if let Some(t) = s.tasks.iter_mut().find(|tk| tk.request_id == req_id_copy) {
                    t.priority = "URGENT".into();
                    save(&mut s);
                }
            }
            return stamp_job_id(yield_resp);
        }
        if explicit_vid.is_none() {
            let err_body: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
            let err_msg = err_body["error"].as_str().unwrap_or("");
            if err_msg.contains("被其他模擬車占用") || err_msg.contains("正在執行模擬移動") {
                return stamp_job_id(queue_unassigned_task(shared, &version_clone, &req_id_copy, kind, &from_owned, &to_owned, prio, "EXT", Some(err_msg)));
            }
        }
    }
    if reply.code == 200 {
        let mut body: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
        let phase = body["simulation"]["phase"]
            .as_str()
            .unwrap_or("執行中（場域模擬）")
            .to_owned();
        let kind = if is_transport { "TRANSPORT" } else { "MOVE" };
        let chg = charging_tags_of(&version_clone).contains(&to_owned) && !is_transport;
        let mut state = shared.lock().unwrap();
        let tid = record_map_task(&mut state, &vid, &req_id_copy, kind, &from_owned, &to_owned, chg, &phase, "EXT");
        if let Some(t) = state.tasks.iter_mut().find(|tk| tk.id == tid) {
            let mut changed = false;
            if let Some(ref jid) = job_id_opt {
                t.job_id = Some(jid.clone());
                changed = true;
            }
            if t.created_by.is_none() {
                t.created_by = actor_opt.clone();
                changed = true;
            }
            if changed {
                save(&mut state);
            }
        }
        drop(state);
        if is_transport {
            let fc = station_code_of(&version_clone, &from_owned);
            let tc = station_code_of(&version_clone, &to_owned);
            sync_wcs_map_job(&tid, &req_id_copy, &fc, &tc, Some(&vid), "TO_SOURCE", "RUNNING", false, None, &format!("外部介接建立 場域搬運作業，{vid} 前往 {fc} 取料"));
        }
        body["task_id"] = json!(tid);
        return ok(body);
    }
    reply
}

pub(crate) fn fleet(state: &RcsState) -> Option<Vec<Value>> {
    let version = state.maps.active_custom_map()?;
    let configured = configured_vehicles(version);
    let mut vehicles = Vec::with_capacity(configured.len().max(1));
    for (vid, _) in configured {
        let vid = vid.as_str();
        let cfg = crate::fleet_config::find_vehicle(vid);
        let fleet_mode = cfg.as_ref().map(|c| c.mode.as_str()).unwrap_or("SIM");
        let mode_str = if fleet_mode == "REAL" { "REAL_AGV" } else { "MAP_SIMULATION" };
        let cfg_port = cfg.as_ref().map(|c| c.port);
        let cfg_host = cfg.as_ref().map(|c| c.host.clone()).unwrap_or_else(|| "127.0.0.1".into());
        let cfg_color = cfg.as_ref().map(|c| c.color.clone()).unwrap_or_else(|| "#266549".into());
        let observed = state
            .traffic
            .observations
            .iter()
            .find(|car| car["vehicle_id"] == vid);
        let battery = observed.and_then(|car| car["battery"].as_u64()).unwrap_or(85);
        let battery_percent = observed
            .and_then(|car| car["battery_percent"].as_f64())
            .unwrap_or(battery as f64);
        let vehicle = match vehicle_state_for(vid) {
            Ok(value) if synced(&value, version) => {
                let status_str = value["status"].as_str().unwrap_or("READY");
                let moving = status_str == "MOVING";
                let faulted = status_str == "FAULTED";
                let path = value["path"].as_array();
                let from_tag = path.and_then(|p| p.first()).and_then(Value::as_str);
                let to_tag = path.and_then(|p| p.last()).and_then(Value::as_str);
                let is_transport = value["pickup_node"].is_string();
                let loaded = value["loaded"].as_bool().unwrap_or(false);
                let sim_id = value["id"].as_str().unwrap_or("");
                let task_id = state
                    .tasks
                    .iter()
                    .find(|t| t.request_id == sim_id)
                    .map(|t| t.id.clone())
                    .unwrap_or_else(|| sim_id.to_owned());
                let active = if moving {
                    Some(json!({
                        "task_id": task_id,
                        "kind": if is_transport { "TRANSPORT" } else { "MOVE" },
                        "from": value["pickup_node"].as_str().or(from_tag).unwrap_or(""),
                        "to": to_tag.unwrap_or(""),
                    }))
                } else {
                    None
                };
                let phase = value["phase"].as_str().unwrap_or(match status_str {
                    "MOVING" => "行駛中（場域模擬）",
                    "ARRIVED" => "已到站（場域模擬）",
                    "FAULTED" => "異常停機（場域模擬）",
                    _ => "待命中（場域模擬）",
                });
                let dispatch_eligible = !moving && !faulted && state.auto_dispatch;
                let dispatch_reason = if faulted {
                    value["fault_reason"].as_str().or(Some("場域模擬異常，待故障復歸"))
                } else if moving {
                    Some(if is_transport { "正在執行 場域搬運任務" } else { "正在執行 場域模擬移動" })
                } else if !state.auto_dispatch {
                    Some("新任務派發已暫停")
                } else {
                    None
                };
                let progress = value["progress"]
                    .as_f64()
                    .map(|p| (p * 10.0).round() / 10.0)
                    .unwrap_or(0.0);
                let battery_percent = value["battery_percent"]
                    .as_f64()
                    .unwrap_or(battery_percent);
                let battery = value["battery"]
                    .as_u64()
                    .unwrap_or(battery_percent.round() as u64);
                let charging = value["charging"].as_bool().unwrap_or(false);
                json!({
                    "vehicle_id":vid,"online":true,"mode":mode_str,"fleet_mode":fleet_mode,
                    "port":cfg_port,"host":cfg_host,"color":cfg_color,
                    "map_version":version.id,"coordinate_units":"mm",
                    "current_node":value["current_node"],"station":value["current_node"],
                    "x":value["x"],"y":value["y"],"road_edge":value["edge"],
                    "route_path":value["remaining_path"].as_array().map(|_| &value["remaining_path"]).unwrap_or(&value["path"]),
                    "sample_at":value["sample_at"],"status":status_str,
                    "loaded":loaded,"charging":charging,"progress":progress,"phase":phase,"active":active,
                    "battery":battery,"battery_percent":battery_percent,
                    "dispatch_eligible":dispatch_eligible,"dispatch_reason":dispatch_reason,
                    "pending_callbacks":0,"paused":false
                })
            }
            _ => {
                json!({"vehicle_id":vid,"online":false,"mode":mode_str,"fleet_mode":fleet_mode,
                "port":cfg_port,"host":cfg_host,"color":cfg_color,"map_version":version.id,
                "phase":"尚未確認啟用的 場域地圖","dispatch_eligible":false,
                "dispatch_reason":"尚未確認啟用的 場域地圖",
                "error":format!("{vid} 尚未確認啟用的 場域地圖。")})
            }
        };
        vehicles.push(vehicle);
    }
    Some(vehicles)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ebd_shortest_obeys_one_way_edges_and_cost() {
        let graph = Graph {
            nodes: BTreeMap::from([
                ("1".into(), (0.0, 0.0)),
                ("2".into(), (0.0, 800.0)),
                ("3".into(), (500.0, 0.0)),
                ("4".into(), (250.0, 0.0)),
            ]),
            directions: BTreeSet::from([
                ("1".into(), "2".into()),
                ("2".into(), "3".into()),
                ("1".into(), "4".into()),
                ("4".into(), "3".into()),
            ]),
            headings: BTreeMap::new(),
            edge_headings: BTreeMap::new(),
        };
        let path = shortest(&graph, "1", "3").unwrap();
        assert_eq!(
            path.iter()
                .map(|(id, _, _)| id.as_str())
                .collect::<Vec<_>>(),
            ["1", "4", "3"]
        );
        assert!(shortest(&graph, "3", "1").is_none());
    }

    #[test]
    fn agv_arrival_reports_exact_destination_and_time() {
        let command = Command {
            id: "test".into(),
            task_id: None,
            version: 3,
            revision: 19,
            expected: None,
            path: vec![("1".into(), 0.0, 0.0), ("2010".into(), 2400.0, 0.0)],
            reset: false,
            map: None,
            pickup_index: None,
            charging_tags: None,
            cancel: false,
            fault: None,
            speed_multiplier: None,
            set_battery: None,
            carry_loaded: false,
            clear_cargo: false,
        };
        let mut run = Run::new(command, None, DEFAULT_MAP_BATTERY, BTreeSet::new());
        assert_eq!(run.sample()["status"], "MOVING");
        run.started -= Duration::from_secs(5);
        let status = run.sample();
        assert_eq!(status["status"], "ARRIVED");
        assert_eq!(status["current_node"], "2010");
        assert_eq!(status["arrived_at"], run.started_at + 4800);
        assert_eq!(status["x"], 2400.0);
    }

    #[test]
    fn ebd_transport_and_battery_and_progressive_release() {
        let command = Command {
            id: "transport-test".into(),
            task_id: None,
            version: 3,
            revision: 1,
            expected: None,
            path: vec![
                ("1".into(), 0.0, 0.0),
                ("2".into(), 1000.0, 0.0),
                ("23".into(), 2000.0, 0.0),
            ],
            reset: false,
            map: None,
            pickup_index: Some(1),
            charging_tags: Some(BTreeSet::from(["23".into()])),
            cancel: false,
            fault: None,
            speed_multiplier: None,
            set_battery: None,
            carry_loaded: false,
            clear_cargo: false,
        };
        let mut run = Run::new(command, None, 80.0, BTreeSet::from(["23".into()]));
        // Mid-first-leg: not loaded yet, remaining_path has all 3 nodes.
        let s0 = run.sample();
        assert_eq!(s0["loaded"], false);
        assert_eq!(s0["remaining_path"].as_array().unwrap().len(), 3);
        // Past pickup (1000mm / 500mm/s = 2s, check at 2.5s): loaded = true, node "1" released!
        run.started -= Duration::from_millis(2500);
        let s1 = run.sample();
        assert_eq!(s1["loaded"], true);
        assert_eq!(s1["remaining_path"], json!(["2", "23"]));
        assert!(s1["battery_percent"].as_f64().unwrap() < 80.0);
        // After arrival + 4s charging at Tag 23 (total travel = 4s, elapsed = 8s): charging = true, battery increased.
        run.started -= Duration::from_millis(5500);
        let s2 = run.sample();
        assert_eq!(s2["status"], "ARRIVED");
        assert_eq!(s2["loaded"], false);
        assert_eq!(s2["charging"], true);
        assert!(s2["battery_percent"].as_f64().unwrap() > 85.0);
    }

    #[test]
    fn ebd_clearance_envelope_detects_adjacent_station_interference() {
        let graph = Graph {
            nodes: BTreeMap::from([
                ("1".into(), (2460.0, 8160.0)),
                ("13".into(), (23528.0, 13832.0)),
                ("1007".into(), (24630.0, 13832.0)),
                ("1006".into(), (24630.0, 15540.0)),
            ]),
            directions: BTreeSet::new(),
            headings: BTreeMap::new(),
            edge_headings: BTreeMap::new(),
        };
        let r = clearance_radius_mm(&graph);
        assert_eq!(r, MAP_CLEARANCE_MM);
        let mut blocked = BTreeSet::new();
        expand_clearance(&graph, &mut blocked, "13", r);
        assert!(blocked.contains("13"));
        assert!(blocked.contains("1007"));
        assert!(!blocked.contains("1006"));
    }

    #[test]
    fn ebd_cancel_preserves_loaded_cargo_until_cleared() {
        let cmd = Command {
            id: "cancel-loaded".into(),
            task_id: None,
            version: 3,
            revision: 1,
            expected: None,
            path: vec![("11".into(), 0.0, 0.0)],
            reset: false,
            map: None,
            pickup_index: None,
            charging_tags: None,
            cancel: true,
            fault: None,
            speed_multiplier: None,
            set_battery: None,
            carry_loaded: true,
            clear_cargo: false,
        };
        let mut run = Run::new(cmd, None, 80.0, BTreeSet::new());
        let s = run.sample();
        assert_eq!(s["status"], "CANCELED");
        assert_eq!(s["loaded"], true);
        run.initial_loaded = false;
        assert_eq!(run.sample()["loaded"], false);
    }

    #[test]
    fn ebd_speed_change_never_rewinds_distance() {
        let cmd = Command {
            id: "speed-test".into(),
            task_id: None,
            version: 1,
            revision: 1,
            expected: None,
            path: vec![("1".into(), 0.0, 0.0), ("2".into(), 2000.0, 0.0)],
            reset: false,
            map: None,
            pickup_index: None,
            charging_tags: None,
            cancel: false,
            fault: None,
            speed_multiplier: None,
            set_battery: None,
            carry_loaded: false,
            clear_cargo: false,
        };
        let mut run = Run::new(cmd, None, 90.0, BTreeSet::new());
        // 1.5s at 4x (2000 mm/s) -> 3000mm >= 2000mm -> freeze_progress_with_mult(4.0) pins covered_offset_mm = 2000.0
        run.started -= Duration::from_millis(1500);
        run.freeze_progress_with_mult(4.0);
        assert_eq!(run.covered_offset_mm, 2000.0);
        // After lowering speed to 1x, vehicle must stay ARRIVED and never rewind!
        let after = run.sample();
        assert_eq!(after["status"], "ARRIVED");
        assert_eq!(after["x"], 2000.0);
    }

    #[test]
    fn space_time_clear_allows_ring_loop_and_rejects_head_on() {
        // Two cars on opposite sides of a 10m x 6m clockwise ring loop:
        // Car A: (0,0) -> (0,6000) -> (10000,6000) -> (10000,0)
        // Car B: (10000,0) -> (0,0) -> (0,6000) -> (5000,6000)
        let path_a: Vec<Point> = vec![
            ("A0".into(), 0.0, 0.0),
            ("A1".into(), 0.0, 6000.0),
            ("A2".into(), 10000.0, 6000.0),
            ("A3".into(), 10000.0, 0.0),
        ];
        let path_b: Vec<Point> = vec![
            ("B0".into(), 10000.0, 0.0),
            ("B1".into(), 0.0, 0.0),
            ("B2".into(), 0.0, 6000.0),
            ("B3".into(), 5000.0, 6000.0),
        ];
        assert!(paths_space_time_clear(&path_a, &path_b, 1500.0));

        // Head-on collision on the same corridor must be rejected!
        let head_a: Vec<Point> = vec![("H0".into(), 0.0, 0.0), ("H1".into(), 5000.0, 0.0)];
        let head_b: Vec<Point> = vec![("H1".into(), 5000.0, 0.0), ("H0".into(), 0.0, 0.0)];
        assert!(!paths_space_time_clear(&head_a, &head_b, 1500.0));
    }

    #[test]
    fn yield_priority_beats_shorter_idle_distance() {
        // Yield (prio 0, 4000mm) must strictly beat Idle (prio 2, 1000mm) and Standby (prio 1, 2000mm).
        let mut best: Option<(u8, f64, String)> = None;
        for (prio, len, tag) in [(2u8, 1000.0, "IDLE1"), (1u8, 2000.0, "STBY1"), (0u8, 4000.0, "YLD1"), (0u8, 3000.0, "YLD2")] {
            if better_yield_candidate(&best, prio, len) {
                best = Some((prio, len, tag.into()));
            }
        }
        assert_eq!(best.unwrap().2, "YLD2");
    }
}
