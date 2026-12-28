pub(crate) mod map_sim;

use super::*;
use std::collections::{BTreeMap, BTreeSet};

const MAX_VERSIONS: usize = 50;
type Direction = (String, String);
pub type Directions = BTreeSet<Direction>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Graph {
    nodes: BTreeMap<String, (f64, f64)>,
    directions: Directions,
    #[serde(default)]
    headings: BTreeMap<String, f64>,
    #[serde(default)]
    edge_headings: BTreeMap<String, f64>,
}

impl Graph {
    fn baseline() -> Self {
        let nodes = NODES
            .iter()
            .chain(navigation::JUNCTIONS.iter())
            .map(|&(id, x, y)| (id.into(), (x, y)))
            .collect();
        let directions = navigation::EDGES
            .iter()
            .flat_map(|&(a, b, both)| {
                [(a.into(), b.into()), (b.into(), a.into())]
                    .into_iter()
                    .take(if both { 2 } else { 1 })
            })
            .collect();
        Self {
            nodes,
            directions,
            headings: BTreeMap::new(),
            edge_headings: BTreeMap::new(),
        }
    }

    fn validate(&self) -> Result<(), &'static str> {
        if self.nodes.is_empty() || self.nodes.len() > 2000 || self.directions.len() > 12000 {
            return Err("點位或通行方向數量超出支援範圍。");
        }
        if self.nodes.iter().any(|(id, (x, y))| {
            id.is_empty()
                || id.len() > 32
                || !id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
                || !x.is_finite()
                || !y.is_finite()
        }) {
            return Err("點位編號或座標格式無效。");
        }
        if self
            .directions
            .iter()
            .any(|(a, b)| a == b || !self.nodes.contains_key(a) || !self.nodes.contains_key(b))
        {
            return Err("道路指向自身或不存在的點位。");
        }
        if self.headings.values().any(|deg| !deg.is_finite())
            || self.edge_headings.values().any(|deg| !deg.is_finite())
        {
            return Err("車頭角度資料無效。");
        }
        Ok(())
    }

    fn eligibility(&self, baseline: &Self) -> Result<(), &'static str> {
        if !self.nodes.keys().eq(baseline.nodes.keys()) {
            return Err(
                "點位編號和現有模擬車地圖不同。需先完成站點與 Tag 對照，以及車端地圖同步。",
            );
        }
        if self.nodes != baseline.nodes {
            return Err("點位座標和現有模擬車不同。需先完成車端地圖同步。");
        }
        if !self.directions.is_subset(&baseline.directions) {
            return Err("包含現有模擬車尚未支援的通行方向。");
        }
        let first = self.nodes.keys().next().expect("baseline includes nodes");
        for reverse in [false, true] {
            let mut seen = BTreeSet::from([first]);
            let mut pending = vec![first];
            while let Some(node) = pending.pop() {
                for (a, b) in &self.directions {
                    let (from, to) = if reverse { (b, a) } else { (a, b) };
                    if node == from && seen.insert(to) {
                        pending.push(to);
                    }
                }
            }
            if seen.len() != self.nodes.len() {
                return Err("關閉道路後，有點位無法往返。請保留各點位的可達路徑。");
            }
        }
        Ok(())
    }

    fn diff(&self, old: &Self) -> Value {
        let added = self
            .nodes
            .keys()
            .filter(|id| !old.nodes.contains_key(*id))
            .collect::<Vec<_>>();
        let removed = old
            .nodes
            .keys()
            .filter(|id| !self.nodes.contains_key(*id))
            .collect::<Vec<_>>();
        let moved = self
            .nodes
            .iter()
            .filter_map(|(id, new)| {
                old.nodes
                    .get(id)
                    .filter(|point| *point != new)
                    .map(|old| json!({"id":id,"before":old,"after":new}))
            })
            .collect::<Vec<_>>();
        json!({
            "added_nodes": added, "removed_nodes": removed, "moved_nodes": moved,
            "added_directions": self.directions.difference(&old.directions).collect::<Vec<_>>(),
            "removed_directions": old.directions.difference(&self.directions).collect::<Vec<_>>()
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct EquipmentBox {
    #[serde(default)]
    code: String,
    #[serde(default)]
    name: String,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl EquipmentBox {
    fn valid(&self) -> bool {
        self.code.chars().count() <= 60
            && self.name.chars().count() <= 60
            && !self.code.chars().any(char::is_control)
            && !self.name.chars().any(char::is_control)
            && self.x.is_finite()
            && self.y.is_finite()
            && self.w.is_finite()
            && self.h.is_finite()
            && self.w > 0.0
            && self.h > 0.0
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Version {
    id: u64,
    name: String,
    created_at: u64,
    graph: Graph,
    ebd: bool,
    #[serde(default)]
    stations: StationMappings,
    #[serde(default)]
    equipment: Vec<EquipmentBox>,
    #[serde(default)]
    sim_spawns: BTreeMap<String, String>,
    #[serde(default)]
    sim_models: BTreeMap<String, String>,
}

impl Version {
    pub(crate) fn effective_spawns(&self) -> BTreeMap<String, String> {
        let mut spawns = BTreeMap::new();
        for (tag, station) in &self.stations.by_tag {
            if let Some(vid) = &station.initial_vehicle {
                spawns.insert(vid.clone(), tag.clone());
            }
        }
        for (vid, tag) in &self.sim_spawns {
            spawns.insert(vid.clone(), tag.clone());
        }
        spawns
    }

    fn eligibility(&self, baseline: &Graph) -> Result<(), &'static str> {
        if self.ebd {
            let spawns = self.effective_spawns();
            return if spawns.contains_key(map_sim::VEHICLE)
                && self
                    .stations
                    .by_tag
                    .values()
                    .any(|station| station.purpose == StationPurpose::Transfer)
            {
                Ok(())
            } else {
                Err("匯入地圖需在「模擬設定」指定 CT-SIM-01 起始 Tag，並設定至少一個取放料站。")
            };
        }
        self.graph.eligibility(baseline)
    }
}

#[derive(Default, Serialize, Deserialize)]
pub struct Maps {
    active: u64,
    versions: Vec<Version>,
}

impl Maps {
    fn find(&self, id: u64) -> Option<&Version> {
        self.versions.iter().find(|version| version.id == id)
    }

    pub fn has_custom_map_vehicle(&self, id: u64) -> bool {
        self.find(id)
            .is_some_and(|version| version.ebd && version.effective_spawns().contains_key(map_sim::VEHICLE))
    }

    fn active_custom_map(&self) -> Option<&Version> {
        self.find(self.active).filter(|version| version.ebd)
    }

    pub(crate) fn active_custom_map_clone(&self) -> Option<Version> {
        self.active_custom_map().cloned()
    }

    pub(crate) fn custom_map_id(&self) -> Option<u64> {
        self.active_custom_map().map(|version| version.id)
    }

    pub(crate) fn operating(&self, auto_dispatch: bool) -> Value {
        json!({"active":self.active,"custom_map":self.custom_map_id().is_some(),"ebd":self.custom_map_id().is_some(),"auto_dispatch":auto_dispatch})
    }

    pub fn directions(&self) -> Option<&Directions> {
        self.find(self.active)
            .filter(|v| !v.ebd)
            .map(|version| &version.graph.directions)
    }

    pub fn validate_active(&self) -> Result<(), String> {
        if self.active == 0 {
            return Ok(());
        }
        let version = self.find(self.active).ok_or("啟用的地圖版本不存在")?;
        version
            .eligibility(&Graph::baseline())
            .map_err(str::to_owned)
    }

    pub fn graph(&self) -> Value {
        if let Some(version) = self.active_custom_map() {
            let graph = &version.graph;
            let nodes = graph.nodes.iter().map(|(id,(x,y))| {
                let mapping = version.stations.by_tag.get(id);
                let is_station = mapping.is_some_and(|s| s.purpose != StationPurpose::Waypoint);
                json!({"id":id,"x":x,"y":y,"kind":if is_station {"station"} else {"junction"},
                    "code":mapping.map(|station| &station.code),"label":mapping.map(|station| &station.label),
                    "category":mapping.map(|station| station.purpose),
                    "model_id":mapping.and_then(|station| station.model_id.as_deref()),
                    "equipment_side":mapping.and_then(|station| station.equipment_side.as_deref()),
                    "heading_deg":graph.headings.get(id)})
            }).collect::<Vec<_>>();
            let edges = graph
                .directions
                .iter()
                .filter_map(|(from, to)| {
                    let reverse = graph.directions.contains(&(to.clone(), from.clone()));
                    if reverse && from > to {
                        return None;
                    }
                    let (x, y) = graph.nodes[from];
                    let (u, v) = graph.nodes[to];
                    Some(
                        json!({"id":navigation::edge_id(from,to),"from":from,"to":to,
                    "bidirectional":reverse,"length":(x-u).hypot(y-v)}),
                    )
                })
                .collect::<Vec<_>>();
            return json!({"version_id":version.id,"version_name":version.name,"revision":version.stations.revision,
                "nodes":nodes,"edges":edges,"edge_headings":graph.edge_headings,"equipment":version.equipment,"sim_models":version.sim_models,"units":"mm","policy":"single AGV simulation"});
        }
        let mut graph = navigation::graph();
        graph["version_id"] = json!(self.active);
        graph["version_name"] = json!(self
            .find(self.active)
            .map_or("預設模擬地圖", |version| version.name.as_str()));
        if let Some(dirs) = self.directions() {
            let edges = graph["edges"]
                .as_array_mut()
                .expect("navigation graph edges");
            edges.retain_mut(|edge| {
                let a = edge["from"].as_str().expect("from node").to_owned();
                let b = edge["to"].as_str().expect("to node").to_owned();
                match (
                    dirs.contains(&(a.clone(), b.clone())),
                    dirs.contains(&(b.clone(), a.clone())),
                ) {
                    (false, false) => false,
                    (true, true) => true,
                    (true, false) => {
                        edge["bidirectional"] = json!(false);
                        true
                    }
                    (false, true) => {
                        edge["from"] = json!(b);
                        edge["to"] = json!(a);
                        edge["bidirectional"] = json!(false);
                        true
                    }
                }
            });
        }
        graph
    }

    fn active_graph<'a>(&'a self, baseline: &'a Graph) -> &'a Graph {
        self.find(self.active)
            .map_or(baseline, |version| &version.graph)
    }

    fn status(&self, id: u64, state: &RcsState) -> Option<Value> {
        let base = Graph::baseline();
        let (graph, name, ebd, ineligible) = if id == 0 {
            (&base, "預設模擬地圖", false, None)
        } else {
            let version = self.find(id)?;
            (
                &version.graph,
                version.name.as_str(),
                version.ebd,
                version.eligibility(&base).err(),
            )
        };
        let active = self.active_graph(&base);
        Some(json!({
            "id": id, "name": name, "active": self.active, "graph":graph,
            "units": if ebd { "mm" } else { "schematic" }, "ebd":ebd,
            "diff":graph.diff(active), "eligibility":ineligible,
            "operation_blocker": switch_blocker(state),
        }))
    }
}

fn switch_blocker(state: &RcsState) -> Option<String> {
    if state.storage_error.is_some() {
        return Some("RCS 儲存異常，請先排除。".into());
    }
    if state.auto_dispatch {
        return Some("請先在 RCS 暫停新任務派發。".into());
    }
    if state.tasks.iter().any(|task| !terminal(&task.status))
        || !state.job_locks.is_empty()
        || !state.roads.leases.is_empty()
        || !state.traffic.leases.is_empty()
        || crate::fleet_config::active_vehicles().iter().any(|v| state.charging.reserved(&v.vehicle_id))
    {
        return Some("仍有任務、作業鎖定、路權或充電保留，請先完成或處理。".into());
    }
    if let Some(active_map) = state.maps.active_custom_map() {
        return map_sim::switch_blocker(active_map);
    }
    if crate::fleet_config::active_vehicles().iter().any(|v| {
        let id = v.vehicle_id.as_str();
        !state.traffic.observations.iter().any(|car| {
            car["vehicle_id"] == id
                && fleet_health::fresh(car)
                && fleet_health::session_matches(state, car)
                && heartbeat::ready(state, car)
                && car["mode"] == "SIMULATION"
                && car["active"].is_null()
                && car["road_edge"].is_null()
                && car["charging"].is_null()
                && car["execution_fault"].is_null()
                && car["pending_callbacks"] == 0
                && car["current_node"]
                    .as_str()
                    .is_some_and(|id| navigation::xy(id).is_some())
        })
    }) {
        return Some("請確認每台模擬車皆已連線、停在點位，而且沒有任務、故障或待送回報。".into());
    }
    None
}

fn wcs_idle() -> Result<(), &'static str> {
    for (path, key) in [("/api/jobs", "jobs"), ("/api/v1-dashboard", "missions")] {
        let data = http(workflow::WCS, "GET", path, Value::Null)
            .map_err(|_| "無法確認 WCS 是否有未結作業。")?;
        let entries = data[key].as_array().ok_or("無法確認 WCS 作業狀態。")?;
        if entries.iter().any(|row| {
            !matches!(
                row["status"].as_str(),
                Some(
                    "COMPLETED"
                        | "CANCELED"
                        | "CANCELLED"
                        | "FAILED"
                        | "INTERRUPTED"
                        | "ATTENTION_REQUIRED"
                )
            )
        }) {
            return Err("WCS 仍有等待或執行中的作業，請先處理。");
        }
    }
    Ok(())
}

#[derive(Deserialize)]
struct Draft {
    name: String,
    #[serde(flatten)]
    source: DraftSource,
}

#[derive(Deserialize)]
#[serde(tag = "source", rename_all = "snake_case")]
enum DraftSource {
    Ebd {
        graph: Graph,
        #[serde(default)]
        equipment: Vec<EquipmentBox>,
    },
    Dispatch { base: u64, close: Option<Direction> },
}

#[derive(Deserialize)]
struct Switch {
    version: u64,
    expected_active: u64,
}

fn request_targets_custom_map(shared: &Shared<RcsState>, r: &Request) -> bool {
    if r.method != "POST" || r.path != "/api/maps/activate" {
        return false;
    }
    let Ok(change) = serde_json::from_slice::<Switch>(&r.body) else {
        return false;
    };
    let state = shared.lock().unwrap();
    state.maps.active == change.expected_active
        && state.maps.active != change.version
        && state.maps.has_custom_map_vehicle(change.version)
}

pub(super) fn handle(shared: &Shared<RcsState>, r: &Request) -> Response {
    if request_targets_custom_map(shared, r) {
        if let Err(reason) = wcs_idle() {
            return error(409, reason);
        }
    }
    let mut s = shared.lock().unwrap();
    match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/api/maps/operating") => ok(s.maps.operating(s.auto_dispatch)),
        ("GET", "/api/maps/active-stations") => s.maps.active_custom_map().map_or_else(
            || error(404, "目前沒有啟用的場域地圖。"),
            |version| ok(json!({"id":version.id,"name":version.name,"graph":version.graph,"stations":version.stations})),
        ),
        ("GET", "/api/maps/versions") => ok(json!({
            "active": s.maps.active, "operation_blocker": switch_blocker(&s), "auto_dispatch": s.auto_dispatch,
            "versions": std::iter::once(json!({"id":0,"name":"預設模擬地圖"}))
                .chain(s.maps.versions.iter().rev().map(|v| json!({"id":v.id,"name":v.name,"created_at":v.created_at,"ebd":v.ebd})))
                .collect::<Vec<_>>()
        })),
        ("GET", "/api/maps/version") => {
            let Some(id) = r.query.strip_prefix("id=").and_then(|id| id.parse().ok()) else {
                return error(400, "請指定地圖版本。");
            };
            s.maps
                .status(id, &s)
                .map_or_else(|| error(404, "找不到地圖版本。"), ok)
        }
        ("POST", "/api/maps/versions") => {
            let draft: Draft = match parse(r) {
                Ok(draft) => draft,
                Err(e) => return e,
            };
            let name = draft.name.trim();
            if name.is_empty() || name.chars().count() > 60 || name.chars().any(char::is_control) {
                return error(400, "請輸入 1 至 60 個字元的名稱。");
            }
            let (graph, ebd, equipment) = match draft.source {
                DraftSource::Ebd { graph, equipment } => {
                    if equipment.len() > 200 || equipment.iter().any(|item| !item.valid()) {
                        return error(400, "設備圖層格式無效或超過 200 筆上限。");
                    }
                    (graph, true, equipment)
                }
                DraftSource::Dispatch { base, close } => {
                    if base != s.maps.active {
                        return error(409, "派車版本已變更，請重新載入版本清單。");
                    }
                    let mut graph = s.maps.active_graph(&Graph::baseline()).clone();
                    if let Some(direction) = close {
                        if !graph.directions.remove(&direction) {
                            return error(400, "所選通行方向不存在於目前啟用的地圖。");
                        }
                    }
                    (graph, false, Vec::new())
                }
            };
            if ebd
                && graph.nodes.keys().any(|id| {
                    id.parse::<u64>()
                        .ok()
                        .filter(|n| *n > 0 && *n <= 9_007_199_254_740_991)
                        .is_none_or(|n| n.to_string() != *id)
                })
            {
                return error(400, "地圖 Tag 必須是有效的正整數。");
            }
            if let Err(reason) = graph.validate() {
                return error(400, reason);
            }
            if let Some(version) = s
                .maps
                .versions
                .iter()
                .find(|v| v.name == name && v.graph == graph && v.ebd == ebd && v.equipment == equipment)
            {
                return ok(json!({"id":version.id,"duplicate":true}));
            }
            if s.storage_error.is_some() {
                return error(503, "RCS 儲存異常。");
            }
            if s.maps.versions.len() >= MAX_VERSIONS {
                return error(409, "已達 50 個自訂版本。");
            }
            let id = s.maps.versions.last().map_or(1, |version| version.id + 1);
            s.maps.versions.push(Version {
                id,
                name: name.into(),
                created_at: now(),
                graph,
                ebd,
                stations: StationMappings::default(),
                equipment,
                sim_spawns: BTreeMap::new(),
                sim_models: BTreeMap::new(),
            });
            save(&mut s);
            if s.storage_error.is_some() {
                s.maps.versions.pop();
                return error(503, "儲存版本失敗，請檢查 RCS 儲存狀態。");
            }
            response(201, json!({"id":id}))
        }
        ("GET", "/api/maps/stations") => {
            let Some(id) = r.query.strip_prefix("id=").and_then(|id| id.parse().ok()) else {
                return error(400, "請指定場域地圖版本。");
            };
            let Some(version) = s.maps.find(id).filter(|v| v.ebd) else {
                return error(404, "找不到指定的場域地圖版本。");
            };
            ok(
                json!({"id": id, "name": version.name, "graph": version.graph, "stations": version.stations, "equipment": version.equipment, "sim_spawns": version.effective_spawns(), "sim_models": version.sim_models}),
            )
        }
        ("POST", "/api/maps/versions/rename") => rename_version(&mut s, r),
        ("POST", "/api/maps/versions/delete") => delete_version(&mut s, r),
        ("POST", "/api/maps/stations") => update_station(&mut s, r),
        ("POST", "/api/maps/sim-spawns") => update_sim_spawns(&mut s, r),
        ("POST", "/api/maps/activate") => {
            let change: Switch = match parse(r) {
                Ok(change) => change,
                Err(e) => return e,
            };
            let old = s.maps.active;
            if old == change.version {
                return ok(json!({"active":old}));
            }
            if old != change.expected_active {
                return error(409, "派車版本已變更，請重新載入版本清單。");
            }
            let baseline = Graph::baseline();
            if change.version != 0 {
                let Some(version) = s.maps.find(change.version) else {
                    return error(404, "找不到地圖版本。");
                };
                if let Err(reason) = version.eligibility(&baseline) {
                    return error(409, reason);
                }
            }
            if let Some(reason) = switch_blocker(&s) {
                return error(409, &reason);
            }
            if let Some(active_map) = s.maps.active_custom_map() {
                if let Some(reason) = map_sim::switch_blocker(active_map) {
                    return error(409, &reason);
                }
            }
            if let Some(version) = s.maps.find(change.version).filter(|version| version.ebd) {
                if let Err(reason) = map_sim::initialize(version) { return error(409, &reason); }
            }
            let events = s.events.clone();
            s.maps.active = change.version;
            let switch_ts = now();
            for task in s.tasks.iter_mut() {
                if is_map_task_id(&task.id) && task.status == "QUEUED" {
                    task.status = "CANCELED".into();
                    task.phase = "派車地圖已切換，自動取消舊地圖排隊任務".into();
                    task.wait_reason = None;
                    task.updated_at = switch_ts;
                    task.timing.canceled_at = Some(switch_ts);
                }
            }
            log_event(
                &mut s,
                "SYSTEM",
                &format!("派車地圖由版本 {} 切換至版本 {}", old, change.version),
            );
            save(&mut s);
            if s.storage_error.is_some() {
                s.maps.active = old;
                s.events = events;
                return error(503, "無法保存地圖切換，已保留原派車版本。");
            }
            let active_id = s.maps.active;
            drop(s);
            thread::spawn(|| {
                let _ = http(workflow::WCS, "POST", "/api/map-switched", json!({}));
                let _ = http(workflow::ECS, "GET", "/api/equipment", Value::Null);
            });
            ok(json!({"active":active_id}))
        }
        _ => error(404, "找不到地圖版本 API。"),
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct StationMappings {
    revision: u64,
    by_tag: BTreeMap<String, StationMapping>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct StationMapping {
    purpose: StationPurpose,
    code: String,
    label: String,
    initial_vehicle: Option<String>,
    #[serde(default)]
    model_id: Option<String>,
    #[serde(default)]
    equipment_side: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum StationPurpose {
    Transfer,
    Charging,
    Standby,
    Yield,
    Idle,
    Waypoint,
}

impl StationMappings {
    fn validate(&self, tag: &str, mapping: &StationMapping) -> Result<(), &'static str> {
        if mapping.code.len() > 32
            || !mapping
                .code
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
            || (mapping.purpose != StationPurpose::Waypoint && mapping.code.is_empty())
        {
            return Err("站點代號須為 1 至 32 個英文字母、數字、連字號或底線。");
        }
        if mapping.label.chars().count() > 60 || mapping.label.chars().any(char::is_control) {
            return Err("站點名稱最多 60 個字元。");
        }
        if mapping
            .initial_vehicle
            .as_deref()
            .is_some_and(|id| vehicle_port(id).is_none())
        {
            return Err("找不到指定的模擬車。");
        }
        if mapping.model_id.as_deref().is_some_and(|id| {
            !id.starts_with("EQP-")
                || id.len() <= 4
                || id.len() > 32
                || !id
                    .bytes()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'-')
        }) {
            return Err("不支援的設備 3D 模型編號（須以 EQP- 開頭）。");
        }
        if mapping
            .equipment_side
            .as_deref()
            .is_some_and(|side| !matches!(side, "front" | "rear" | "left" | "right" | "center"))
        {
            return Err("設備相對方位須為 front、rear、left、right 或 center。");
        }
        for (other_tag, existing) in &self.by_tag {
            if other_tag == tag {
                continue;
            }
            if !mapping.code.is_empty() && existing.code.eq_ignore_ascii_case(&mapping.code) {
                return Err("同一版本內，這個站點代號已綁定其他 Tag。");
            }
            if mapping.initial_vehicle.is_some()
                && existing.initial_vehicle == mapping.initial_vehicle
            {
                return Err("同一版本內，這台模擬車已設定在其他 Tag。");
            }
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct StationUpdate {
    version: u64,
    expected_revision: u64,
    tag: String,
    #[serde(flatten)]
    change: StationChange,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum StationChange {
    Save { mapping: StationMapping },
    Remove,
}

#[derive(Deserialize)]
struct SimSpawnsUpdate {
    version: u64,
    spawns: BTreeMap<String, Option<String>>,
    #[serde(default)]
    models: Option<BTreeMap<String, Option<String>>>,
}

fn update_sim_spawns(state: &mut RcsState, request: &Request) -> Response {
    let update: SimSpawnsUpdate = match parse(request) {
        Ok(payload) => payload,
        Err(reply) => return reply,
    };
    if state.storage_error.is_some() {
        return error(503, "RCS 儲存異常，請先排除。");
    }
    let Some(index) = state
        .maps
        .versions
        .iter()
        .position(|v| v.id == update.version && v.ebd)
    else {
        return error(404, "找不到指定的場域地圖版本。");
    };
    let editing_active = state.maps.active == update.version;
    if editing_active {
        if state.auto_dispatch {
            return error(409, "請先暫停新任務派發，再修改啟用中版本的模擬起始位置。");
        }
        if map_sim::any_moving(&state.maps.versions[index]) {
            return error(409, "請等候所有模擬車停止後，再修改模擬起始位置。");
        }
    }
    let mut next_spawns = BTreeMap::new();
    let mut used_tags = BTreeSet::new();
    for (vid, tag_opt) in update.spawns {
        if vehicle_port(&vid).is_none() {
            return error(400, "找不到指定的模擬車。");
        }
        let Some(tag) = tag_opt.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()) else {
            continue;
        };
        if !state.maps.versions[index].graph.nodes.contains_key(&tag) {
            return error(400, "指定的起始 Tag 不在此地圖版本中。");
        }
        if !used_tags.insert(tag.clone()) {
            return error(400, "兩台模擬車不可設定在相同的起始 Tag。");
        }
        next_spawns.insert(vid, tag);
    }
    let mut next_models = state.maps.versions[index].sim_models.clone();
    if let Some(models) = update.models {
        next_models.clear();
        for (vid, model_opt) in models {
            if vehicle_port(&vid).is_none() {
                return error(400, "找不到指定的模擬車。");
            }
            let Some(mid) = model_opt.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()) else {
                continue;
            };
            if !mid.starts_with("AGV-")
                || mid.len() <= 4
                || mid.len() > 32
                || !mid
                    .bytes()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'-')
            {
                return error(400, "不支援的 AGV 3D 車型編號（須以 AGV- 開頭）。");
            }
            next_models.insert(vid, mid);
        }
    }
    let prev_spawns = state.maps.versions[index].sim_spawns.clone();
    let prev_models = state.maps.versions[index].sim_models.clone();
    let prev_stations = state.maps.versions[index].stations.clone();
    // Migrate legacy initial_vehicle fields out of station mappings when saving via sim_spawns.
    for station in state.maps.versions[index].stations.by_tag.values_mut() {
        station.initial_vehicle = None;
    }
    state.maps.versions[index].sim_spawns = next_spawns;
    state.maps.versions[index].sim_models = next_models;
    state.maps.versions[index].stations.revision += 1;
    if editing_active {
        if let Err(reason) = state.maps.versions[index].eligibility(&Graph::baseline()) {
            state.maps.versions[index].sim_spawns = prev_spawns;
            state.maps.versions[index].sim_models = prev_models;
            state.maps.versions[index].stations = prev_stations;
            return error(409, reason);
        }
    }
    save(state);
    if state.storage_error.is_some() {
        state.maps.versions[index].sim_spawns = prev_spawns;
        state.maps.versions[index].sim_models = prev_models;
        state.maps.versions[index].stations = prev_stations;
        return error(503, "模擬設定儲存失敗，已保留原資料。");
    }
    if editing_active {
        let _ = map_sim::initialize(&state.maps.versions[index]);
    }
    ok(json!({
        "sim_spawns": state.maps.versions[index].effective_spawns(),
        "sim_models": &state.maps.versions[index].sim_models,
        "stations": &state.maps.versions[index].stations
    }))
}

#[derive(Deserialize)]
struct RenameVersion {
    id: u64,
    name: String,
}

fn rename_version(state: &mut RcsState, request: &Request) -> Response {
    let target: RenameVersion = match parse(request) {
        Ok(v) => v,
        Err(reply) => return reply,
    };
    if state.storage_error.is_some() {
        return error(503, "RCS 儲存異常，請先排除。");
    }
    if target.id == 0 {
        return error(409, "無法重新命名預設模擬地圖。");
    }
    let name = target.name.trim();
    if name.is_empty() || name.chars().count() > 60 || name.chars().any(char::is_control) {
        return error(400, "請輸入 1 至 60 個字元的版本名稱。");
    }
    let Some(pos) = state.maps.versions.iter().position(|v| v.id == target.id) else {
        return error(404, "找不到指定的地圖版本。");
    };
    let old_name = state.maps.versions[pos].name.clone();
    if old_name == name {
        return ok(json!({"id": target.id, "name": name}));
    }
    let events = state.events.clone();
    state.maps.versions[pos].name = name.to_owned();
    log_event(
        state,
        "SYSTEM",
        &format!("地圖版本 {} 已更名為「{}」（原：{}）", target.id, name, old_name),
    );
    save(state);
    if state.storage_error.is_some() {
        state.maps.versions[pos].name = old_name;
        state.events = events;
        return error(503, "重新命名儲存失敗，已保留原名稱。");
    }
    ok(json!({"id": target.id, "name": name}))
}

#[derive(Deserialize)]
struct DeleteVersion {
    id: u64,
}

fn delete_version(state: &mut RcsState, request: &Request) -> Response {
    let target: DeleteVersion = match parse(request) {
        Ok(v) => v,
        Err(reply) => return reply,
    };
    if state.storage_error.is_some() {
        return error(503, "RCS 儲存異常，請先排除。");
    }
    if target.id == 0 {
        return error(409, "無法刪除預設模擬地圖。");
    }
    if state.maps.active == target.id {
        return error(409, "請先切換至其他版本，再刪除此地圖版本。");
    }
    let Some(pos) = state.maps.versions.iter().position(|v| v.id == target.id) else {
        return error(404, "找不到指定的地圖版本。");
    };
    let removed = state.maps.versions.remove(pos);
    let events = state.events.clone();
    log_event(
        state,
        "SYSTEM",
        &format!("已刪除地圖版本 {}（{}）", removed.id, removed.name),
    );
    save(state);
    if state.storage_error.is_some() {
        state.maps.versions.insert(pos, removed);
        state.events = events;
        return error(503, "刪除版本儲存失敗，已保留原資料。");
    }
    ok(json!({"deleted": target.id}))
}

fn update_station(state: &mut RcsState, request: &Request) -> Response {
    let update: StationUpdate = match parse(request) {
        Ok(payload) => payload,
        Err(reply) => return reply,
    };
    if state.storage_error.is_some() {
        return error(503, "RCS 儲存異常，請先排除。");
    }
    let Some(index) = state
        .maps
        .versions
        .iter()
        .position(|v| v.id == update.version && v.ebd)
    else {
        return error(404, "找不到指定的場域地圖版本。");
    };
    let editing_active = state.maps.active == update.version;
    if editing_active {
        if state.auto_dispatch {
            return error(409, "請先暫停新任務派發，再修改啟用中版本的站點對照。");
        }
        if map_sim::any_moving(&state.maps.versions[index]) {
            return error(409, "請等候所有模擬車停止後，再修改站點對照。");
        }
    }
    let version = &mut state.maps.versions[index];
    if !version.graph.nodes.contains_key(&update.tag) {
        return error(400, "這個 Tag 不在指定地圖版本。");
    }
    let stations = &mut version.stations;
    if stations.revision != update.expected_revision {
        return error(409, "站點對照已更新，請重新載入後再編輯。");
    }
    let mapping = match update.change {
        StationChange::Save { mut mapping } => {
            mapping.code = mapping.code.trim().to_ascii_uppercase();
            mapping.label = mapping.label.trim().to_owned();
            mapping.model_id = mapping
                .model_id
                .map(|s| s.trim().to_ascii_uppercase())
                .filter(|s| !s.is_empty());
            mapping.equipment_side = mapping
                .equipment_side
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty());
            Some(mapping)
        }
        StationChange::Remove => None,
    };
    if let Some(mapping) = &mapping {
        if let Err(reason) = stations.validate(&update.tag, mapping) {
            return error(400, reason);
        }
    }
    if stations.by_tag.get(&update.tag) == mapping.as_ref() {
        return ok(json!({"stations": stations}));
    }

    let previous = stations.clone();
    match mapping {
        Some(mapping) => {
            stations.by_tag.insert(update.tag, mapping);
        }
        None => {
            stations.by_tag.remove(&update.tag);
        }
    }
    stations.revision += 1;
    if editing_active {
        if let Err(reason) = state.maps.versions[index].eligibility(&Graph::baseline()) {
            state.maps.versions[index].stations = previous;
            return error(409, reason);
        }
    }
    save(state);
    if state.storage_error.is_some() {
        state.maps.versions[index].stations = previous;
        return error(503, "站點對照儲存失敗，已保留原資料。");
    }
    if editing_active {
        let _ = map_sim::initialize(&state.maps.versions[index]);
    }
    ok(json!({"stations": &state.maps.versions[index].stations}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_version_filters_graph_and_dispatch_in_the_same_direction() {
        let mut graph = Graph::baseline();
        let direct = ("A".into(), "J2".into());
        assert!(graph.directions.remove(&direct));
        assert!(graph.eligibility(&Graph::baseline()).is_ok());

        let state = RcsState {
            maps: Maps {
                active: 1,
                versions: vec![Version {
                    id: 1,
                    name: "closure".into(),
                    created_at: 0,
                    graph,
                    ebd: false,
                    stations: StationMappings::default(),
                    equipment: vec![],
                    sim_spawns: BTreeMap::new(),
                    sim_models: BTreeMap::new(),
                }],
            },
            ..RcsState::default()
        };
        let applied = state.maps.graph();
        let route = navigation::route_for_vehicle(&state, "A", "J2", "CT-SIM-01").unwrap();
        assert!(route.len() > 2);
        assert_eq!(
            navigation::route_for_vehicle(&state, "J2", "A", "CT-SIM-01").unwrap(),
            ["J2", "A"]
        );
        assert!(applied["edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|edge| edge["from"] == "J2"
                && edge["to"] == "A"
                && edge["bidirectional"] == false));
        let restored: RcsState =
            serde_json::from_value(serde_json::to_value(&state).unwrap()).unwrap();
        assert!(restored.maps.validate_active().is_ok());
        assert_eq!(restored.maps.graph(), applied);
    }

    #[test]
    fn unsupported_coordinates_or_disconnected_graph_are_ineligible() {
        let baseline = Graph::baseline();
        let mut changed = baseline.clone();
        changed.nodes.get_mut("A").unwrap().0 += 1.;
        assert!(changed.eligibility(&baseline).is_err());
        assert_eq!(changed.diff(&baseline)["moved_nodes"][0]["id"], "A");

        let mut changed = baseline.clone();
        changed
            .directions
            .retain(|(from, to)| from != "P1" && to != "P1");
        assert!(changed.eligibility(&baseline).is_err());
    }

    #[test]
    fn switching_requires_dispatch_paused_and_confirmed_vehicle_positions() {
        let mut state = RcsState::default();
        assert!(switch_blocker(&state).unwrap().contains("暫停"));
        state.auto_dispatch = false;
        assert!(switch_blocker(&state).unwrap().contains("連線"));
    }
}
