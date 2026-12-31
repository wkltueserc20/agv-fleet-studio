//! Local-only, seven-process WCS/RCS/ECS prototype. No ROS, PLC, or production endpoints.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
mod catalog;
mod charging;
mod dispatch;
mod deployment;
mod ecs_sources;
mod energy;
mod fleet_config;
mod fleet_health;
mod heartbeat;
mod readiness;
mod vehicle_fault;
mod navigation;
mod map_preview;
mod map_versions;
mod traffic;
mod yielding;
mod workflow;
mod protocol;
mod security;
use std::{
    collections::VecDeque,
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const INTEGRATION: u16 = 8210;
const RCS: u16 = 8211;
const PARKING_NODES: [&str; 5] = ["P1", "P2", "P3", "I1", "I2"];
static VEHICLE_ID: OnceLock<String> = OnceLock::new();
fn vehicle_id() -> &'static str {
    VEHICLE_ID.get().map(String::as_str).unwrap_or("CT-SIM-01")
}
fn default_kind() -> String {
    "TRANSPORT".into()
}
fn default_priority() -> String {
    "NORMAL".into()
}
fn default_vehicle_id() -> String {
    "CT-SIM-01".into()
}
fn vehicle_port(id: &str) -> Option<u16> {
    fleet_config::vehicle_port(id)
}
fn fleet_states() -> Vec<Value> {
    fleet_config::active_vehicles()
        .into_iter()
        .map(|cfg| {
            let id = cfg.vehicle_id.as_str();
            let port = cfg.port;
            match http_vehicle(id, "GET", "/api/state", Value::Null) {
                Ok(mut v) if v["vehicle_id"] == id => {
                    v["port"] = json!(port);
                    v["host"] = json!(cfg.host);
                    v["color"] = json!(cfg.color);
                    v["fleet_mode"] = json!(cfg.mode);
                    if cfg.mode == "REAL" {
                        v["mode"] = json!("REAL_AGV");
                    }
                    v
                }
                Ok(_) => json!({"vehicle_id":id,"port":port,"host":cfg.host,"color":cfg.color,"fleet_mode":cfg.mode,"mode":if cfg.mode=="REAL"{"REAL_AGV"}else{"SIMULATION"},"online":false,"error":"車端車號與連線設定不符"}),
                Err(e) => json!({"vehicle_id":id,"port":port,"host":cfg.host,"color":cfg.color,"fleet_mode":cfg.mode,"mode":if cfg.mode=="REAL"{"REAL_AGV"}else{"SIMULATION"},"online":false,"error":e}),
            }
        })
        .collect()
}
const NOTES_UI:&str=include_str!("../web/notes.html");
const ARCHITECTURE_UI: &str = include_str!("../web/architecture.html");
const UI: &str = include_str!("../web/index.html");
const TRAFFIC_UI: &str = include_str!("../web/traffic.html");
const TRAFFIC_SCRIPT: &str = include_str!("../web/traffic.js");
const CATALOG_UI: &str = include_str!("../web/catalog.html");
const FLEET_UI: &str = include_str!("../web/fleet.html");
const STATION_UI: &str = include_str!("../web/stations.html");
const STATION_SCRIPT: &str = include_str!("../web/stations.js");
const FACTORY_SCRIPT: &str = include_str!("../web/factory.js");
const MODEL_LIBRARY_UI: &str = include_str!("../web/model-library.html");
const SHARED_3D_CATALOG_SCRIPT: &str = include_str!("../web/shared-3d-catalog.js");
const MODEL_LIBRARY_SCRIPT: &str = include_str!("../web/model-library.js");
const FACTORY_MODELS: &str = concat!(
    "const SimuLab = (() => {\n",
    include_str!("../web/vendor/simulab/engine.js"),
    "\nreturn {Cam,Xf,drawBox,drawCyl,drawPrism,rrPlan,fillStroke,onPlane};\n})();\n",
    include_str!("../web/factory-models.js"),
);
const ROAD_SCRIPT: &str = include_str!("../web/roads.js");
const CONSOLE_SCRIPT: &str = include_str!("../web/console.js");
const WORKFLOW_UI: &str = include_str!("../web/workflow.html");
const WORKFLOW_SCRIPT: &str = include_str!("../web/workflow.js");
const APP_THEME: &str = concat!(
    include_str!("../web/vendor/astryx/neutral.css"),
    "\n",
    include_str!("../web/theme.css"),
    "\n",
    include_str!("../web/astryx-workbench.css"),
);

fn theme_asset(request: &Request) -> Option<Response> {
    if request.method != "GET" {
        return None;
    }
    if matches!(request.path.as_str(), "/favicon.svg" | "/favicon.ico") {
        let icon: &[u8] = include_bytes!("../web/favicon.svg");
        return Some(Response {
            code: 200,
            body: icon.to_vec(),
            content_type: "image/svg+xml",
            extra_headers: vec!["Cache-Control: public, max-age=86400".into()],
        });
    }
    if request.path == "/assets/logo-chingtech.svg" {
        let logo: &[u8] = include_bytes!("../web/logo-chingtech.svg");
        return Some(Response {
            code: 200,
            body: logo.to_vec(),
            content_type: "image/svg+xml",
            extra_headers: vec!["Cache-Control: public, max-age=86400".into()],
        });
    }
    let js_asset: Option<&[u8]> = match request.path.as_str() {
        "/assets/vendor/number-flow/number-flow.mjs" => Some(include_bytes!("../web/vendor/number-flow/number-flow.mjs")),
        "/assets/vendor/number-flow/lite.mjs" => Some(include_bytes!("../web/vendor/number-flow/lite.mjs")),
        "/assets/vendor/number-flow/plugins.mjs" => Some(include_bytes!("../web/vendor/number-flow/plugins.mjs")),
        "/assets/vendor/motion/motion.mjs" => Some(include_bytes!("../web/vendor/motion/motion.mjs")),
        "/assets/ui-motion.mjs" => Some(include_bytes!("../web/ui-motion.mjs")),
        "/assets/ui-auth.mjs" => Some(include_bytes!("../web/ui-auth.mjs")),
        _ => None,
    };
    if let Some(body) = js_asset {
        return Some(Response {
            code: 200,
            body: body.to_vec(),
            content_type: "text/javascript; charset=utf-8",
            extra_headers: vec!["Cache-Control: public, max-age=3600".into()],
        });
    }
    let font: &[u8] = match request.path.as_str() {
        "/assets/astryx/figtree-400.woff2" => include_bytes!("../web/vendor/astryx/figtree-latin-400-normal.woff2"),
        "/assets/astryx/figtree-600.woff2" => include_bytes!("../web/vendor/astryx/figtree-latin-600-normal.woff2"),
        "/assets/astryx/figtree-700.woff2" => include_bytes!("../web/vendor/astryx/figtree-latin-700-normal.woff2"),
        _ => return None,
    };
    Some(Response { code: 200, body: font.to_vec(), content_type: "font/woff2", extra_headers: vec![] })
}
const APP_SHELL: &str = include_str!("../web/shell.html");
fn app_shell(role: &str) -> String {
    APP_SHELL.replace("__AGV_PORT__", &if role == "agv" { vehicle_port(vehicle_id()).unwrap_or(8212) } else { 8212 }.to_string())
        .replace(&format!("data-service=\"{role}\""), &format!("data-service=\"{role}\" aria-current=\"page\""))
}
const APP_SCRIPT: &str = include_str!("../web/app.js");
const NODES: [(&str, f64, f64); 18] = [
    ("A", 15., 25.),
    ("B", 80., 25.),
    ("WIP", 80., 78.),
    ("C", 15., 78.),
    ("HOME", 48., 52.),
    ("P1", 30., 55.),
    ("P2", 48., 64.),
    ("P3", 65., 55.),
    ("CUT", 15., 7.),
    ("CNC", 36., 7.),
    ("OVEN", 58., 7.),
    ("PACK", 80., 7.),
    ("CHG1", 96., 38.),
    ("CHG2", 96., 64.),
    ("S1", 15., 94.),
    ("S2", 36., 94.),
    ("I1", 58., 94.),
    ("I2", 80., 94.),
];
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn terminal(s: &str) -> bool {
    matches!(s, "COMPLETED" | "CANCELED" | "FAILED" | "INTERRUPTED")
}
fn node(id: &str) -> Option<(f64, f64)> {
    NODES.iter().find(|n| n.0 == id).map(|n| (n.1, n.2))
}

#[derive(Clone, Serialize, Deserialize)]
struct Task {
    id: String,
    #[serde(default = "default_kind")]
    kind: String,
    #[serde(default = "default_priority")]
    priority: String,
    #[serde(default)]
    parent_task: Option<String>,
    #[serde(default)]
    job_id: Option<String>,
    #[serde(default)]
    allow_loaded: bool,
    #[serde(default)]
    charge_move: bool,
    request_id: String,
    from: String,
    to: String,
    status: String,
    progress: u32,
    phase: String,
    created_at: u64,
    updated_at: u64,
    note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dispatch_issue: Option<dispatch::DispatchIssue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    execution_fault: Option<vehicle_fault::Fault>,
    last_seq: u64,
    #[serde(default)]
    assigned_vehicle: Option<String>,
    #[serde(default)]
    requested_vehicle: Option<String>,
    #[serde(default)]
    wait_reason: Option<String>,
    #[serde(default)]
    wait_since: Option<u64>,
    #[serde(default)]
    timing: TaskTiming,
    #[serde(default)]
    routes: Vec<navigation::RouteGrant>,
    #[serde(default)]
    created_by: Option<String>,
    #[serde(default)]
    canceled_by: Option<String>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
struct TaskTiming {
    dispatched_at: Option<u64>,
    accepted_at: Option<u64>,
    first_progress_at: Option<u64>,
    completed_at: Option<u64>,
    canceled_at: Option<u64>,
    interrupted_at: Option<u64>,
}
#[derive(Clone, Serialize, Deserialize)]
struct Event {
    at: u64,
    task_id: String,
    message: String,
    #[serde(default)]
    vehicle_id: Option<String>,
}
#[derive(Serialize, Deserialize)]
struct RcsState {
    #[serde(default)]
    maps: map_versions::Maps,
    #[serde(default)]
    charging: charging::Charging,
    #[serde(default)]
    job_cancellations: Vec<workflow::JobCancellation>,
    #[serde(default)]
    job_recoveries: Vec<workflow::recovery::Receipt>,
    #[serde(default)]
    job_locks: Vec<workflow::VehicleLock>,
    tasks: Vec<Task>,
    events: VecDeque<Event>,
    auto_dispatch: bool,
    #[serde(skip)]
    storage_error: Option<String>,
    #[serde(skip)]
    heartbeats: heartbeat::Receipts,
    #[serde(default)]
    traffic: traffic::Traffic,
    #[serde(default)]
    roads: navigation::RoadState,
}
impl Default for RcsState {
    fn default() -> Self {
        Self {
            maps: map_versions::Maps::default(),
            charging: charging::Charging::default(),
            job_cancellations: vec![],
            job_recoveries: vec![],
            job_locks: vec![],
            tasks: vec![],
            events: VecDeque::new(),
            auto_dispatch: true,
            heartbeats: heartbeat::Receipts::default(),
            storage_error: None,
            traffic: traffic::Traffic::default(),
            roads: navigation::RoadState::default(),
        }
    }
}
fn db_path() -> PathBuf {
    std::env::var_os("RCS_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("data"))
        .join("rcs.json")
}
fn taipei_date_str(ms: u64) -> String {
    let secs = (ms / 1000).saturating_add(8 * 3600);
    let z = (secs / 86_400) as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    format!("{year:04}-{m:02}-{d:02}")
}

fn valid_log_date(date: &str) -> bool {
    let b = date.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

fn url_decode_param(raw: &str) -> String {
    let mut out = Vec::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
            out.push(bytes[i]);
            i += 1;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return Some(url_decode_param(v));
            }
        }
    }
    None
}

