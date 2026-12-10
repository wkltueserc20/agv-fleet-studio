use super::*;
use std::time::Instant;

pub(super) const VEHICLE: &str = "CT-SIM-01";
const VEHICLE_PATH: &str = "/api/sim/ebd";
const SPEED_MM_PER_SECOND: f64 = 500.0;
const MAX_PATH: usize = 512;
type Point = (String, f64, f64);

#[derive(Deserialize)]
struct RequestMove {
    version: u64,
    revision: u64,
    request_id: String,
    #[serde(default)]
    vehicle_id: Option<String>,
    #[serde(flatten)]
    action: Action,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum Action {
    Move { target: String },
    Transport { from: String, to: String },
    Reset,
}

#[derive(Serialize, Deserialize, PartialEq)]
struct Command {
    id: String,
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
}

struct Run {
    command: Command,
    started: Instant,
    started_at: u64,
    cumulative: Vec<f64>,
    loaded: Option<Graph>,
    start_battery: f64,
    charging_tags: BTreeSet<String>,
}

static MOTION: OnceLock<Mutex<Option<Run>>> = OnceLock::new();
const BATTERY_DRAIN_PER_MM: f64 = 0.0004;
const BATTERY_CHARGE_PER_SEC: f64 = 2.5;
const DEFAULT_EBD_BATTERY: f64 = 85.0;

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
        Self {
            command,
            started: Instant::now(),
            started_at: now(),
            cumulative,
            loaded,
            start_battery,
            charging_tags,
        }
    }

    fn current_battery(&self) -> (f64, bool) {
        let total = *self.cumulative.last().unwrap();
        let elapsed = self.started.elapsed().as_secs_f64();
        let covered = (elapsed * SPEED_MM_PER_SECOND).min(total);
        let drained = covered * BATTERY_DRAIN_PER_MM;
        let base = (self.start_battery - drained).clamp(0.0, 100.0);
        let complete = covered >= total;
        if complete {
            if let Some(last) = self.command.path.last() {
                if self.charging_tags.contains(&last.0) {
                    let travel_secs = total / SPEED_MM_PER_SECOND;
                    let charge_secs = (elapsed - travel_secs).max(0.0);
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
        let covered = (self.started.elapsed().as_secs_f64() * SPEED_MM_PER_SECOND).min(total);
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
        let status = if self.command.reset {
            "READY"
        } else if complete {
            "ARRIVED"
        } else {
            "MOVING"
        };
        let (battery_percent, charging) = self.current_battery();
        let battery = battery_percent.round() as u64;
        let (loaded, phase) = match self.command.pickup_index {
            Some(pi) if !self.command.reset => {
                if complete {
                    (false, "放料完成（EBD 搬運）")
                } else if current >= pi {
                    (true, "載料送往終點（EBD 搬運）")
                } else {
                    (false, "前往取料站（EBD 搬運）")
                }
            }
            _ => (
                false,
                if charging {
                    "充電中（EBD 模擬）"
                } else {
                    match status {
                        "MOVING" => "行駛中（EBD 模擬）",
                        "ARRIVED" => "已到站（EBD 模擬）",
                        _ => "待命中（EBD 模擬）",
                    }
                },
            ),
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
            "loaded":loaded,"phase":phase,"pickup_node":pickup_node,
            "battery":battery,"battery_percent":(battery_percent * 10.0).round() / 10.0,"charging":charging,
            "distance_mm":total,"progress":if total == 0.0 {100.0} else {100.0 * covered / total},
            "started_at":self.started_at,"sample_at":now(),
            "arrived_at":if status == "ARRIVED" {Some(self.started_at + (total / SPEED_MM_PER_SECOND * 1000.0).ceil() as u64)} else {None}
        })
    }
}

pub(crate) fn vehicle(request: &Request) -> Response {
    if request.source != "rcs" {
        return error(403, "EBD 模擬由 RCS 讀取與派發。");
    }
    let mut motion = MOTION.get_or_init(|| Mutex::new(None)).lock().unwrap();
    if request.method == "GET" {
        return ok(json!({"simulation":motion.as_ref().map(Run::sample)}));
    }
    let command: Command = match parse(request) {
        Ok(value) => value,
        Err(reply) => return reply,
    };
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
        return error(400, "EBD 模擬路徑資料無效。");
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
        return error(409, "AGV01 尚未載入對應的 EBD 地圖。");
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
        return error(409, "派送路徑與 AGV01 已載入的 EBD 地圖不符。");
    }
    let start_battery = if command.reset {
        DEFAULT_EBD_BATTERY
    } else {
        motion
            .as_ref()
            .map(|run| run.current_battery().0)
            .unwrap_or(DEFAULT_EBD_BATTERY)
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

fn relay(port: u16, method: &str, payload: Value) -> Response {
    match http_response(port, method, VEHICLE_PATH, payload) {
        Ok((code, data)) => response(code, data),
        Err(_) => error(502, "無法連線到車端的 EBD 模擬服務。"),
    }
}

pub(super) fn vehicle_state_for(vid: &str) -> Result<Value, String> {
    let port = vehicle_port(vid).ok_or_else(|| format!("找不到指定的模擬車 {vid}。"))?;
    http(port, "GET", VEHICLE_PATH, Value::Null)
        .map(|data| data["simulation"].clone())
        .map_err(|_| format!("無法讀取 {vid} 的 EBD 模擬位置。"))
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

fn configured_vehicles(version: &Version) -> Vec<(&'static str, String)> {
    let spawns = version.effective_spawns();
    VEHICLES
        .iter()
        .filter_map(|(id, _)| spawns.get(*id).map(|tag| (*id, tag.clone())))
        .collect()
}

pub(super) fn any_moving(version: &Version) -> bool {
    configured_vehicles(version).into_iter().any(|(vid, _)| {
        match vehicle_state_for(vid) {
            Ok(sample) => sample["status"] == "MOVING",
            Err(_) => true,
        }
    })
}

fn send_to(vid: &str, command: Command) -> Response {
    let Some(port) = vehicle_port(vid) else {
        return error(400, "找不到指定的模擬車。");
    };
    let payload = json!(command);
    if serde_json::to_vec(&payload).is_ok_and(|bytes| bytes.len() > 1_048_576) {
        return error(409, "EBD 地圖或路徑超過車端模擬的 1 MiB 傳輸容量。");
    }
    relay(port, "POST", payload)
}

pub(crate) fn auto_sync_idle(version: &Version) {
    for (vid, _) in configured_vehicles(version) {
        if let Ok(current) = vehicle_state_for(vid) {
            if current.is_null() {
                let _ = initialize_vehicle(version, vid);
            }
        }
    }
}

fn initialize_vehicle(version: &Version, vid: &str) -> Result<(), String> {
    let current = vehicle_state_for(vid)?;
    if current["status"] == "MOVING" {
        return Err(format!("{vid} 正在 EBD 地圖中移動，請等候到站。"));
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
            .unwrap_or("車端未確認 EBD 地圖與起始點。")
            .into())
    }
}

pub(super) fn initialize(version: &Version) -> Result<(), String> {
    let list = configured_vehicles(version);
    if list.is_empty() {
        return Err("請先設定 AGV 起始 Tag。".into());
    }
    for (vid, _) in list {
        initialize_vehicle(version, vid)?;
    }
    Ok(())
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
            version: version.id,
            revision: version.stations.revision,
            expected: current["id"].as_str().map(str::to_owned),
            path: vec![(spawn.to_owned(), x, y)],
            reset: true,
            map: Some(version.graph.clone()),
            pickup_index: None,
            charging_tags: Some(charging_tags_of(version)),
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
        };
        return if synced(&current, version) && same_action {
            ok(json!({"simulation":current}))
        } else {
            error(409, "請求編號已使用。")
        };
    }
    if current["status"] == "MOVING" {
        return error(409, "該模擬車正在執行模擬移動。");
    }
    if matches!(movement.action, Action::Reset) {
        return reset_vehicle(version, vid, &spawn, &current, movement.request_id);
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
        Action::Reset => unreachable!(),
    };
    let mut blocked = BTreeSet::new();
    for (other_id, _) in configured_vehicles(version) {
        if other_id == vid {
            continue;
        }
        let Ok(other) = vehicle_state_for(other_id) else {
            continue;
        };
        if !synced(&other, version) {
            continue;
        }
        if other["status"] == "MOVING" {
            // Progressive segment release: only block nodes the other AGV has NOT passed yet.
            let active_nodes = other["remaining_path"]
                .as_array()
                .or_else(|| other["path"].as_array());
            if let Some(other_path) = active_nodes {
                for node in other_path.iter().filter_map(Value::as_str) {
                    if node == target || leg_from.as_deref() == Some(node) {
                        return error(
                            409,
                            &format!("任務站點與 {other_id} 尚未通過的路段衝突。"),
                        );
                    }
                    blocked.insert(node.to_owned());
                }
            }
        } else if let Some(occupied) = other["current_node"].as_str() {
            if occupied == target || leg_from.as_deref() == Some(occupied) {
                return error(409, &format!("任務站點 Tag {occupied} 目前已被 {other_id} 占用。"));
            }
            blocked.insert(occupied.to_owned());
        }
    }
    let (path, pickup_index) = if let Some(pickup) = leg_from {
        let leg1 = if start == pickup {
            let (x, y) = version.graph.nodes[start];
            vec![(start.to_owned(), x, y)]
        } else {
            let Some(p1) = shortest_avoiding(&version.graph, start, &pickup, &blocked) else {
                return if shortest_avoiding(&version.graph, start, &pickup, &BTreeSet::new()).is_some() {
                    error(409, "前往取料站的路徑目前被其他模擬車占用，請稍候再派車。")
                } else {
                    error(409, "依此版本的道路方向，無法從目前位置前往取料站。")
                };
            };
            p1
        };
        let Some(leg2) = shortest_avoiding(&version.graph, &pickup, &target, &blocked) else {
            return if shortest_avoiding(&version.graph, &pickup, &target, &BTreeSet::new()).is_some() {
                error(409, "前往放料站的路徑目前被其他模擬車占用，請稍候再派車。")
            } else {
                error(409, "依此版本的道路方向，無法從取料站前往放料站。")
            };
        };
        let pi = leg1.len() - 1;
        let mut combined = leg1;
        combined.extend(leg2.into_iter().skip(1));
        (combined, Some(pi))
    } else {
        let Some(p) = shortest_avoiding(&version.graph, start, &target, &blocked) else {
            return if shortest_avoiding(&version.graph, start, &target, &BTreeSet::new()).is_some() {
                error(409, "可行路徑目前被其他模擬車占用或保留，請稍候再派車。")
            } else {
                error(409, "依此版本的道路方向，無法抵達指定 Tag。")
            };
        };
        (p, None)
    };
    let _ = is_transport;
    send_to(
        vid,
        Command {
            id: movement.request_id,
            version: version.id,
            revision: version.stations.revision,
            expected: current["id"].as_str().map(str::to_owned),
            path,
            reset: false,
            map: None,
            pickup_index,
            charging_tags: Some(charging_tags_of(version)),
        },
    )
}