pub(crate) fn append_daily_log(service: &str, entry: &Value) {
    if !matches!(service, "rcs" | "ecs") {
        return;
    }
    let ts = entry["at"].as_u64().unwrap_or_else(now);
    let date = taipei_date_str(ts);
    let dir = db_path().parent().unwrap().join("logs");
    let _ = fs::create_dir_all(&dir);
    let file_path = dir.join(format!("{service}-{date}.jsonl"));
    if let Ok(mut line) = serde_json::to_string(entry) {
        line.push('\n');
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(file_path) {
            let _ = f.write_all(line.as_bytes());
        }
    }
}

fn query_daily_logs(r: &Request) -> Response {
    let service = query_param(&r.query, "service").unwrap_or_else(|| "rcs".into());
    if !matches!(service.as_str(), "rcs" | "ecs") {
        return error(400, "service 僅支援 rcs 或 ecs");
    }
    let date = query_param(&r.query, "date")
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| taipei_date_str(now()));
    if !valid_log_date(&date) {
        return error(400, "日期格式須為 YYYY-MM-DD");
    }
    let q = query_param(&r.query, "q")
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let limit = query_param(&r.query, "limit")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(300)
        .clamp(1, 1000);
    let dir = db_path().parent().unwrap().join("logs");
    let prefix = format!("{service}-");
    let mut available_dates: Vec<String> = fs::read_dir(&dir)
        .ok()
        .into_iter()
        .flat_map(|rd| rd.filter_map(|e| e.ok()))
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.strip_prefix(&prefix)
                .and_then(|rest| rest.strip_suffix(".jsonl"))
                .filter(|d| valid_log_date(d))
                .map(str::to_owned)
        })
        .collect();
    available_dates.sort();
    available_dates.reverse();
    let file_path = dir.join(format!("{service}-{date}.jsonl"));
    let mut entries: Vec<Value> = Vec::new();
    if let Ok(text) = fs::read_to_string(&file_path) {
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
                if !q.is_empty() {
                    let hay = format!(
                        "{} {} {} {}",
                        val["task_id"].as_str().unwrap_or(""),
                        val["vehicle_id"].as_str().unwrap_or(""),
                        val["station"].as_str().unwrap_or(""),
                        val["message"].as_str().unwrap_or("")
                    )
                    .to_lowercase();
                    if !hay.contains(&q) {
                        continue;
                    }
                }
                entries.push(val);
            }
        }
    }
    entries.reverse();
    let total = entries.len();
    entries.truncate(limit);
    ok(json!({
        "service": service,
        "date": date,
        "total": total,
        "available_dates": available_dates,
        "entries": entries,
    }))
}

fn log_event(s: &mut RcsState, id: &str, msg: &str) {
    let ts = now();
    let vehicle_id = s
        .tasks
        .iter()
        .find(|t| t.id == id)
        .and_then(|t| t.assigned_vehicle.clone());
    append_daily_log(
        "rcs",
        &json!({
            "at": ts,
            "task_id": id,
            "vehicle_id": vehicle_id,
            "message": msg,
        }),
    );
    s.events.push_front(Event {
        at: ts,
        task_id: id.into(),
        message: msg.into(),
        vehicle_id,
    });
    s.events.truncate(150);
}
fn save(s: &mut RcsState) {
    let p = db_path();
    let r = (|| -> Result<(), Box<dyn std::error::Error>> {
        fs::create_dir_all(p.parent().unwrap())?;
        let tmp = p.with_extension("tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(s)?)?;
        fs::rename(tmp, p)?;
        Ok(())
    })();
    s.storage_error = r.err().map(|e| e.to_string());
}
fn load() -> Result<RcsState, String> {
    let p = db_path();
    let mut s: RcsState = match fs::read(&p) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| {
            format!(
                "Cannot parse {}: {e}. Existing file preserved.",
                p.display()
            )
        })?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => RcsState::default(),
        Err(e) => return Err(e.to_string()),
    };
    s.maps.validate_active()?;
    for observation in &mut s.traffic.observations {
        observation["online"] = json!(false);
    }
    let mut ids = vec![];
    for t in &mut s.tasks {
        if !terminal(&t.status) && t.status != "QUEUED" {
            if t.status == "DISPATCHING" {
                t.dispatch_issue = Some(dispatch::DispatchIssue::unknown(
                    "DELIVERY_RCS_RESTARTED", "RCS 重啟前未保存車端接單結果"));
            }
            t.status = "INTERRUPTED".into();
            t.note = "RCS 重啟，先前執行結果待人工確認；不自動重派。".into();
            t.updated_at = now();
            t.timing.interrupted_at = Some(t.updated_at);
            ids.push(t.id.clone());
        }
    }
    for id in ids {
        log_event(&mut s, &id, "重啟復原：執行中任務標示待確認");
    }
    save(&mut s);
    if let Some(e) = &s.storage_error {
        return Err(format!("RCS storage unavailable: {e}"));
    }
    Ok(s)
}

#[derive(Clone, Serialize, Deserialize)]
struct Mission {
    task_id: String,
    #[serde(default = "default_kind")]
    kind: String,
    #[serde(default = "default_priority")]
    priority: String,
    #[serde(default)]
    parent_task: Option<String>,
    from: String,
    to: String,
    #[serde(default = "default_vehicle_id")]
    vehicle_id: String,
    #[serde(default)]
    allow_loaded: bool,
    #[serde(default)]
    charge_move: bool,
    #[serde(default)]
    min_battery: Option<u8>,
}
#[derive(Clone, Serialize, Deserialize)]
struct Callback {
    task_id: String,
    seq: u64,
    status: String,
    progress: u32,
    phase: String,
    #[serde(default = "default_vehicle_id")]
    vehicle_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    boot_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fault: Option<vehicle_fault::Fault>,
}
#[derive(Clone)]
struct Active {
    mission: Mission,
    ticks: u32,
    seq: u64,
    motion: Option<navigation::Motion>,
}
struct Vehicle {
    active: Option<Active>,
    execution_fault: Option<Callback>,
    display_name: String,
    model: String,
    energy: energy::Energy,
    readiness: readiness::Readiness,
    charging: Option<charging::OnboardCharge>,
    x: f64,
    y: f64,
    paused: bool,
    last_task: Option<Callback>,
    seen: VecDeque<String>,
    pending: VecDeque<Callback>,
    phase: String,
    progress: u32,
    callback_error: Option<String>,
    waiting_for: Option<String>,
    route_path: Vec<String>,
    route_token: Option<String>,
    road_edge: Option<(String, String)>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct VehicleProfile {
    battery: u8,
    display_name: String,
    model: String,
}

impl Default for Vehicle {
    fn default() -> Self {
        Self {
            active: None,
            execution_fault: None,
            readiness: readiness::Readiness::default(),
            charging: None,
            display_name: vehicle_id().into(),
            model: "SIM-LIFT".into(),
            energy: energy::Energy::default(),
            x: match vehicle_id() {
                "CT-SIM-02" => 48.,
                "CT-SIM-03" => 65.,
                _ => 30.,
            },
            y: if vehicle_id() == "CT-SIM-02" {
                64.
            } else {
                55.
            },
            paused: false,
            last_task: None,
            seen: VecDeque::new(),
            pending: VecDeque::new(),
            phase: "待命".into(),
            progress: 0,
            callback_error: None,
            waiting_for: None,
            route_path: vec![],
            route_token: None,
            road_edge: None,
        }
    }
}
type Shared<T> = Arc<Mutex<T>>;

static ROLE: OnceLock<String> = OnceLock::new();
static TRACE_SEQUENCE: AtomicU64 = AtomicU64::new(1);
static TRACES: OnceLock<Mutex<VecDeque<ApiTrace>>> = OnceLock::new();
#[derive(Clone, Serialize)]
struct ApiTrace {
    id: String,
    at: u64,
    received_at: u64,
    response_ready_at: u64,
    responded_at: Option<u64>,
    source: String,
    target: String,
    port: u16,
    method: String,
    path: String,
    task_id: Option<String>,
    job_id: Option<String>,
    command_id: Option<String>,
    vehicle_id: Option<String>,
    request: Value,
    response: Value,
    status: u16,
    duration_ms: f64,
    write_error: Option<String>,
}
fn trace_store() -> &'static Mutex<VecDeque<ApiTrace>> {
    TRACES.get_or_init(|| Mutex::new(VecDeque::new()))
}
fn trace_value(bytes: &[u8]) -> Value {
    if bytes.is_empty() {
        return Value::Null;
    }
    if bytes.len() > 65536 {
        return json!({"_notice":"內容超過 64 KiB，僅顯示預覽", "preview":String::from_utf8_lossy(bytes).chars().take(4000).collect::<String>()});
    }
    serde_json::from_slice(bytes).unwrap_or_else(|_| json!({"text":String::from_utf8_lossy(bytes)}))
}
fn record_trace(
    role: &str,
    port: u16,
    req: &Request,
    res: &Response,
    at: u64,
    response_ready_at: u64,
    responded_at: Option<u64>,
    duration_ms: f64,
    write_error: Option<String>,
) {
    if !req.path.starts_with("/api/")
        || matches!(
            req.path.as_str(),
            "/api/snapshot" | "/api/maps/operating" | "/api/traces" | "/api/catalog" | "/api/dashboard" | "/api/workflow"
        )
        || (req.method == "GET" && req.path == "/api/maps/simulation")
    {
        return;
    }
    let source = if role == "central"
        && req.path.starts_with("/api/v1/")
        && req.source == "browser"
        && !req.headers.contains_key("sec-fetch-site")
        && !req.headers.contains_key("origin")
    {
        "api-client"
    } else {
        req.source.as_str()
    };
    let mut traces = trace_store().lock().unwrap();
    let request = trace_value(&req.body);
    let is_wrapped_v1_get = req.path == "/api/v1-command" && request["method"].as_str() == Some("GET");
    // Sample routine vehicle telemetry & wrapped v1 GET queries while retaining task and control requests.
    if (req.method == "GET" || is_wrapped_v1_get || req.path == "/api/heartbeat")
        && traces.iter().any(|t| {
            t.method == req.method
                && t.source == source
                && t.path == req.path
                && (!is_wrapped_v1_get || t.request["path"] == request["path"])
                && (req.path != "/api/heartbeat" || t.status == res.code)
                && at.saturating_sub(t.at) < 2000
        })
    {
        return;
    }
    let response = trace_value(&res.body);
    let task_id = response["task_id"]
        .as_str()
        .or(response["task"]["id"].as_str())
        .or(request["task_id"].as_str())
        .map(str::to_owned)
        .or_else(|| req.path.strip_prefix("/api/cancel/").map(str::to_owned));
    let trace_vehicle = request["vehicle_id"]
        .as_str()
        .or(response["vehicle_id"].as_str())
        .or(response["simulation"]["vehicle_id"].as_str())
        .or(response["task"]["assigned_vehicle"].as_str())
        .map(str::to_owned)
        .or_else(|| {
            if role == "agv" {
                Some(vehicle_id().into())
            } else if req.source.starts_with("CT-SIM-") {
                Some(req.source.clone())
            } else {
                None
            }
        });
    let job_id=request["job_id"].as_str().or(response["job"]["id"].as_str())
        .or(response["job_id"].as_str()).or(response["interaction"]["job_id"].as_str()).map(str::to_owned);
    let command_id=request["command_id"].as_str().or(response["interaction"]["command_id"].as_str()).map(str::to_owned);
    traces.push_front(ApiTrace {
        id: format!(
            "{}-{}",
            std::process::id(),
            TRACE_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ),
        at,
        received_at: at,
        response_ready_at,
        responded_at,
        source: source.into(),
        target: role.into(),
        port,
        method: req.method.clone(),
        path: req.path.clone(),
        task_id,
        job_id,
        command_id,
        vehicle_id: trace_vehicle,
        request,
        response,
        status: res.code,
        duration_ms,
        write_error,
    });
    // Independent retention: routine GET polling (including wrapped v1 GET) and POST /api/heartbeat must never evict real task/order traces.
    let (mut control, mut query, mut heartbeat) = (0, 0, 0);
    traces.retain(|t| {
        if t.method == "GET" || (t.path == "/api/v1-command" && t.request["method"].as_str() == Some("GET")) {
            query += 1;
            query <= 20
        } else if t.path == "/api/heartbeat" {
            heartbeat += 1;
            heartbeat <= 20
        } else {
            control += 1;
            control <= 160
        }
    });
}

struct Request {
    method: String,
    path: String,
    body: Vec<u8>,
    source: String,
    query: String,
    headers: std::collections::BTreeMap<String,String>,
}
struct Response {
    code: u16,
    body: Vec<u8>,
    content_type: &'static str,
    extra_headers: Vec<String>,
}
impl Response {
    fn with_header(mut self, header: String) -> Self {
        self.extra_headers.push(header);
        self
    }
}
fn response(code: u16, value: Value) -> Response {
    Response {
        code,
        body: serde_json::to_vec(&value).unwrap(),
        content_type: "application/json; charset=utf-8",
        extra_headers: vec![],
    }
}
fn ok(value: Value) -> Response {
    response(200, value)
}
fn error(code: u16, msg: &str) -> Response {
    response(code, json!({"error":msg}))
}
fn parse<T: for<'de> Deserialize<'de>>(r: &Request) -> Result<T, Response> {
    serde_json::from_slice(&r.body).map_err(|e| error(400, &format!("資料格式錯誤：{e}")))
}

// Deliberately small local HTTP transport: bounded payload, timeout, one request per connection.
// This prototype defaults to loopback. Keep configured network listeners on a test network.
fn read_request(s: &mut TcpStream) -> Result<Request, String> {
    s.set_read_timeout(Some(Duration::from_secs(3)))
        .map_err(|e| e.to_string())?;
    let mut data = vec![];
    let end;
    loop {
        let mut b = [0u8; 2048];
        let n = s.read(&mut b).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("Incomplete headers".into());
        }
        data.extend_from_slice(&b[..n]);
        if let Some(i) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            end = i + 4;
            break;
        }
        if data.len() > 16384 {
            return Err("Headers too large".into());
        }
    }
    let head = std::str::from_utf8(&data[..end]).map_err(|e| e.to_string())?;
    let mut lines = head.lines();
    let mut first = lines.next().unwrap_or("").split_whitespace();
    let method = first.next().unwrap_or("").to_string();
    let target = first.next().unwrap_or("");
    let (path,query) = target.split_once('?').unwrap_or((target,""));
    let path = path.to_string();
    let query = query.to_string();
    let mut headers = std::collections::BTreeMap::new();
    for line in head.lines().skip(1) {
        if let Some((key,value))=line.split_once(':') {
            let key=key.to_ascii_lowercase();
            if headers.insert(key.clone(),value.trim().to_string()).is_some()
                && matches!(key.as_str(),"authorization"|"idempotency-key") {
                return Err("Duplicate security header".into());
            }
        }
    }
    let mut length = 0usize;
    let mut lengths = 0;
    let host_header = headers.get("host").map(String::as_str);
    for l in head.lines().skip(1) {
        if let Some((k, v)) = l.split_once(':') {
            let origin = v.trim();
            let same_host = host_header.is_some_and(|h| {
                origin == format!("http://{h}") || origin == format!("https://{h}")
            });
            if k.eq_ignore_ascii_case("origin") && !same_host && !deployment::allowed_origin(origin)
            {
                return Err("Only configured simulator origins may make requests".into());
            }
        }
    }
    if method == "POST"
        && !head.lines().any(|l| {
            l.split_once(':').is_some_and(|(k, v)| {
                k.eq_ignore_ascii_case("content-type") && v.trim().starts_with("application/json")
            })
        })
    {
        return Err("POST requires application/json".into());
    }
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                lengths += 1;
                length = v.trim().parse().map_err(|_| "Invalid content length")?;
            }
            if k.eq_ignore_ascii_case("transfer-encoding") {
                return Err("Chunked requests are not supported".into());
            }
        }
    }
    let max_len = if matches!(path.as_str(), "/api/maps/versions" | "/api/sim/map" | "/api/sim/ebd") {
        1_048_576
    } else {
        32768
    };
    if lengths > 1 || length > max_len {
        return Err("Invalid payload size".into());
    }
    let raw_source = head
        .lines()
        .find_map(|l| {
            l.split_once(':')
                .filter(|(k, _)| k.eq_ignore_ascii_case("x-lab-source"))
                .map(|(_, v)| v.trim().chars().take(64).collect())
        });
    let source = security::verify_internal_source(raw_source, &headers);
    while data.len() - end < length {
        let mut b = [0u8; 2048];
        let n = s.read(&mut b).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("Incomplete body".into());
        }
        data.extend_from_slice(&b[..n]);
    }
    Ok(Request {
        method,
        path,
        body: data[end..end + length].to_vec(),
        source,
        query,
        headers,
    })
}
fn http(port: u16, method: &str, path: &str, body: Value) -> Result<Value, String> {
    let (status, v) = http_response(port, method, path, body)?;
    if status >= 400 {
        Err(v["error"].as_str().unwrap_or("Service error").to_string())
    } else {
        Ok(v)
    }
}
fn http_vehicle(vid: &str, method: &str, path: &str, body: Value) -> Result<Value, String> {
    let (status, v) = http_vehicle_response(vid, method, path, body)?;
    if status >= 400 {
        Err(v["error"].as_str().unwrap_or("Service error").to_string())
    } else {
        Ok(v)
    }
}
fn http_vehicle_response(vid: &str, method: &str, path: &str, body: Value) -> Result<(u16, Value), String> {
    let addr = fleet_config::vehicle_connect_addr(vid)
        .ok_or_else(|| format!("找不到車輛 {vid} 的連線設定"))?;
    http_response_addr(addr, method, path, body)
}
fn http_response(port: u16, method: &str, path: &str, body: Value) -> Result<(u16, Value), String> {
    http_response_addr_with_actor(deployment::connect(port), method, path, body, None)
}
fn http_response_addr(addr: std::net::SocketAddr, method: &str, path: &str, body: Value) -> Result<(u16, Value), String> {
    http_response_addr_with_actor(addr, method, path, body, None)
}
fn http_response_addr_with_actor(
    addr: std::net::SocketAddr,
    method: &str,
    path: &str,
    body: Value,
    actor: Option<&str>,
) -> Result<(u16, Value), String> {
    let mut s =
        TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(Duration::from_secs(3)))
        .map_err(|e| e.to_string())?;
    s.set_write_timeout(Some(Duration::from_secs(3)))
        .map_err(|e| e.to_string())?;
    let b = if method == "GET" {
        vec![]
    } else {
        serde_json::to_vec(&body).map_err(|e| e.to_string())?
    };
    let token_header = security::internal_token()
        .map(|t| format!("X-Internal-Token: {t}\r\n"))
        .unwrap_or_default();
    let actor_header = actor
        .filter(|a| !a.is_empty())
        .map(|a| format!("X-Actor-Label: {a}\r\n"))
        .unwrap_or_default();
    write!(s,"{method} {path} HTTP/1.1\r\nHost: {addr}\r\nX-Lab-Source: {}\r\n{token_header}{actor_header}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",ROLE.get().map(String::as_str).unwrap_or("test"),b.len()).map_err(|e|e.to_string())?;
    s.write_all(&b).map_err(|e| e.to_string())?;
    let mut bytes = vec![];
    std::io::Read::by_ref(&mut s)
        .take(2_000_000)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    let i = bytes
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("Invalid HTTP response")?;
    let status = String::from_utf8_lossy(&bytes[..i])
        .split_whitespace()
        .nth(1)
        .unwrap_or("")
        .parse::<u16>()
        .unwrap_or(500);
    let v: Value = serde_json::from_slice(&bytes[i + 4..]).map_err(|e| e.to_string())?;
    Ok((status, v))
}
fn proxy(port: u16, r: &Request) -> Response {
    let body = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
    let actor = security::actor_label(r);
    match http_response_addr_with_actor(deployment::connect(port), &r.method, &r.path, body, actor.as_deref()) {
        Ok((code, v)) => {
            let mut response = ok(v);
            response.code = code;
            response
        },
        Err(e) => error(502, &e),
    }
}