fn record_ebd_task(
    state: &mut RcsState,
    vid: &str,
    request_id: &str,
    kind: &str,
    from: &str,
    to: &str,
    charge_move: bool,
    phase: &str,
) -> String {
    if let Some(existing) = state.tasks.iter().find(|t| t.request_id == request_id) {
        return existing.id.clone();
    }
    let t = now();
    let short = request_id.get(..8).unwrap_or(request_id);
    let task_id = format!("EBD-{short}");
    state.tasks.push(Task {
        id: task_id.clone(),
        kind: kind.to_owned(),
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
        note: format!("EBD 模擬派車（{vid}）"),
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
    });
    log_event(
        state,
        "TASK",
        &format!(
            "EBD 派發 {}（{}）：{} → {}（{}）",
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

pub(crate) fn tick_ebd(shared: &Shared<RcsState>, version: &Version) {
    auto_sync_idle(version);
    let configured = configured_vehicles(version);
    let mut snapshots: Vec<(String, Value)> = Vec::new();
    for (vid, _) in &configured {
        if let Ok(sample) = vehicle_state_for(vid) {
            if synced(&sample, version) {
                snapshots.push(((*vid).to_owned(), sample));
            }
        }
    }
    let mut auto_charge_plan: Option<(String, String, String, u64)> = None;
    let mut ecs_handshakes: Vec<(String, String, String, String, String)> = Vec::new();
    {
        let mut state = shared.lock().unwrap();
        let mut dirty = false;
        for (vid, sample) in &snapshots {
            let sim_id = sample["id"].as_str().unwrap_or("");
            let status_str = sample["status"].as_str().unwrap_or("");
            let progress = sample["progress"].as_f64().unwrap_or(0.0).round() as u32;
            let phase = sample["phase"].as_str().unwrap_or("執行中（EBD 模擬）");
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
                if is_transport && loaded && task.last_seq < 2 {
                    task.last_seq = 2;
                    let station_code = version
                        .stations
                        .by_tag
                        .get(pickup_node.as_deref().unwrap_or(&from_tag))
                        .map(|s| if s.code.is_empty() { format!("Tag {}", from_tag) } else { s.code.clone() })
                        .unwrap_or_else(|| format!("Tag {}", from_tag));
                    ecs_handshakes.push((format!("{sim_id}-PICK"), tid.clone(), vid.clone(), station_code, "PICK".into()));
                }
                if status_str == "ARRIVED" {
                    let t = now();
                    task.status = "COMPLETED".into();
                    task.progress = 100;
                    task.phase = phase.to_owned();
                    task.updated_at = t;
                    task.timing.completed_at = Some(t);
                    if is_transport {
                        let station_code = version
                            .stations
                            .by_tag
                            .get(&to_tag)
                            .map(|s| if s.code.is_empty() { format!("Tag {}", to_tag) } else { s.code.clone() })
                            .unwrap_or_else(|| format!("Tag {}", to_tag));
                        ecs_handshakes.push((format!("{sim_id}-DROP"), tid.clone(), vid.clone(), station_code, "DROP".into()));
                    }
                    log_event(
                        &mut state,
                        "TASK",
                        &format!("EBD 任務完成：{vid} 已抵達 Tag {to_tag}（{tid}）"),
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
        // Check automatic low-battery recharge to a free charging Tag (e.g. Tag 23).
        if state.auto_dispatch && state.storage_error.is_none() {
            let policy = state.charging.policy;
            let chg_tags = charging_tags_of(version);
            if !chg_tags.is_empty() {
                let mut occupied_or_targeted = BTreeSet::new();
                for (_, sample) in &snapshots {
                    if let Some(n) = sample["current_node"].as_str() {
                        occupied_or_targeted.insert(n.to_owned());
                    }
                    if sample["status"] == "MOVING" {
                        if let Some(last) = sample["path"].as_array().and_then(|p| p.last()).and_then(Value::as_str) {
                            occupied_or_targeted.insert(last.to_owned());
                        }
                    }
                }
                for (vid, sample) in &snapshots {
                    if sample["status"] == "MOVING" {
                        continue;
                    }
                    let Some(cur) = sample["current_node"].as_str() else { continue };
                    if chg_tags.contains(cur) {
                        continue;
                    }
                    let bat = sample["battery_percent"].as_f64().unwrap_or(DEFAULT_EBD_BATTERY);
                    if bat < policy.general_below as f64 {
                        if let Some(free_chg) = chg_tags.iter().find(|tag| !occupied_or_targeted.contains(*tag)) {
                            auto_charge_plan = Some((vid.clone(), cur.to_owned(), free_chg.clone(), bat.round() as u64));
                            break;
                        }
                    }
                }
            }
        }
    }
    for (command_id, job_id, vehicle_id, station, action) in ecs_handshakes {
        let _ = http(
            workflow::ECS,
            "POST",
            "/api/ebd-handshake",
            json!({"command_id": command_id, "job_id": job_id, "vehicle_id": vehicle_id, "station": station, "action": action}),
        );
    }
    if let Some((vid, from, chg_tag, bat)) = auto_charge_plan {
        let req_id = uuid::Uuid::new_v4().to_string();
        let reply = submit(
            version,
            &vid,
            RequestMove {
                version: version.id,
                revision: version.stations.revision,
                request_id: req_id.clone(),
                vehicle_id: Some(vid.clone()),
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
            record_ebd_task(&mut state, &vid, &req_id, "MOVE", &from, &chg_tag, true, "自動前往充電站");
        }
    }
}

pub(crate) fn reservations(state: &RcsState) -> Vec<Value> {
    let Some(version) = state.maps.active_ebd() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (vid, _) in configured_vehicles(version) {
        if let Ok(sample) = vehicle_state_for(vid) {
            if synced(&sample, version) && sample["status"] == "MOVING" {
                let path = sample["remaining_path"]
                    .as_array()
                    .or_else(|| sample["path"].as_array())
                    .cloned()
                    .unwrap_or_default();
                if path.len() >= 2 {
                    out.push(json!({"vehicle_id": vid, "path": path}));
                }
            }
        }
    }
    out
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
        return error(404, "找不到指定的 EBD 地圖版本。");
    };
    let active = state.maps.active == version.id;
    let bench = state.maps.active_ebd().is_none()
        && std::env::var("RCS_EBD_FACTORY_VERSION")
            .ok()
            .and_then(|v| v.parse().ok())
            == Some(version.id);
    if !active && !bench {
        return error(409, "請先在 RCS 啟用這個 EBD 地圖版本。");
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
    let vid = movement
        .vehicle_id
        .as_deref()
        .filter(|id| !id.is_empty())
        .unwrap_or(VEHICLE)
        .to_owned();
    let req_id_copy = movement.request_id.clone();
    let task_meta = match &movement.action {
        Action::Move { target } => Some(("MOVE", None, target.clone())),
        Action::Transport { from, to } => Some(("TRANSPORT", Some(from.clone()), to.clone())),
        Action::Reset => None,
    };
    let version_clone = version.clone();
    let forced_below = state.charging.policy.forced_below;
    drop(state);
    if let Some((_, _, ref tgt)) = task_meta {
        let chg_tags = charging_tags_of(&version_clone);
        if !chg_tags.contains(tgt) {
            if let Ok(cur) = vehicle_state_for(&vid) {
                let bat = cur["battery_percent"].as_f64().unwrap_or(DEFAULT_EBD_BATTERY);
                if bat < forced_below as f64 {
                    return error(409, &format!("{vid} 電量低於強制回充門檻（{forced_below}%），請先前往充電站回充。"));
                }
            }
        }
    }
    let reply = submit(&version_clone, &vid, movement, None, bench);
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
                .unwrap_or("執行中（EBD 模擬）")
                .to_owned();
            let chg = charging_tags_of(&version_clone).contains(&to_tag) && kind == "MOVE";
            let mut state = shared.lock().unwrap();
            let tid = record_ebd_task(&mut state, &vid, &req_id_copy, kind, &from_tag, &to_tag, chg, &phase);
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
    from: String,
    to: String,
    #[serde(default)]
    vehicle_id: Option<String>,
    #[serde(default)]
    kind: Option<String>,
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
    let Some(version) = state.maps.active_ebd().filter(|v| v.id == input.version) else {
        return error(409, "啟用地圖已變更，請重新載入可下單的點位。");
    };
    if !state.auto_dispatch {
        return error(409, "新任務派發已暫停。");
    }
    let (Some(from), Some(to)) = (
        resolve_tag(version, &input.from),
        resolve_tag(version, &input.to),
    ) else {
        return error(400, "起訖點必須是啟用版本上的站點代號或 Tag。");
    };
    let vid = if let Some(requested) = input.vehicle_id.as_deref().filter(|id| !id.is_empty()) {
        requested.to_owned()
    } else {
        configured_vehicles(version)
            .into_iter()
            .find(|(id, _)| {
                vehicle_state_for(id)
                    .ok()
                    .is_some_and(|cur| synced(&cur, version) && cur["current_node"] == from)
            })
            .map(|(id, _)| id.to_owned())
            .unwrap_or_else(|| VEHICLE.to_owned())
    };
    let is_transport = input.kind.as_deref().is_some_and(|k| k.eq_ignore_ascii_case("TRANSPORT"));
    let from_owned = from.to_owned();
    let to_owned = to.to_owned();
    let req_id_copy = input.request_id.clone();
    let version_clone = version.clone();
    let forced_below = state.charging.policy.forced_below;
    drop(state);
    if !charging_tags_of(&version_clone).contains(&to_owned) {
        if let Ok(cur) = vehicle_state_for(&vid) {
            let bat = cur["battery_percent"].as_f64().unwrap_or(DEFAULT_EBD_BATTERY);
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
        (Action::Move { target: to_owned.clone() }, Some(from_owned.as_str()))
    };
    let reply = submit(
        &version_clone,
        &vid,
        RequestMove {
            version: version_clone.id,
            revision: version_clone.stations.revision,
            request_id: input.request_id,
            vehicle_id: Some(vid.clone()),
            action,
        },
        req_origin,
        false,
    );
    if reply.code == 200 {
        let mut body: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
        let phase = body["simulation"]["phase"]
            .as_str()
            .unwrap_or("執行中（EBD 模擬）")
            .to_owned();
        let kind = if is_transport { "TRANSPORT" } else { "MOVE" };
        let chg = charging_tags_of(&version_clone).contains(&to_owned) && !is_transport;
        let mut state = shared.lock().unwrap();
        let tid = record_ebd_task(&mut state, &vid, &req_id_copy, kind, &from_owned, &to_owned, chg, &phase);
        body["task_id"] = json!(tid);
        return ok(body);
    }
    reply
}

pub(crate) fn fleet(state: &RcsState) -> Option<Vec<Value>> {
    let version = state.maps.active_ebd()?;
    let configured = configured_vehicles(version);
    let mut vehicles = Vec::with_capacity(configured.len().max(1));
    for (vid, _) in configured {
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
                let path = value["path"].as_array();
                let from_tag = path.and_then(|p| p.first()).and_then(Value::as_str);
                let to_tag = path.and_then(|p| p.last()).and_then(Value::as_str);
                let is_transport = value["pickup_node"].is_string();
                let loaded = value["loaded"].as_bool().unwrap_or(false);
                let active = if moving {
                    Some(json!({
                        "task_id": value["id"],
                        "kind": if is_transport { "TRANSPORT" } else { "MOVE" },
                        "from": value["pickup_node"].as_str().or(from_tag).unwrap_or(""),
                        "to": to_tag.unwrap_or(""),
                    }))
                } else {
                    None
                };
                let phase = value["phase"].as_str().unwrap_or(match status_str {
                    "MOVING" => "行駛中（EBD 模擬）",
                    "ARRIVED" => "已到站（EBD 模擬）",
                    _ => "待命中（EBD 模擬）",
                });
                let dispatch_eligible = !moving && state.auto_dispatch;
                let dispatch_reason = if moving {
                    Some(if is_transport { "正在執行 EBD 搬運任務" } else { "正在執行 EBD 模擬移動" })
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
                    "vehicle_id":vid,"online":true,"mode":"EBD_SIMULATION","map_version":version.id,"coordinate_units":"mm",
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
                json!({"vehicle_id":vid,"online":false,"mode":"EBD_SIMULATION","map_version":version.id,
                "phase":"尚未確認啟用的 EBD 地圖","dispatch_eligible":false,
                "dispatch_reason":"尚未確認啟用的 EBD 地圖",
                "error":format!("{vid} 尚未確認啟用的 EBD 地圖。")})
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
            version: 3,
            revision: 19,
            expected: None,
            path: vec![("1".into(), 0.0, 0.0), ("2010".into(), 2400.0, 0.0)],
            reset: false,
            map: None,
            pickup_index: None,
            charging_tags: None,
        };
        let mut run = Run::new(command, None, DEFAULT_EBD_BATTERY, BTreeSet::new());
        assert_eq!(run.sample()["status"], "MOVING");
        run.started -= Duration::from_secs(5);
        let status = run.sample();
        assert_eq!(status["status"], "ARRIVED");
        assert_eq!(status["current_node"], "2010");
        assert_eq!(status["arrived_at"], run.started_at + 4800);
        assert_eq!(status["x"], 2400.0);
    }
}