fn proxy_raw(port: u16, path: &str, default_type: &'static str) -> Response {
    let addr = deployment::connect(port);
    let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_secs(3)) else {
        return error(502, "無法連線到 RCS 讀取 3D 模型資產。");
    };
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(3)));
    let token_header = security::internal_token()
        .map(|t| format!("X-Internal-Token: {t}\r\n"))
        .unwrap_or_default();
    if write!(
        s,
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nX-Lab-Source: {}\r\n{token_header}Connection: close\r\n\r\n",
        ROLE.get().map(String::as_str).unwrap_or("central")
    )
    .is_err()
    {
        return error(502, "無法向 RCS 請求 3D 模型資產。");
    }
    let mut bytes = Vec::new();
    if std::io::Read::by_ref(&mut s)
        .take(8_000_000)
        .read_to_end(&mut bytes)
        .is_err()
    {
        return error(502, "讀取 RCS 3D 模型資產失敗。");
    }
    let Some(i) = bytes.windows(4).position(|w| w == b"\r\n\r\n") else {
        return error(502, "RCS 3D 模型回應格式無效。");
    };
    let head = String::from_utf8_lossy(&bytes[..i]);
    let code = head
        .split_whitespace()
        .nth(1)
        .and_then(|v| v.parse::<u16>().ok())
        .unwrap_or(500);
    let content_type = if code == 200 {
        default_type
    } else {
        "application/json; charset=utf-8"
    };
    Response {
        code,
        content_type,
        body: bytes[i + 4..].to_vec(),
        extra_headers: vec![],
    }
}

fn rcs_state_json(state: &Shared<RcsState>) -> Value {
    let s = state.lock().unwrap();
    let mut roads = s.roads.view(s.maps.graph());
    if s.maps.custom_map_id().is_some() {
        let map_res = map_versions::map_sim::reservations(&s);
        if !map_res.is_empty() {
            roads["reservations"] = json!(map_res);
        }
    }
    let stations = map_versions::map_sim::stations_view(&s).unwrap_or_else(|| s.traffic.view());
    let sim_speed = map_versions::map_sim::sim_speed();
    let deadlocks = map_versions::map_sim::deadlocks(&s);
    json!({"role":"rcs","tasks":s.tasks,"events":s.events,"auto_dispatch":s.auto_dispatch,"storage_error":s.storage_error,"stations":stations,"roads":roads,"charging":s.charging.view(),"job_locks":s.job_locks,"job_cancellations":s.job_cancellations,"job_recoveries":s.job_recoveries,"sim_speed":sim_speed,"deadlocks":deadlocks})
}

fn common(role: &str, r: &Request, state: Option<&Shared<RcsState>>) -> Option<Response> {
    if role == "rcs" && r.method == "GET" {
        if let Some(response) = map_preview::get(&r.path) {
            return Some(response);
        }
    }
    if r.method == "GET" {
        let shared_asset = match r.path.as_str() {
            "/assets/shared-library/uph-r3.mjs" => Some((("r3", "uph-library-previews.mjs"), "text/javascript; charset=utf-8")),
            "/assets/eq010/viewer.mjs" => Some((("eq010", "viewer.mjs"), "text/javascript; charset=utf-8")),
            "/assets/eq010/frame-mesh.mjs" => Some((("eq010", "frame-mesh.mjs"), "text/javascript; charset=utf-8")),
            "/assets/eq010/Aluminum_Frame_36_Dark_Gray.glb" => Some((("eq010", "Aluminum_Frame_36_Dark_Gray.glb"), "model/gltf-binary")),
            _ => None,
        };
        if let Some(((folder, name), mime)) = shared_asset {
            if role == "central" {
                return Some(proxy_raw(RCS, &r.path, mime));
            }
            if role == "rcs" {
                let db = db_path();
                if let Some(root) = db.parent() {
                    if let Ok(body) = std::fs::read(root.join("shared-models").join(folder).join(name)) {
                        return Some(Response { code: 200, body, content_type: mime, extra_headers: vec![] });
                    }
                }
                return Some(error(404, "Private shared model asset is not installed."));
            }
        }
        let asset: Option<(&[u8], &str)> = match r.path.as_str() {
            "/assets/eq001/AGV_Forklift_Web.glb" => Some((include_bytes!("../web/assets/eq001/AGV_Forklift_Web.glb"), "model/gltf-binary")),
            "/assets/eq001/AGV_Carrier.glb" => Some((include_bytes!("../web/assets/eq001/AGV_Carrier.glb"), "model/gltf-binary")),
            "/assets/eq001/AGV_SIMULAB.mjs" => Some((include_bytes!("../web/assets/eq001/AGV_SIMULAB.mjs"), "text/javascript; charset=utf-8")),
            "/assets/eq001/eq001-three.mjs" => Some((include_bytes!("../web/vendor/three/eq001-three.mjs"), "text/javascript; charset=utf-8")),
            "/assets/eq001/viewer.mjs" => Some((include_bytes!("../web/eq001-viewer.mjs"), "text/javascript; charset=utf-8")),
            "/assets/eq002/AGV_Roller_Web.glb" => Some((include_bytes!("../web/assets/eq002/AGV_Roller_Web.glb"), "model/gltf-binary")),
            "/assets/eq002/viewer.mjs" => Some((include_bytes!("../web/eq002-viewer.mjs"), "text/javascript; charset=utf-8")),
            "/assets/eq002/AGV_Roller.mjs" => Some((include_bytes!("../web/assets/eq002/AGV_Roller.mjs"), "text/javascript; charset=utf-8")),
            "/assets/eq002/AGV_Roller_Config.json" => Some((include_bytes!("../web/assets/eq002/AGV_Roller_Config.json"), "application/json")),
            "/assets/eq003/AGV_115CT1125_Web.glb" => Some((include_bytes!("../web/assets/eq003/AGV_115CT1125_Web.glb"), "model/gltf-binary")),
            "/assets/eq003/viewer.mjs" => Some((include_bytes!("../web/eq003-viewer.mjs"), "text/javascript; charset=utf-8")),
            "/assets/eq003/animation.mjs" => Some((include_bytes!("../web/vendor/three/animation.mjs"), "text/javascript; charset=utf-8")),
            _ => None,
        };
        if let Some((body, content_type)) = asset {
            return Some(Response { code: 200, body: body.to_vec(), content_type, extra_headers: vec![] });
        }
    }
    if role != "agv" {
        if r.path.starts_with("/api/jobs/") && r.path.ends_with("/recover") && role=="central" {return Some(error(403,"人工復歸請至內部 WCS 操作頁（需主管以上權限）"));}
        if r.path == "/api/jobs" || r.path.starts_with("/api/jobs/") {
            return Some(proxy(workflow::WCS, r));
        }
        if r.method == "GET" && r.path == "/api/workflow" {
            return Some(match http(workflow::WCS,"GET","/api/dashboard",Value::Null) {
                Ok(v)=>ok(v), Err(e)=>error(502,&e),
            });
        }
    }
    if r.method == "GET" && r.path == "/api/map" {
        return Some(ok(state.map_or_else(navigation::graph, |s| s.lock().unwrap().maps.graph())));
    }
    if r.method == "GET" && r.path == "/api/catalog" {
        return Some(ok(catalog::catalog()));
    }
    if r.method == "GET" && r.path == "/api/traces" {
        return Some(ok(
            json!({"traces":trace_store().lock().unwrap().iter().cloned().collect::<Vec<_>>()}),
        ));
    }
    if r.method == "GET" && r.path == "/" {
        return Some(Response {
            code: 200,
            body: UI
                .replace("<!-- APP-THEME -->", APP_THEME)
                .replace("<!-- APP-SHELL -->", &app_shell(role))
                .replace("<!-- PROJECT-NOTES -->", NOTES_UI)
                .replace("<!-- CURRENT-ARCHITECTURE -->", ARCHITECTURE_UI)
                .replace("<!-- FLEET-UI -->", FLEET_UI)
                .replace("<!-- MODEL-LIBRARY -->", MODEL_LIBRARY_UI)
                .replace("<!-- WORKFLOW-UI -->", WORKFLOW_UI)
                .replace("<!-- STATION-UI -->", STATION_UI)
                .replace(
                    "<!-- APP-SCRIPT -->",
                    &format!(
                        "{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
                        APP_SCRIPT, STATION_SCRIPT, FACTORY_MODELS, SHARED_3D_CATALOG_SCRIPT,
                        MODEL_LIBRARY_SCRIPT, CONSOLE_SCRIPT, FACTORY_SCRIPT, ROAD_SCRIPT, WORKFLOW_SCRIPT
                    ),
                )
                .replace("__ROLE__", role)
                .replace("__VEHICLE_ID__", vehicle_id())
                .replace("<!-- API-TRAFFIC -->", TRAFFIC_UI)
                .replace("<!-- API-TRAFFIC-SCRIPT -->", TRAFFIC_SCRIPT)
                .replace("<!-- API-CATALOG -->", CATALOG_UI)
                .into_bytes(),
            content_type: "text/html; charset=utf-8",
            extra_headers: vec![],
        });
    }
    if r.method == "GET" && r.path == "/traffic-guide" {
        return Some(Response {
            code: 200,
            body: include_str!("../web/traffic-guide.html")
                .replace("<!-- APP-THEME -->", APP_THEME)
                .replace("<!-- APP-SHELL -->", &app_shell(role))
                .into_bytes(),
            content_type: "text/html; charset=utf-8",
            extra_headers: vec![],
        });
    }
    if r.method == "GET" && r.path == "/health" {
        return Some(ok(
            json!({"ok":true,"role":role,"service_name":if role=="central"{"integration-service"}else{role},"vehicle_id":if role=="agv"{Some(vehicle_id())}else{None},"mode":"simulation","time":now()}),
        ));
    }
    if r.method == "GET" && r.path == "/api/snapshot" {
        // Only RCS aggregates fleet state and diagnostic traces. Other service
        // pages consume that snapshot instead of contacting vehicles directly.
        if role != "rcs" {
            return Some(match http(RCS, "GET", "/api/snapshot", Value::Null) {
                Ok(mut snapshot) => {
                    snapshot["role"] = json!(role);
                    // Central owns ingress diagnostics; RCS never queries central.
                    if let Some(items) = snapshot["traffic"].as_array_mut() {
                        items.extend(trace_store().lock().unwrap().iter().map(|t| json!(t)));
                        items.sort_by(|a,b| b["at"].as_u64().cmp(&a["at"].as_u64()));
                    }
                    ok(snapshot)
                }
                Err(e) => error(502, &e),
            });
        }
        let rcs = rcs_state_json(state.expect("RCS snapshot requires local state"));
        // UI refreshes read the observations maintained by the dispatch loop.
        let vehicles = {
            let state = state.unwrap().lock().unwrap();
            map_versions::map_sim::fleet(&state).unwrap_or_else(|| fleet_health::view(&state))
        };
        let current_id = if role == "agv" {
            vehicle_id()
        } else {
            "CT-SIM-01"
        };
        let vehicle = vehicles
            .iter()
            .find(|v| v["vehicle_id"] == current_id && v["online"] == true)
            .cloned();
        let vehicle_error = vehicles
            .iter()
            .find(|v| v["vehicle_id"] == current_id && v["online"] != true)
            .and_then(|v| v["error"].as_str())
            .map(str::to_owned);
        let mut traffic = vec![];
        traffic.extend(trace_store().lock().unwrap().iter().map(|trace| json!(trace)));
        for cfg in fleet_config::active_vehicles() {
            if let Ok(t) = http_vehicle(&cfg.vehicle_id, "GET", "/api/traces", Value::Null) {
                if let Some(items) = t["traces"].as_array() {
                    traffic.extend(items.iter().cloned())
                }
            }
        }
        traffic.sort_by(|a, b| b["at"].as_u64().cmp(&a["at"].as_u64()));
        return Some(ok(
            json!({"role":role,"rcs":rcs,"rcs_error":null,"vehicle":vehicle,"vehicle_error":vehicle_error,"vehicles":vehicles,"fleet_config":fleet_config::all_vehicles(),"traffic":traffic}),
        ));
    }
    None
}
#[derive(Deserialize)]
struct NewTask {
    request_id: String,
    #[serde(default = "default_kind")]
    kind: String,
    #[serde(default = "default_priority")]
    priority: String,
    #[serde(default)]
    job_id: Option<String>,
    from: String,
    to: String,
    #[serde(default)]
    requested_vehicle: Option<String>,
    #[serde(default)]
    allow_loaded: bool,
}
fn rcs_handler(s: &Shared<RcsState>, r: &Request) -> Response {
    if let Some(r) = common("rcs", r, Some(s)) {
        return r;
    }
    if r.method == "POST" && matches!(r.path.as_str(),
        "/api/sim/reconnect" | "/api/entry" | "/api/roads/recover" | "/api/sim/park" | "/api/sim/blocking-demo")
        && s.lock().unwrap().maps.custom_map_id().is_some()
    {
        return error(409, "此操作適用於預設模擬地圖；場域地圖模式請使用即時調度頁的操作。");
    }
    match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/api/state") => {
            ok(rcs_state_json(s))
        }
        ("GET", "/api/vehicles") => {
            if let Some(fleet) = map_versions::map_sim::fleet(&s.lock().unwrap()) {
                return ok(json!({"vehicles":fleet}));
            }
            let mut fleet=fleet_states();
            let state=s.lock().unwrap();
            for car in &mut fleet {
                let (code,message)=fleet_health::reason(&state,car);
                heartbeat::decorate(&state,car);
                car["dispatch_code"]=json!(code);
                car["dispatch_reason"]=json!(message);
                car["dispatch_eligible"]=json!(code=="READY");
            }
            ok(json!({"vehicles":fleet}))
        }
        ("GET", "/api/fleet/config") => ok(json!({
            "vehicles": fleet_config::all_vehicles(),
            "config_file": fleet_config::config_path().display().to_string(),
        })),
        ("POST", "/api/fleet/config") => {
            let cfg: fleet_config::FleetConfigFile = match serde_json::from_slice(&r.body) {
                Ok(v) => v,
                Err(e) => return error(400, &format!("車隊設定 JSON 格式錯誤：{e}")),
            };
            match fleet_config::save_config(cfg) {
                Ok(res) => ok(json!({"ok":true,"vehicles":res.vehicles,"requires_restart":res.requires_restart,"config_file":res.config_file,"message":res.message})),
                Err(e) => error(400, &e),
            }
        }
        ("GET", "/api/logs") => query_daily_logs(r),
        ("POST", "/api/maps/move") => map_versions::map_sim::external_move(s, r),
        ("GET" | "POST", "/api/maps/simulation") => map_versions::map_sim::rcs(s, r),
        (_, "/api/maps/operating" | "/api/maps/active-stations" | "/api/maps/versions" | "/api/maps/versions/rename" | "/api/maps/versions/delete" | "/api/maps/version" | "/api/maps/activate" | "/api/maps/stations" | "/api/maps/sim-spawns") => map_versions::handle(s, r),
        ("POST", "/api/sim/reconnect") => fleet_health::confirm(s,r),
        ("POST", "/api/job-lock") => workflow::vehicle_lock(s,r,false),
        ("POST", "/api/job-unlock") => workflow::vehicle_lock(s,r,true),
        ("POST", "/api/job-cancel") => workflow::cancel_barrier(s,r),
        ("POST", "/api/job-recover") => workflow::recovery::rcs(s,r),
        ("POST", "/api/job-continue-check") => workflow::continuation::rcs_check(s,r),
        ("POST", "/api/entry") => traffic::entry(s, r),
        ("GET" | "POST", "/api/charging/policy") => charging::policy(s,r),
        ("POST", "/api/roads/recover") => navigation::recover(s, r),
        ("POST", "/api/sim/park") => traffic::park(s, r),
        ("POST", "/api/sim/blocking-demo") => traffic::demo(s),
        ("POST", "/api/tasks") => {
            let n: NewTask = match parse(r) {
                Ok(n) => n,
                Err(e) => return e,
            };
            if !matches!(n.kind.as_str(), "TRANSPORT" | "MOVE") {
                return error(400, "任務類型僅接受 TRANSPORT 搬運或 MOVE 點到點移動");
            }
            if n.requested_vehicle
                .as_deref()
                .is_some_and(|id| vehicle_port(id).is_none())
            {
                return error(400, "未知的指定車號");
            }
            if n.request_id.is_empty()
                || n.request_id.len() > 100
                || node(&n.from).is_none()
                || node(&n.to).is_none()
                || n.from == n.to
            {
                return error(400, "請填有效請求編號，並選擇不同的起點與終點。");
            }
            let mut s = s.lock().unwrap();
            if s.maps.custom_map_id().is_some() {
                return error(409, "場域地圖模式請使用 /api/maps/move 提交搬運或移動任務。");
            }
            if n.allow_loaded && n.job_id.is_none() {
                return error(403,"僅限 WCS 已鎖定原車的載貨子任務");
            }
            if let Some(job)=n.job_id.as_deref() {
                if workflow::canceled(&s,job) {return error(409,"整張作業正在取消，拒絕新增子任務");}
                if r.source != "wcs" || n.kind != "MOVE" || !s.job_locks.iter().any(|l|
                    l.job_id == job && n.requested_vehicle.as_deref() == Some(&l.vehicle_id)) {
                    return error(409,"WCS 子任務必須使用該作業已鎖定的車輛");
                }
            }
            if let Some(t) = s.tasks.iter().find(|t| t.request_id == n.request_id) {
                if t.from != n.from || t.to != n.to || t.requested_vehicle != n.requested_vehicle || t.kind != n.kind || t.job_id != n.job_id || t.allow_loaded != n.allow_loaded {
                    return error(409, "相同請求編號已用於另一條路線。");
                };
                return ok(json!({"task":t,"duplicate":true}));
            }
            if s.storage_error.is_some() {
                return error(503, "任務儲存異常，暫停接單。");
            }
            if s.tasks.len() >= 10000 {
                return error(409, "模擬任務已達 10000 筆上限。");
            }
            let ts = now();
            let prio = if n.priority.eq_ignore_ascii_case("URGENT") {
                "URGENT".into()
            } else {
                "NORMAL".into()
            };
            let actor = security::actor_label(r).or_else(|| Some("本機操作".into()));
            let t = Task {
                charge_move: false,
                kind: n.kind,
                priority: prio,
                job_id: n.job_id,
                allow_loaded: n.allow_loaded,
                parent_task: None,
                id: format!("CT-{ts}-{}", s.tasks.len() + 1),
                request_id: n.request_id,
                from: n.from,
                to: n.to,
                status: "QUEUED".into(),
                progress: 0,
                phase: "等待派車".into(),
                created_at: ts,
                updated_at: ts,
                note: String::new(),
                dispatch_issue: None,
                execution_fault: None,
                last_seq: 0,
                assigned_vehicle: None,
                requested_vehicle: n.requested_vehicle,
                wait_reason: None,
                wait_since: None,
                timing: TaskTiming::default(),
                routes: vec![],
                created_by: actor.clone(),
                canceled_by: None,
            };
            s.tasks.push(t.clone());
            log_event(&mut s, &t.id, &format!("介接服務已建立任務（操作人：{}），進入 RCS 佇列", actor.as_deref().unwrap_or("本機操作")));
            save(&mut s);
            if s.storage_error.is_some() {
                return error(503, "任務儲存失敗；請用相同請求編號重試，勿另建任務。");
            }
            response(201, json!({"task":t,"duplicate":false}))
        }
        ("POST", "/api/dispatch") => {
            let v: Value = match parse(r) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let Some(enabled) = v["enabled"].as_bool() else {
                return error(400, "enabled 必須是布林值");
            };
            let mut s = s.lock().unwrap();
            s.auto_dispatch = enabled;
            log_event(
                &mut s,
                "SYSTEM",
                if enabled {
                    "開啟自動派車"
                } else {
                    "暫停新任務派發；執行中的任務繼續"
                },
            );
            save(&mut s);
            ok(json!({"auto_dispatch":enabled}))
        }
        ("POST", "/api/heartbeat") => heartbeat::receive(s, r),
        ("POST", "/api/events") => {
            let c: Callback = match parse(r) {
                Ok(v) => v,
                Err(e) => return e,
            };
            if !matches!(c.status.as_str(), "RUNNING" | "COMPLETED" | "CANCELED" | "FAULTED")
                || c.progress > 100
                || (c.status == "FAULTED") != c.fault.is_some()
            {
                return error(400, "無效的回報狀態");
            }
            let mut s = s.lock().unwrap();
            if s.maps.custom_map_id().is_some() {
                if let Some(t) = s.tasks.iter().find(|t| t.id == c.task_id || t.request_id == c.task_id) {
                    return ok(json!({
                        "ok": true,
                        "task_id": t.id,
                        "vehicle_id": c.vehicle_id,
                        "status": c.status,
                        "progress": c.progress,
                        "phase": c.phase
                    }));
                }
                return ok(json!({
                    "ok": true,
                    "vehicle_id": c.vehicle_id,
                    "status": c.status,
                    "progress": c.progress,
                    "phase": c.phase
                }));
            }
            let Some(i) = s.tasks.iter().position(|t| t.id == c.task_id) else {
                return error(404, "找不到任務");
            };
            if s.tasks[i].assigned_vehicle.as_deref() != Some(c.vehicle_id.as_str()) {
                return error(409, "回報車號與任務指派車號不符");
            }
            if c.status == "FAULTED" {
                return vehicle_fault::receive(&mut s, i, &c);
            }
            if terminal(&s.tasks[i].status) || c.seq <= s.tasks[i].last_seq {
                return ok(json!({"ok":true,"ignored":true}));
            }
            let changed = s.tasks[i].phase != c.phase || s.tasks[i].status != c.status;
            let t = &mut s.tasks[i];
            t.last_seq = c.seq;
            t.status = c.status.clone();
            t.progress = c.progress;
            t.phase = c.phase.clone();
            t.updated_at = now();
            t.timing.accepted_at.get_or_insert(t.updated_at);
            t.timing.first_progress_at.get_or_insert(t.updated_at);
            if c.status == "COMPLETED" {
                t.timing.completed_at = Some(t.updated_at);
            }
            if c.status == "CANCELED" {
                t.timing.canceled_at = Some(t.updated_at);
            }
            if terminal(&c.status) {
                s.tasks[i].wait_reason = None;
                s.tasks[i].wait_since = None;
                // Retain the lease until fresh telemetry confirms the final position.
                // Otherwise a stale position snapshot could briefly admit another car.
            }
            if changed {
                log_event(
                    &mut s,
                    &c.task_id,
                    &format!("{} 回報：{}", c.vehicle_id, c.phase),
                );
            }
            save(&mut s);
            if s.storage_error.is_some() {
                return error(503, "回報已接收，但儲存失敗");
            };
            ok(json!({"ok":true}))
        }
        _ if r.method == "POST" && r.path.starts_with("/api/cancel/") => {
            let id = r.path.trim_start_matches("/api/cancel/");
            let cancel_actor = security::actor_label(r).or_else(|| Some("本機操作".into()));
            if is_map_task_id(id) {
                let resp = map_versions::map_sim::cancel_task(s, id);
                if resp.code < 400 {
                    let mut st = s.lock().unwrap();
                    if let Some(t) = st.tasks.iter_mut().find(|tk| tk.id == id) {
                        t.canceled_by = cancel_actor;
                        save(&mut st);
                    }
                }
                return resp;
            }
            let assigned_port;
            {
                let mut s = s.lock().unwrap();
                let Some(i) = s.tasks.iter().position(|t| t.id == id) else {
                    return error(404, "找不到任務");
                };
                s.tasks[i].canceled_by = cancel_actor.clone();
                let cancel_uncertain=s.tasks[i].status=="INTERRUPTED"
                    && s.tasks[i].job_id.as_deref().is_some_and(|job|workflow::canceled(&s,job));
                if terminal(&s.tasks[i].status) && !cancel_uncertain {
                    return error(409, "任務已結束");
                };
                if s.tasks[i].status == "QUEUED" {
                    s.tasks[i].status = "CANCELED".into();
                    s.tasks[i].phase = "已取消排隊".into();
                    s.tasks[i].updated_at = now();
                    s.tasks[i].timing.canceled_at = Some(s.tasks[i].updated_at);
                    log_event(&mut s, id, "取消佇列中的任務");
                    save(&mut s);
                    return ok(json!({"ok":true}));
                }
                if s.tasks[i].status == "DISPATCHING" {
                    return error(409, "正在交付車端，請稍後再取消");
                }
                assigned_port = match s.tasks[i]
                    .assigned_vehicle
                    .as_deref()
                    .and_then(vehicle_port)
                {
                    Some(p) => p,
                    None => return error(409, "此任務沒有可確認的指派車輛"),
                };
            }
            match http(
                assigned_port,
                "POST",
                &format!("/api/cancel/{id}"),
                json!({}),
            ) {
                Ok(v) => ok(v),
                Err(e) => error(502, &format!("尚未確認車端取消：{e}")),
            }
        }
        _ => error(404, "找不到 API"),
    }
}
fn vehicle_json(v: &Vehicle) -> Value {
    json!({"role":"agv","vehicle_id":vehicle_id(),"port":vehicle_port(vehicle_id()),"online":true,"mode":"SIMULATION","boot_id":fleet_health::boot_id(),"telemetry_version":heartbeat::VERSION,"readiness":v.readiness,"charging":v.charging,"x":v.x,"y":v.y,"battery":v.energy.whole_percent(),"battery_percent":v.energy.percent(),"distance_traveled":v.energy.distance(),"display_name":v.display_name,"model":v.model,"paused":v.paused,"active":v.active.as_ref().map(|a|&a.mission),"phase":v.phase,"progress":v.progress,"last_task":v.last_task,"execution_fault":v.execution_fault,"pending_callbacks":v.pending.len(),"sample_at":now(),"callback_error":v.callback_error,"waiting_for":v.waiting_for,"station":traffic::location(&json!({"x":v.x,"y":v.y})),"current_node":navigation::at(v.x,v.y),"route_path":v.route_path,"route_token":v.route_token,"road_edge":v.road_edge})
}
fn agv_handler(s: &Shared<Vehicle>, r: &Request) -> Response {
    if r.method == "GET" && r.path == "/api/snapshot" {
        let mut vehicle = vehicle_json(&s.lock().unwrap());
        let mut rcs_view = Value::Null;
        if let Some(sim) = map_versions::map_sim::vehicle_live_sample() {
            vehicle["x"] = sim["x"].clone();
            vehicle["y"] = sim["y"].clone();
            vehicle["current_node"] = sim["current_node"].clone();
            vehicle["battery"] = sim["battery"].clone();
            vehicle["battery_percent"] = sim["battery_percent"].clone();
            vehicle["loaded"] = sim["loaded"].clone();
            vehicle["phase"] = sim["phase"].clone();
            vehicle["progress"] = sim["progress"].clone();
            vehicle["charging"] = sim["charging"].clone();
            if sim["status"].as_str() == Some("MOVING") {
                vehicle["active"] = json!({
                    "task_id": sim["id"],
                    "phase": sim["phase"],
                    "progress": sim["progress"],
                    "path": sim["path"],
                });
            } else {
                vehicle["active"] = Value::Null;
            }
            if let Ok(map_graph) = http(RCS, "GET", "/api/map", Value::Null) {
                rcs_view = json!({
                    "role": "rcs",
                    "tasks": [],
                    "events": [],
                    "auto_dispatch": true,
                    "roads": { "graph": map_graph, "reservations": [] },
                    "stations": { "stations": [] },
                });
            }
        }
        return ok(json!({"role":"agv","rcs":rcs_view,"rcs_error":null,
            "vehicle":vehicle,"vehicle_error":null,"vehicles":[vehicle],
            "traffic":trace_store().lock().unwrap().iter().cloned().collect::<Vec<_>>()}));
    }
    if let Some(r) = common("agv", r, None) {
        return r;
    }
    match (r.method.as_str(), r.path.as_str()) {
        ("GET" | "POST", "/api/sim/map" | "/api/sim/ebd") => map_versions::map_sim::vehicle(r),
        ("GET", "/api/state") => ok(vehicle_json(&s.lock().unwrap())),
        ("POST", "/api/sim/fault") => vehicle_fault::simulate(s, r),
        ("POST", "/api/sim/readiness") => readiness::simulate(s,r),
        ("POST", "/api/sim/charge") => charging::start(s,r),
        ("POST", "/api/sim/profile") => {
            let mut profile: VehicleProfile = match parse(r) {
                Ok(profile) => profile,
                Err(e) => return e,
            };
            if profile.battery > 100 {
                return error(400, "電量必須是 0 至 100 的整數");
            }
            profile.display_name = profile.display_name.trim().into();
            profile.model = profile.model.trim().into();
            if [&profile.display_name, &profile.model].into_iter().any(|value| {
                value.is_empty() || value.chars().count() > 40 || value.chars().any(char::is_control)
            }) {
                return error(400, "車輛名稱與型號須為 1 至 40 個可顯示字元");
            }
            let mut vehicle = s.lock().unwrap();
            vehicle.energy.set_percent(profile.battery);
            vehicle.display_name = profile.display_name;
            vehicle.model = profile.model;
            ok(vehicle_json(&vehicle))
        }
        ("POST", "/api/sim/position") => {
            if r.source != "rcs" {
                return error(403, "模擬位置只能由 RCS 設定");
            }
            let p: Value = match parse(r) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let Some((x, y)) = p["node"].as_str().and_then(node) else {
                return error(400, "未知點位");
            };
            let mut v = s.lock().unwrap();
            if v.execution_fault.is_some() {
                return error(409, "請先在車端清除故障，再由 RCS 核對位置");
            }
            if v.active.is_some() || v.charging.is_some() || !v.pending.is_empty() {
                return error(409, "車輛有任務或回報尚未送完");
            }
            v.route_path.clear();
            v.route_token = None;
            v.road_edge = None;
            v.x = x;
            v.y = y;
            v.waiting_for = None;
            v.progress = 0;
            v.phase = "模擬設定位置，待命中".into();
            ok(vehicle_json(&v))
        }
        ("POST", "/api/missions") => {
            let expected_boot = serde_json::from_slice::<Value>(&r.body).ok()
                .and_then(|v|v["expected_boot_id"].as_str().map(str::to_owned));
            let m: Mission = match parse(r) {
                Ok(m) => m,
                Err(_) => return dispatch::rejected(400, None, "INVALID_MISSION", "任務格式無效"),
            };
            let reject = |status, code, message| dispatch::rejected(status, Some(&m.task_id), code, message);
            if expected_boot.as_deref().is_some_and(|boot|boot!=fleet_health::boot_id()){
                return reject(409, "VEHICLE_RESTARTED", "車端已重啟，請先由 RCS 核對");
            }
            if !matches!(m.kind.as_str(), "TRANSPORT" | "MOVE" | "YIELD") {
                return reject(400, "INVALID_MISSION", "未知任務類型");
            }
            if m.allow_loaded && (r.source!="rcs" || m.kind!="MOVE") {
                return reject(400,"INVALID_MISSION","載貨子任務須由 RCS 交付");
            }
            if (m.charge_move||m.min_battery.is_some()) && (r.source!="rcs" || m.min_battery.is_some_and(|b|b>100)) {
                return reject(400,"INVALID_MISSION","充電任務與電量門檻僅接受 RCS");
            }
            if m.kind == "YIELD"
                && (m.parent_task.is_none() || !PARKING_NODES.contains(&m.to.as_str()))
            {
                return reject(400, "INVALID_MISSION", "讓位任務需有原任務編號及可用避讓／空閒點");
            }
            if m.vehicle_id != vehicle_id() {
                return reject(409, "VEHICLE_MISMATCH", "任務指定車號與此車端不符");
            }
            if node(&m.from).is_none()
                || node(&m.to).is_none()
                || m.from == m.to
                || m.task_id.is_empty()
            {
                return reject(400, "INVALID_MISSION", "無效的模擬任務");
            };
            let mut v = s.lock().unwrap();
            if v.seen.contains(&m.task_id) {
                return ok(json!({"accepted":true,"duplicate":true,"vehicle_id":vehicle_id(),"task_id":m.task_id}));
            }
            if v.execution_fault.is_some() { return reject(409, "VEHICLE_FAULTED", "車端故障尚未清除"); }
            if v.charging.is_some(){return reject(409,"VEHICLE_BUSY","車端正在充電");}
            if let Some((code, message))=readiness::vehicle_block(&v,m.allow_loaded,m.min_battery.unwrap_or(readiness::MIN_BATTERY)) {
                return reject(409,code,message);
            }
            if v.active.is_some() { return reject(409, "VEHICLE_BUSY", "車輛正在執行任務"); }
            if v.paused { return reject(409, "VEHICLE_PAUSED", "車輛已暫停"); }
            if !v.pending.is_empty() { return reject(409, "CALLBACK_PENDING", "車輛尚有回報待送"); }
            let task_id = m.task_id.clone();
            v.seen.push_back(m.task_id.clone());
            while v.seen.len() > 1000 {
                v.seen.pop_front();
            }
            v.waiting_for = None;
            v.route_path.clear();
            v.route_token = None;
            let moving = m.kind == "MOVE";
            v.active = Some(Active {
                mission: m,
                ticks: 0,
                seq: 0,
                motion: None,
            });
            v.progress = 0;
            v.phase = if moving { "已接單，準備前往移動起點" } else { "已接單，準備前往取料點" }.into();
            ok(json!({"accepted":true,"vehicle_id":vehicle_id(),"task_id":task_id}))
        }
        ("POST", "/api/control") => {
            let p: Value = match parse(r) {
                Ok(p) => p,
                Err(e) => return e,
            };
            let Some(paused) = p["paused"].as_bool() else {
                return error(400, "paused 必須是布林值");
            };
            let mut v = s.lock().unwrap();
            v.paused = paused;
            ok(vehicle_json(&v))
        }
        _ if r.method == "POST" && r.path.starts_with("/api/cancel/") => {
            let id = r.path.trim_start_matches("/api/cancel/");
            let mut v = s.lock().unwrap();
            let Some(a) = v.active.as_ref() else {
                return error(409, "車輛沒有執行中的任務");
            };
            if a.mission.task_id != id {
                return error(409, "車輛正在執行另一張任務");
            };
            let c = Callback {
                task_id: id.into(),
                seq: a.seq + 1,
                status: "CANCELED".into(),
                progress: v.progress,
                phase: "模擬走行已取消".into(),
                vehicle_id: vehicle_id().into(),
                boot_id: None,
                fault: None,
            };
            v.last_task = Some(c.clone());
            v.pending.push_back(c);
            v.active = None;
            v.waiting_for = None;
            v.phase = "已取消，等待下一張任務".into();
            ok(json!({"ok":true}))
        }
        _ => error(404, "找不到 API"),
    }
}
pub(crate) fn is_map_task_id(id: &str) -> bool {
    id.starts_with("EXT-")
        || id.starts_with("RCS-")
        || id.starts_with("YLD-")
        || (id.starts_with("CHG-") && id.len() == 12)
        || id.starts_with("MAP-")
        || id.starts_with("EBD-")
}

fn operating_custom_map() -> Option<u64> {
    let status = http(RCS, "GET", "/api/maps/operating", Value::Null).ok()?;
    (status["custom_map"] == true || status["ebd"] == true).then(|| status["active"].as_u64()).flatten()
}

fn integration_handler(r: &Request) -> Response {
    if r.method == "GET" && r.path == "/api/logs" {
        let target = if r.query.is_empty() {
            "/api/logs".to_owned()
        } else {
            format!("/api/logs?{}", r.query)
        };
        return match http(RCS, "GET", &target, Value::Null) {
            Ok(v) => ok(v),
            Err(e) => error(502, &e),
        };
    }
    if r.method == "GET" && matches!(r.path.as_str(), "/api/map" | "/api/maps/operating" | "/api/maps/active-stations"
        | "/api/maps/simulation" | "/api/maps/sample-preview" | "/api/maps/ebd-preview")
        || r.method == "POST" && r.path == "/api/maps/move"
    {
        return proxy(RCS, r);
    }
    if let Some(result)=protocol::integration(r) {return result;}
    if let Some(r) = common("central", r, None) {
        return r;
    }
    match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/api/state") | ("POST", "/api/tasks") => proxy(RCS, r),
        ("GET", "/api/vehicles") => proxy(RCS, r),
        ("GET", "/api/fleet/config") => proxy(RCS, r),
        ("POST", "/api/fleet/config") => error(403, "車隊設定僅限內部 RCS 操作頁修改。"),
        ("GET", "/api/vehicle") => match http(RCS, "GET", "/api/vehicles", Value::Null) {
            Ok(v) => match v["vehicles"].as_array().and_then(|fleet| {
                fleet.iter().find(|vehicle| vehicle["vehicle_id"] == "CT-SIM-01")
            }) {
                Some(vehicle) if vehicle["online"] == true => ok(vehicle.clone()),
                Some(vehicle) => error(502, vehicle["error"].as_str().unwrap_or("AGV offline")),
                None => error(502, "RCS returned no CT-SIM-01 state"),
            },
            Err(e) => error(502, &e),
        },
        _ if r.method == "POST" && r.path.starts_with("/api/cancel/") => proxy(RCS, r),
        _ => error(404, "找不到 API"),
    }
}
fn dispatch_loop(s: Shared<RcsState>) {
    thread::spawn(move || loop {
        thread::sleep(Duration::from_millis(500));
        let fleet = fleet_states();
        let check_general={let state=s.lock().unwrap(); state.maps.custom_map_id().is_none() && charging::needs_demand_check(&state,&fleet)};
        let general=check_general&&charging::demand_clear();
        let map_sync = {
            let mut state = s.lock().unwrap();
            let active_map = state.maps.active_custom_map_clone();
            if active_map.is_none() {
                fleet_health::observe(&mut state, &fleet);
            }
            active_map
        };
        if let Some(version) = map_sync {
            map_versions::map_sim::tick_map(&s, &version);
            continue;
        }
        let starts={
            let mut state = s.lock().unwrap();
            if state.maps.custom_map_id().is_some() { continue; }
            navigation::release_arrived(&mut state);
            yielding::cancel_orphaned(&mut state);
            let completed: Vec<String> = state
                .traffic
                .leases
                .iter()
                .filter(|l| {
                    state.tasks.iter().any(|t| {
                        t.id == l.task_id
                            && matches!(t.status.as_str(), "COMPLETED" | "CANCELED" | "FAILED")
                            && state.traffic.observations.iter().any(|v| {
                                v["vehicle_id"] == l.vehicle_id
                                    && v["online"] == true
                                    && heartbeat::ready(&state,v)
                                    && v["active"].is_null()
                                    && v["pending_callbacks"] == 0
                                    && v["sample_at"].as_u64().unwrap_or(0) >= t.updated_at
                            })
                    })
                })
                .map(|l| l.task_id.clone())
                .collect();
            if !completed.is_empty() {
                state
                    .traffic
                    .leases
                    .retain(|l| !completed.contains(&l.task_id));
                save(&mut state);
            }
            charging::plan(&mut state,&fleet,general)
        };
        for (port,command) in starts {
            let _=http(port,"POST","/api/sim/charge",command);
        }
        let mut available: Vec<Value> = fleet
            .into_iter()
            .filter(|v| {
                v["online"] == true
                    && v["active"].is_null()
                    && v["paused"] == false
                    && v["pending_callbacks"].as_u64() == Some(0)
            })
            .collect();
        loop {
            let assignment = {
                let mut state = s.lock().unwrap();
                if !state.auto_dispatch || state.storage_error.is_some() || state.maps.custom_map_id().is_some() {
                    break;
                }
                available.retain(|v| {
                    fleet_health::movement_ready(&state,v) && !state
                        .roads
                        .leases
                        .iter()
                        .any(|l| Some(l.vehicle_id.as_str()) == v["vehicle_id"].as_str())
                        && !state.traffic.leases.iter().any(|l| {
                            Some(l.vehicle_id.as_str()) == v["vehicle_id"].as_str()
                                && l.stage!="charger"
                                && !state.tasks.iter().any(|t| {
                                    t.id == l.task_id && t.kind == "YIELD" && t.status == "QUEUED"
                                })
                        })
                        && !state.tasks.iter().any(|t| {
                            matches!(t.status.as_str(), "RUNNING" | "DISPATCHING")
                                && t.assigned_vehicle.as_deref() == v["vehicle_id"].as_str()
                        })
                });
                if available.is_empty() {
                    break;
                }
                let Some(i) = state
                    .tasks
                    .iter()
                    .position(|t| {
                        t.status == "QUEUED"
                            && t.kind == "YIELD"
                            && available
                                .iter()
                                .any(|v| workflow::eligible(&state,t,v))
                    })
                    .or_else(|| {
                        state
                            .tasks
                            .iter()
                            .position(|t| t.status == "QUEUED" && t.kind != "YIELD"
                                && available.iter().any(|v| workflow::eligible(&state,t,v)))
                    })
                else {
                    break;
                };
                let eligible_positions: Vec<String> = available.iter()
                    .filter(|v| workflow::eligible(&state,&state.tasks[i],v))
                    .filter_map(|v|v["vehicle_id"].as_str().map(str::to_owned)).collect();
                available.retain(|v| v["vehicle_id"].as_str().is_some_and(|id|eligible_positions.iter().any(|x|x==id)));
                if let Some(id) = state.tasks[i].requested_vehicle.as_deref() {
                    if let Some(pos) = available.iter().position(|v| v["vehicle_id"] == id) {
                        available.swap(0, pos);
                    } else {
                        break;
                    }
                }
                let pickup = node(&state.tasks[i].from).unwrap();
                let distance = |v: &Value| {
                    let x = v["x"].as_f64().unwrap_or(0.);
                    let y = v["y"].as_f64().unwrap_or(0.);
                    (x - pickup.0).powi(2) + (y - pickup.1).powi(2)
                };
                if state.tasks[i].requested_vehicle.is_none() {
                    available.sort_by(|a, b| {
                        distance(a)
                            .partial_cmp(&distance(b))
                            .unwrap_or(std::cmp::Ordering::Equal)
                            .then_with(|| a["vehicle_id"].as_str().cmp(&b["vehicle_id"].as_str()))
                    });
                }
                let car = available.remove(0);
                let expected_boot=car["boot_id"].as_str().map(str::to_owned);
                let id = car["vehicle_id"].as_str().unwrap().to_string();
                let port = vehicle_port(&id).unwrap();
                let t = &mut state.tasks[i];
                t.assigned_vehicle = Some(id.clone());
                t.status = "DISPATCHING".into();
                t.phase = format!("正在交付 {id}");
                t.updated_at = now();
                t.timing.dispatched_at = Some(t.updated_at);
                let t = t.clone();
                log_event(
                    &mut state,
                    &t.id,
                    &format!(
                        "RCS 選擇最近空閒車 {id}（示意距離 {:.1}），交付車端",
                        distance(&car).sqrt()
                    ),
                );
                save(&mut state);
                if state.storage_error.is_some() {
                    break;
                }
                let minimum=if t.charge_move||t.job_id.is_some(){0}else{state.charging.policy.forced_below};
                (t, id, port, expected_boot,minimum)
            };
            let (task, id, port, expected_boot,minimum) = assignment;
            let result = http_response(
                port,
                "POST",
                "/api/missions",
                json!({"task_id":task.id,"vehicle_id":id,"from":task.from,"to":task.to,"kind":task.kind,"parent_task":task.parent_task,
                    "expected_boot_id":expected_boot,"allow_loaded":task.allow_loaded,"charge_move":task.charge_move,"min_battery":minimum}),
            );
            let mut state = s.lock().unwrap();
            dispatch::record(&mut state, &task.id, &id, result);
        }
    });
}
fn vehicle_loop(s: Shared<Vehicle>) {
    thread::spawn(move || loop {
        thread::sleep(Duration::from_millis(500));
        if let Some(ev) = map_versions::map_sim::poll_vehicle_milestone() {
            let _ = http(RCS, "POST", "/api/events", ev);
        }
        let entry_request = {
            let v = s.lock().unwrap();
            v.active
                .as_ref()
                .filter(|a| {
                    !v.paused
                        && a.motion.is_none()
                        && (a.ticks == 0 || (a.ticks == 12 && a.mission.kind != "YIELD"))
                })
                .map(|a| (a.mission.task_id.clone(), a.ticks, a.mission.kind.clone()))
        };
        let mut admission = true;
        if let Some((id, ticks, kind)) = entry_request {
            let result = http(
                RCS,
                "POST",
                "/api/entry",
                json!({"task_id":id,"vehicle_id":vehicle_id(),"stage":if kind=="YIELD" {"move"}else if ticks==0 {"pickup"}else{"destination"}}),
            );
            let mut v = s.lock().unwrap();
            if v.active
                .as_ref()
                .is_some_and(|a| a.mission.task_id == id && a.ticks == ticks)
            {
                match result {
                    Ok(value) if value["granted"] == true => {
                        let path: Vec<String> = value["path"]
                            .as_array()
                            .map(|p| {
                                p.iter()
                                    .filter_map(|n| n.as_str().map(str::to_owned))
                                    .collect()
                            })
                            .unwrap_or_default();
                        if path.first().and_then(|id| navigation::xy(id)) != Some((v.x, v.y)) {
                            admission = false;
                            v.waiting_for = Some("路徑起點不符，等待確認".into());
                        } else if let Some(motion) = navigation::Motion::new(path.clone()) {
                            v.active.as_mut().unwrap().motion = Some(motion);
                            v.route_path = path;
                            v.route_token = value["route_token"].as_str().map(str::to_owned);
                            v.waiting_for = None;
                        } else {
                            admission = false;
                            v.waiting_for = Some("收到無效路徑，保持原位".into());
                        }
                    }
                    other => {
                        admission = false;
                        let reason = match other {
                            Ok(value) => value["reason"]
                                .as_str()
                                .unwrap_or("等待進站許可")
                                .to_string(),
                            Err(e) => format!("等待 RCS 進站許可：{e}"),
                        };
                        v.phase = reason.clone();
                        v.waiting_for = Some(reason);
                    }
                }
            } else {
                admission = false;
            }
        }
        let pending = {
            let mut v = s.lock().unwrap();
            charging::step(&mut v);
            if !v.paused && admission {
                navigation::advance(&mut v);
            }
            v.pending.front().cloned()
        };
        if let Some(c) = pending {
            let result = http(
                RCS,
                "POST",
                "/api/events",
                serde_json::to_value(&c).unwrap(),
            );
            let mut v = s.lock().unwrap();
            match result {
                Ok(_) => {
                    v.pending.pop_front();
                    v.callback_error = None
                }
                Err(e) => v.callback_error = Some(e),
            }
        }
    });
}

fn serve(
    role: String,
    port: u16,
    rcs: Shared<RcsState>,
    agv: Shared<Vehicle>,
) -> Result<(), String> {
    let address = deployment::listen(port);
    let listener = TcpListener::bind(address).map_err(|e| format!("Cannot bind {address}: {e}"))?;
    println!("{role} ready: http://{address} (SIMULATION ONLY)");
    for stream in listener.incoming() {
        let Ok(mut s) = stream else { continue };
        let role = role.clone();
        let rcs = rcs.clone();
        let agv = agv.clone();
        thread::spawn(move || {
            let started = Instant::now();
            let request = read_request(&mut s);
            let received = now();
            let mut r = match &request {
                Ok(r) => security::handle(r)
                    .or_else(|| security::check_request(r))
                    .or_else(|| theme_asset(r))
                    .unwrap_or_else(|| match role.as_str() {
                        "central" => integration_handler(&r),
                        "rcs" => rcs_handler(&rcs, &r),
                        "wcs"|"ecs" => workflow::handler(&role,&r),
                        _ => agv_handler(&agv, &r),
                    }),
                Err(e) => error(400, e),
            };
            if r.content_type.starts_with("text/html")
                && request.as_ref().is_ok_and(|req| matches!(req.path.as_str(), "/" | "/v1" | "/v1-review" | "/customer-api" | "/map-management" | "/traffic-guide"))
            {
                r.body = deployment::page(&String::from_utf8_lossy(&r.body)).into_bytes();
            }
            let response_ready_at = now();
            let _ = s.set_write_timeout(Some(Duration::from_secs(3)));
            let mut extra_headers = String::new();
            for h in &r.extra_headers {
                extra_headers.push_str(h);
                extra_headers.push_str("\r\n");
            }
            let written=write!(s,"HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n{}\r\n",r.code,if r.code<400{"OK"}else{"Error"},r.content_type,r.body.len(),extra_headers).and_then(|_|s.write_all(&r.body));
            let responded_at = written.as_ref().ok().map(|_| now());
            if let Ok(req) = request {
                record_trace(
                    &role,
                    port,
                    &req,
                    &r,
                    received,
                    response_ready_at,
                    responded_at,
                    started.elapsed().as_secs_f64() * 1000.,
                    written.err().map(|e| e.to_string()),
                );
            }
        });
    }
    Ok(())
}
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(pw) = args
        .windows(2)
        .find(|w| w[0] == "--reset-admin")
        .map(|w| w[1].as_str())
    {
        match security::reset_admin_password(pw) {
            Ok(msg) => {
                println!("{msg}");
                std::process::exit(0);
            }
            Err(err) => {
                eprintln!("重設失敗：{err}");
                std::process::exit(1);
            }
        }
    }
    let role = args
        .windows(2)
        .find(|w| w[0] == "--role")
        .map(|w| w[1].as_str())
        .unwrap_or("");
    if !matches!(role, "central" | "rcs" | "agv" | "wcs" | "ecs") {
        eprintln!("Usage: rust-rcs-lab --role central|rcs|agv|wcs|ecs");
        std::process::exit(2)
    }
    let id = args
        .windows(2)
        .find(|w| w[0] == "--vehicle-id")
        .map(|w| w[1].as_str())
        .unwrap_or("CT-SIM-01");
    fleet_config::ensure_config_file();
    if role == "agv" && vehicle_port(id).is_none() {
        eprintln!("Unknown vehicle id: {id}");
        std::process::exit(2)
    }
    if let Err(error) = deployment::configure() {
        eprintln!("{error}");
        std::process::exit(2);
    }
    if let Err(error) = security::configure() {
        eprintln!("{error}");
        std::process::exit(2);
    }
    let _ = VEHICLE_ID.set(id.into());
    let _ = ROLE.set(if role == "agv" {
        id.into()
    } else {
        role.into()
    });
    if let Err(e)=protocol::start(role) {eprintln!("{e}");std::process::exit(1);}
    if let Err(e)=workflow::start(role) {eprintln!("{e}");std::process::exit(1);}
    let state = if role == "rcs" {
        if let Err(message) = heartbeat::configure() {
            eprintln!("{message}");
            std::process::exit(2);
        }
        match load() {
            Ok(s) => s,
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1)
            }
        }
    } else {
        RcsState::default()
    };
    let rcs = Arc::new(Mutex::new(state));
    let mut vehicle=Vehicle::default();
    if role=="agv" {
        match readiness::load() {
            Ok(fields)=>vehicle.readiness=fields,
            Err(error)=>{eprintln!("AGV readiness unavailable: {error}");std::process::exit(1);}
        }
    }
    let agv = Arc::new(Mutex::new(vehicle));
    if role == "rcs" {
        dispatch_loop(rcs.clone());
    }
    if role == "agv" {
        vehicle_loop(agv.clone());
        heartbeat::send_loop(agv.clone());
    }
    let port = match role {
        "central" => INTEGRATION,
        "rcs" => RCS,
        "wcs" => workflow::WCS,
        "ecs" => workflow::ECS,
        _ => vehicle_port(vehicle_id()).unwrap(),
    };
    if let Err(e) = serve(role.into(), port, rcs, agv) {
        eprintln!("{e}");
        std::process::exit(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn req(method: &str, path: &str, body: Value) -> Request {
        Request {
            method: method.into(),
            path: path.into(),
            body: serde_json::to_vec(&body).unwrap(),
            source: "test".into(),
            query: String::new(),
            headers: Default::default(),
        }
    }
    #[test]
    fn duplicate_mission_never_restarts() {
        let v = Arc::new(Mutex::new(Vehicle::default()));
        let r = req(
            "POST",
            "/api/missions",
            json!({"task_id":"T1","from":"A","to":"B"}),
        );
        assert_eq!(agv_handler(&v, &r).code, 200);
        let mut s = v.lock().unwrap();
        s.active.as_mut().unwrap().ticks = 7;
        drop(s);
        assert_eq!(agv_handler(&v, &r).code, 200);
        assert_eq!(v.lock().unwrap().active.as_ref().unwrap().ticks, 7);
    }
    #[test]
    fn busy_vehicle_rejects_second_task() {
        let v = Arc::new(Mutex::new(Vehicle::default()));
        for (id, code) in [("T1", 200), ("T2", 409)] {
            assert_eq!(
                agv_handler(
                    &v,
                    &req(
                        "POST",
                        "/api/missions",
                        json!({"task_id":id,"from":"A","to":"B"})
                    )
                )
                .code,
                code
            );
        }
    }
    #[test]
    fn wrong_cancel_does_not_stop_other_mission() {
        let v = Arc::new(Mutex::new(Vehicle::default()));
        agv_handler(
            &v,
            &req(
                "POST",
                "/api/missions",
                json!({"task_id":"T1","from":"A","to":"B"}),
            ),
        );
        assert_eq!(
            agv_handler(&v, &req("POST", "/api/cancel/T2", json!({}))).code,
            409
        );
        assert!(v.lock().unwrap().active.is_some());
    }
    #[test]
    fn cancel_produces_terminal_callback() {
        let v = Arc::new(Mutex::new(Vehicle::default()));
        agv_handler(
            &v,
            &req(
                "POST",
                "/api/missions",
                json!({"task_id":"T1","from":"A","to":"B"}),
            ),
        );
        assert_eq!(
            agv_handler(&v, &req("POST", "/api/cancel/T1", json!({}))).code,
            200
        );
        let s = v.lock().unwrap();
        assert!(s.active.is_none());
        assert_eq!(s.pending.front().unwrap().status, "CANCELED");
    }
}
