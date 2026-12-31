//! Versioned upstream contract. WCS owns plans and durable event delivery;
//! integration authenticates clients; RCS/ECS retain their existing boundaries.
use super::*;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use uuid::Uuid;
mod review;
pub use review::{attention_items, has_pending_attention};

static STATE: OnceLock<Shared<Store>> = OnceLock::new();
fn uid() -> String {
    Uuid::new_v4().to_string()
}
fn iso(t: u64) -> String {
    chrono::DateTime::from_timestamp_millis(t as i64)
        .unwrap()
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}
fn file(name: &str) -> PathBuf {
    db_path().with_file_name(name)
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Client {
    client_id: String,
    api_key: String,
    callback_url: Option<String>,
    callback_secret: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    clients: Vec<Client>,
}
fn config() -> Result<Config, String> {
    let c: Config =
        serde_json::from_slice(&fs::read(file("api-clients.json")).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    if c.clients.is_empty()
        || c.clients.iter().any(|c| {
            !identifier(&c.client_id) || c.api_key.len() < 32 || c.callback_secret.len() < 32
        })
        || c.clients.iter().enumerate().any(|(i, client)| {
            c.clients[..i]
                .iter()
                .any(|x| x.client_id == client.client_id || x.api_key == client.api_key)
        })
    {
        return Err("Invalid API client configuration".into());
    }
    for client in &c.clients {
        if let Some(url) = &client.callback_url {
            let u = reqwest::Url::parse(url).map_err(|_| "Invalid callback URL")?;
            let local = matches!(u.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
            if (u.scheme() != "https" && !(u.scheme() == "http" && local))
                || !u.username().is_empty()
                || u.password().is_some()
                || u.fragment().is_some()
            {
                return Err("Callback requires HTTPS (HTTP allowed only on loopback)".into());
            }
        }
    }
    Ok(c)
}
fn write_atomic<T: Serialize>(name: &str, value: &T) -> Result<(), String> {
    let path = file(name);
    fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    let temp = path.with_extension("tmp");
    fs::write(
        &temp,
        serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    fs::rename(temp, path).map_err(|e| e.to_string())
}
fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}
fn envelope(status: u16, code: &str, message: &str, request_id: &str, data: Value) -> Response {
    response(
        status,
        json!({"code":code,"message":message,"requestId":request_id,"data":data}),
    )
}
fn failure(status: u16, message: &str, rid: &str) -> Response {
    envelope(
        status,
        match status {
            400 => "INVALID_PARAM",
            401 => "UNAUTHORIZED",
            404 => "NOT_FOUND",
            409 => "CONFLICT",
            422 => "NOT_SUPPORTED",
            _ => "INTERNAL",
        },
        message,
        rid,
        Value::Null,
    )
}
fn success(rid: &str, data: Value) -> Response {
    envelope(200, "OK", "", rid, data)
}
#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Target {
    r#type: String,
    code: String,
}
#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Step {
    target: Target,
    action: String,
    #[serde(default = "none")]
    wait_for: String,
}
fn none() -> String {
    "NONE".into()
}
fn priority() -> u8 {
    50
}
#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Plan {
    mission_code: String,
    #[serde(default)]
    robot_type: Option<String>,
    #[serde(default)]
    robot_ids: Vec<String>,
    #[serde(default = "priority")]
    priority: u8,
    steps: Vec<Step>,
    #[serde(default)]
    extra: Value,
}
#[derive(Clone, Serialize, Deserialize)]
struct Mission {
    id: String,
    client: String,
    plan: Plan,
    status: String,
    stage: String,
    index: usize,
    robot: Option<String>,
    resolved: Option<String>,
    loaded: bool,
    created: u64,
    updated: u64,
    finished: Option<u64>,
    error: Option<String>,
    cancel: Option<String>,
    cancel_at: Option<u64>,
    cancel_reason: Option<String>,
    tasks: Vec<String>,
    #[serde(default)]
    reviews: Vec<review::Attempt>,
    #[serde(default)]
    attention_since: Option<u64>,
    #[serde(default)]
    custom_map_version: Option<u64>,
    #[serde(default)]
    custom_request_id: Option<String>,
    #[serde(default)]
    custom_task_id: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
struct Receipt {
    client: String,
    key: String,
    method: String,
    path: String,
    body: Value,
    status: u16,
    result: Value,
}
#[derive(Clone, Serialize, Deserialize)]
struct Delivery {
    client: String,
    payload: Value,
    raw: String,
    status: String,
    attempts: u32,
    next_at: u64,
    receipts: Vec<Value>,
}
#[derive(Default, Serialize, Deserialize)]
struct Store {
    missions: Vec<Mission>,
    receipts: Vec<Receipt>,
    deliveries: Vec<Delivery>,
    #[serde(skip)]
    storage_error: Option<String>,
}
fn save(s: &mut Store) -> bool {
    s.storage_error = write_atomic("missions-v1.json", s).err();
    s.storage_error.is_none()
}
fn terminal(m: &Mission) -> bool {
    matches!(m.status.as_str(), "COMPLETED" | "CANCELLED" | "FAILED")
}
fn mission_json(m: &Mission) -> Value {
    json!({"missionCode":m.plan.mission_code,"status":m.status,"currentStep":m.index,
        "robotId":m.robot,"priority":m.plan.priority,"createdAt":iso(m.created),
        "updatedAt":iso(m.updated),"finishedAt":m.finished.map(iso),"errorMessage":m.error,
        "steps":m.plan.steps,"resolvedNode":m.resolved,"phase":m.stage,"loaded":m.loaded,
        "cancelMode":m.cancel,"cancelReason":m.cancel_reason,"internalJobId":m.id,"taskIds":m.tasks,
        "submittedBy":format!("MCS:{}",m.client),
        "reviewState":m.reviews.last().map(|a|a.state.as_str())})
}
fn emit(s: &mut Store, m: &Mission, kind: &str, message: &str) {
    let payload = json!({"eventId":uid(),"eventType":kind,"occurredAt":iso(now()),
        "missionCode":m.plan.mission_code,"stepIndex":m.index,"robotId":m.robot,
        "nodeCode":m.resolved,"message":message,"extra":{"phase":m.stage}});
    let raw = serde_json::to_string(&payload).unwrap();
    let configured = config().is_ok_and(|c| {
        c.clients
            .iter()
            .any(|c| c.client_id == m.client && c.callback_url.is_some())
    });
    s.deliveries.push(Delivery {
        client: m.client.clone(),
        payload,
        raw,
        status: if configured {
            "PENDING"
        } else {
            "UNCONFIGURED"
        }
        .into(),
        attempts: 0,
        next_at: now(),
        receipts: vec![],
    });
}
fn areas() -> Value {
    json!({"STANDBY":["S1","S2"],"IDLE":["I1","I2"],"PARKING":["P1","P2","P3"]})
}
fn validate(p: &Plan) -> Result<(), (u16, String)> {
    if !identifier(&p.mission_code)
        || p.steps.is_empty()
        || p.steps.len() > 32
        || !(1..=100).contains(&p.priority)
        || (!p.extra.is_null() && !p.extra.is_object())
    {
        return Err((
            400,
            "missionCode, steps (1..32) or priority (1..100) is invalid".into(),
        ));
    }
    if p.robot_type.as_deref().is_some_and(|t| t != "LIFT") {
        return Err((422, "Only simulated LIFT is supported".into()));
    }
    if p.robot_ids.iter().any(|id| vehicle_port(id).is_none()) {
        return Err((400, "Unknown robotId".into()));
    }
    let mut loaded = false;
    for step in &p.steps {
        if !matches!(step.action.as_str(), "NONE" | "LIFT" | "DROP")
            || !matches!(step.wait_for.as_str(), "NONE" | "UPSTREAM")
        {
            return Err((422, "Unsupported action or waitFor extension".into()));
        }
        match step.target.r#type.as_str() {
            "NODE" if node(&step.target.code).is_some() => {}
            "NODE" => return Err((400, "Unknown node".into())),
            "AREA" if areas()[&step.target.code].is_array() => {}
            "AREA" => return Err((400, "Unknown area; use STANDBY, IDLE or PARKING".into())),
            _ => return Err((422, "Unsupported target type".into())),
        }
        if step.action != "NONE"
            && (step.target.r#type != "NODE"
                || !matches!(
                    step.target.code.as_str(),
                    "A" | "B" | "C" | "WIP" | "CUT" | "CNC" | "OVEN" | "PACK"
                ))
        {
            return Err((422, "LIFT/DROP require a configured equipment NODE".into()));
        }
        if step.action == "LIFT" {
            if loaded {
                return Err((409, "Cannot LIFT while carrying a load".into()));
            }
            loaded = true;
        }
        if step.action == "DROP" {
            if !loaded {
                return Err((409, "DROP requires a preceding LIFT".into()));
            }
            loaded = false;
        }
    }
    if loaded {
        return Err((
            422,
            "Simulation requires a final DROP before releasing the robot".into(),
        ));
    }
    Ok(())
}
fn custom_map_has_node(stations_res: &Value, code: &str) -> bool {
    let inner = stations_res.get("data").filter(|v| v.is_object()).unwrap_or(stations_res);
    if inner["graph"]["nodes"].get(code).is_some() {
        return true;
    }
    if let Some(by_tag) = inner["stations"]["by_tag"].as_object() {
        if by_tag.contains_key(code) {
            return true;
        }
        for v in by_tag.values() {
            if v["code"].as_str().is_some_and(|c| c.eq_ignore_ascii_case(code)) {
                return true;
            }
        }
    }
    false
}
fn custom_map_stations_list() -> Vec<Value> {
    let Ok(res) = http(RCS, "GET", "/api/maps/active-stations", Value::Null) else {
        return vec![];
    };
    let inner = res.get("data").filter(|v| v.is_object()).unwrap_or(&res);
    let Some(by_tag) = inner["stations"]["by_tag"].as_object() else {
        return vec![];
    };
    let mut list: Vec<Value> = by_tag
        .iter()
        .filter_map(|(tag, st)| {
            let code = st["code"].as_str().filter(|s| !s.is_empty()).unwrap_or(tag);
            let role = st["role"].as_str().unwrap_or("path");
            if role == "path" && st["code"].as_str().unwrap_or("").is_empty() {
                return None;
            }
            Some(json!({
                "code": code,
                "tag": tag,
                "name": st["name"].as_str().unwrap_or(""),
                "role": role,
            }))
        })
        .collect();
    list.sort_by(|a, b| a["code"].as_str().cmp(&b["code"].as_str()));
    list
}
fn validate_custom_map(p: &Plan, stations_res: &Value) -> Result<(), (u16, String)> {
    if !identifier(&p.mission_code)
        || p.steps.is_empty()
        || p.steps.len() > 32
        || !(1..=100).contains(&p.priority)
        || (!p.extra.is_null() && !p.extra.is_object())
    {
        return Err((
            400,
            "missionCode, steps (1..32) or priority (1..100) is invalid".into(),
        ));
    }
    if p.robot_type.as_deref().is_some_and(|t| t != "LIFT") {
        return Err((422, "Only simulated LIFT is supported".into()));
    }
    if p.robot_ids.iter().any(|id| vehicle_port(id).is_none()) {
        return Err((400, "Unknown robotId".into()));
    }
    let mut loaded = false;
    let mut last_lift_code: Option<&str> = None;
    for step in &p.steps {
        if step.target.r#type != "NODE" {
            return Err((422, "Custom map v1 currently supports target.type = NODE only".into()));
        }
        if step.wait_for != "NONE" {
            return Err((422, "Custom map v1 currently supports waitFor = NONE only".into()));
        }
        if !matches!(step.action.as_str(), "NONE" | "LIFT" | "DROP") {
            return Err((422, "Only NONE, LIFT, and DROP actions are supported".into()));
        }
        if !custom_map_has_node(stations_res, &step.target.code) {
            return Err((400, format!("Unknown custom map node/station: {}", step.target.code)));
        }
        match step.action.as_str() {
            "LIFT" => {
                if loaded {
                    return Err((409, "LIFT requires an empty robot".into()));
                }
                loaded = true;
                last_lift_code = Some(step.target.code.as_str());
            }
            "DROP" => {
                if !loaded {
                    return Err((409, "DROP requires a preceding LIFT".into()));
                }
                if last_lift_code.is_some_and(|c| c.eq_ignore_ascii_case(&step.target.code)) {
                    return Err((400, "LIFT and DROP targets must be different".into()));
                }
                loaded = false;
                last_lift_code = None;
            }
            _ => {}
        }
    }
    if loaded {
        return Err((
            422,
            "Simulation requires a final DROP before releasing the robot".into(),
        ));
    }
    Ok(())
}
#[derive(Serialize, Deserialize)]
struct Command {
    client: String,
    method: String,
    path: String,
    query: String,
    key: Option<String>,
    body: Value,
}

pub fn integration(r: &Request) -> Option<Response> {
    if r.path == "/customer-api" && r.method == "GET" {
        return Some(Response {
            code: 200,
            body: include_str!("../web/customer-api.html")
                .replace("<!-- APP-THEME -->", APP_THEME)
                .into_bytes(),
            content_type: "text/html; charset=utf-8",
            extra_headers: vec![],
        });
    }
    if r.path == "/api/v1-openapi.json" && r.method == "GET" {
        return Some(Response {
            code: 200,
            body: include_bytes!("../docs/openapi-v1.json").to_vec(),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![],
        });
    }
    if r.path == "/v1" && r.method == "GET" {
        return Some(Response {
            code: 200,
            body: include_str!("../web/v1.html")
                .replace("<!-- APP-THEME -->", APP_THEME)
                .replace("<!-- APP-SHELL -->", &app_shell("v1"))
                .into_bytes(),
            content_type: "text/html; charset=utf-8",
            extra_headers: vec![],
        });
    }
    if r.path == "/api/v1-dashboard" && r.method == "GET" {
        return Some(
            match http_response(workflow::WCS, "GET", "/api/v1-dashboard", Value::Null) {
                Ok((code, v)) => response(code, v),
                Err(e) => error(502, &e),
            },
        );
    }
    if !r.path.starts_with("/api/v1/") {
        return None;
    }
    let rid = uid();
    let cfg = match config() {
        Ok(c) => c,
        Err(_) => return Some(failure(500, "API client configuration unavailable", &rid)),
    };
    let token = r
        .headers
        .get("authorization")
        .and_then(|s| s.strip_prefix("Bearer "))
        .unwrap_or("");
    // Hash both operands before constant-time MAC verification; no raw keys in traces.
    let client = cfg.clients.iter().find(|c| {
        let mut mac = Hmac::<Sha256>::new_from_slice(c.api_key.as_bytes()).unwrap();
        mac.update(b"api-auth");
        let mut candidate = Hmac::<Sha256>::new_from_slice(token.as_bytes()).unwrap();
        candidate.update(b"api-auth");
        mac.verify_slice(&candidate.finalize().into_bytes()).is_ok()
    });
    let Some(client) = client else {
        return Some(failure(401, "Valid Bearer API key required", &rid));
    };
    let key = r.headers.get("idempotency-key").cloned();
    if r.method == "POST" && key.as_deref().is_none_or(|k| Uuid::parse_str(k).is_err()) {
        return Some(failure(400, "POST requires a UUID Idempotency-Key", &rid));
    }
    let body = if r.body.is_empty() {
        json!({})
    } else {
        match serde_json::from_slice(&r.body) {
            Ok(v) => v,
            Err(_) => return Some(failure(400, "Invalid JSON", &rid)),
        }
    };
    let c = Command {
        client: client.client_id.clone(),
        method: r.method.clone(),
        path: r.path.clone(),
        query: r.query.clone(),
        key,
        body,
    };
    Some(
        match http_response(workflow::WCS, "POST", "/api/v1-command", json!(c)) {
            Ok((status, v)) => response(status, v),
            Err(_) => failure(
                500,
                "WCS unavailable; retry with the same Idempotency-Key",
                &rid,
            ),
        },
    )
}
pub(super) fn charging_demand()->bool{
    STATE.get().is_none_or(|state|state.try_lock().map_or(true,|s|
        s.storage_error.is_some()||s.missions.iter().any(|m|m.robot.is_none()&&matches!(m.status.as_str(),"QUEUED"|"WAITING"|"RUNNING"))))
}

pub fn wcs_handler(r: &Request) -> Option<Response> {
    if let Some(result) = review::handler(r) {
        return Some(result);
    }
    if r.path == "/api/v1-dashboard" && r.method == "GET" {
        let s = STATE.get()?.lock().unwrap();
        let clients=config().map(|c|c.clients.into_iter().map(|c|json!({"clientId":c.client_id,"callbackConfigured":c.callback_url.is_some()})).collect::<Vec<_>>()).unwrap_or_default();
        return Some(ok(
            json!({"missions":s.missions.iter().map(review::management_json).collect::<Vec<_>>(),"deliveries":s.deliveries,"storageError":s.storage_error,"clients":clients,"configFile":file("api-clients.json").to_string_lossy()}),
        ));
    }
    if r.path != "/api/v1-command" {
        return None;
    }
    if r.source != "central" {
        return Some(error(
            403,
            "Integration service only (local trust boundary)",
        ));
    }
    let c: Command = match parse(r) {
        Ok(c) => c,
        Err(e) => return Some(e),
    };
    let rid = uid();
    if c.method == "POST"
        && c.key
            .as_deref()
            .is_none_or(|key| Uuid::parse_str(key).is_err())
    {
        return Some(failure(400, "POST requires a UUID Idempotency-Key", &rid));
    }
    if !config().is_ok_and(|cfg| {
        cfg.clients
            .iter()
            .any(|client| client.client_id == c.client)
    }) {
        return Some(failure(401, "Unknown or unavailable client", &rid));
    }
    let mut s = STATE.get()?.lock().unwrap();
    if s.storage_error.is_some() {
        return Some(failure(
            500,
            "Persistent storage unavailable; no command executed",
            &rid,
        ));
    }
    if let Some(key) = &c.key {
        if let Some(old) = s
            .receipts
            .iter()
            .find(|x| x.client == c.client && x.key == *key)
        {
            return Some(
                if old.method == c.method && old.path == c.path && old.body == c.body {
                    response(old.status, old.result.clone())
                } else {
                    failure(
                        409,
                        "Idempotency-Key already used for a different command",
                        &rid,
                    )
                },
            );
        }
    }
    let before = serde_json::to_vec(&*s).unwrap();
    let result = command(&mut s, &c, &rid);
    if c.method == "POST" && result.code < 400 {
        s.receipts.push(Receipt {
            client: c.client.clone(),
            key: c.key.clone().unwrap(),
            method: c.method.clone(),
            path: c.path.clone(),
            body: c.body.clone(),
            status: result.code,
            result: serde_json::from_slice(&result.body).unwrap(),
        });
        if !save(&mut s) {
            let err = s.storage_error.clone();
            *s = serde_json::from_slice(&before).unwrap();
            s.storage_error = err;
            return Some(failure(
                500,
                "Could not persist command; execution stopped",
                &rid,
            ));
        }
    }
    Some(result)
}
fn command(s: &mut Store, c: &Command, rid: &str) -> Response {
    let p = c.path.trim_start_matches("/api/v1/");
    if c.method == "GET" && p == "capabilities" {
        let custom_ver = operating_custom_map();
        let stations = if custom_ver.is_some() {
            json!(custom_map_stations_list())
        } else {
            Value::Null
        };
        return success(
            rid,
            json!({"apiVersion":"1.0","robotTypes":["LIFT"],"extensions":[],"mode":"SIMULATION",
            "mapMode":if custom_ver.is_some(){"CUSTOM_MAP"}else{"FIXED_MAP"},
            "activeMapVersion":custom_ver,
            "stations":stations,
            "coordinateUnit":if custom_ver.is_some(){"MM"}else{"SCHEMATIC"},
            "thetaAvailable":false,"transport":"LOOPBACK_HTTP",
            "targets":if custom_ver.is_some(){json!(["NODE"])}else{json!(["NODE","AREA"])},
            "areas":areas(),"actions":["NONE","LIFT","DROP"],
            "waitFor":if custom_ver.is_some(){json!(["NONE"])}else{json!(["NONE","UPSTREAM"])},
            "cancelModes":["SAFE","FORCE"],"statusExtensions":["ATTENTION_REQUIRED","REVIEWING"],"recommendedPollSeconds":5}),
        );
    }
    if c.method == "GET" && (p == "robots" || p.starts_with("robots/")) {
        if let Some(ver) = operating_custom_map() {
            let robots: Vec<Value> = crate::fleet_config::active_vehicles()
                .into_iter()
                .map(|cfg| {
                    let vid = cfg.vehicle_id.as_str();
                    let m = s.missions.iter().find(|m| {
                        m.client == c.client && m.robot.as_deref() == Some(vid) && !terminal(m)
                    });
                    match http(RCS, "GET", &format!("/api/maps/simulation?vehicle={vid}"), Value::Null) {
                        Ok(res) => {
                            let sim = &res["simulation"];
                            let st = sim["status"].as_str().unwrap_or("READY");
                            let status = if st == "FAULTED" {
                                "ERROR"
                            } else if st == "MOVING" || m.is_some() {
                                "BUSY"
                            } else {
                                "IDLE"
                            };
                            json!({
                                "robotId": vid,
                                "robotType": "LIFT",
                                "status": status,
                                "online": true,
                                "battery": sim["battery"],
                                "loaded": sim["loaded"] == true,
                                "mapCode": format!("MAP-V{ver}"),
                                "nodeCode": sim["current_node"],
                                "x": sim["x"],
                                "y": sim["y"],
                                "theta": Value::Null,
                                "missionCode": m.map(|m| &m.plan.mission_code),
                                "updatedAt": sim["sample_at"].as_u64().map(iso),
                                "coordinateUnit": "MM",
                                "simulated": true
                            })
                        }
                        Err(_) => json!({
                            "robotId": vid,
                            "robotType": "LIFT",
                            "status": "OFFLINE",
                            "online": false,
                            "battery": Value::Null,
                            "loaded": false,
                            "mapCode": format!("MAP-V{ver}"),
                            "nodeCode": Value::Null,
                            "x": Value::Null,
                            "y": Value::Null,
                            "theta": Value::Null,
                            "missionCode": m.map(|m| &m.plan.mission_code),
                            "updatedAt": Value::Null,
                            "coordinateUnit": "MM",
                            "simulated": true
                        }),
                    }
                })
                .collect();
            return if p == "robots" {
                success(rid, json!(robots))
            } else {
                robots
                    .into_iter()
                    .find(|v| v["robotId"] == p.trim_start_matches("robots/"))
                    .map(|v| success(rid, v))
                    .unwrap_or_else(|| failure(404, "Robot not found", rid))
            };
        }
        let fleet = match http(RCS, "GET", "/api/vehicles", Value::Null) {
            Ok(v) => v,
            Err(_) => return failure(500, "RCS unavailable", rid),
        };
        let robots:Vec<Value>=fleet["vehicles"].as_array().into_iter().flatten().map(|v|{
            let m=s.missions.iter().find(|m|m.client==c.client&&m.robot.as_deref()==v["vehicle_id"].as_str()&&!terminal(m));
            let online=v["online"]==true;
            json!({"robotId":v["vehicle_id"],"robotType":"LIFT","status":if !online {"OFFLINE"}else if v["paused"]==true||!v["execution_fault"].is_null() {"ERROR"}else if !v["active"].is_null()||m.is_some(){"BUSY"}else{"IDLE"},
                "online":online,"battery":if online {v["battery"].clone()}else{Value::Null},"mapCode":"SIM-FACTORY","nodeCode":v["current_node"],
                "x":v["x"],"y":v["y"],"theta":Value::Null,"missionCode":m.map(|m|&m.plan.mission_code),
                "updatedAt":v["sample_at"].as_u64().map(iso),"coordinateUnit":"SCHEMATIC","simulated":true})
        }).collect();
        return if p == "robots" {
            success(rid, json!(robots))
        } else {
            robots
                .into_iter()
                .find(|v| v["robotId"] == p.trim_start_matches("robots/"))
                .map(|v| success(rid, v))
                .unwrap_or_else(|| failure(404, "Robot not found", rid))
        };
    }
    if p == "missions" && c.method == "POST" {
        let plan: Plan = match serde_json::from_value(c.body.clone()) {
            Ok(p) => p,
            Err(e) => return failure(400, &format!("Invalid plan: {e}"), rid),
        };
        let custom_ver = operating_custom_map();
        if let Some(_ver) = custom_ver {
            let stations = match http(RCS, "GET", "/api/maps/active-stations", Value::Null) {
                Ok(v) => v,
                Err(_) => return failure(500, "Failed to read active custom map stations from RCS", rid),
            };
            if let Err((status, msg)) = validate_custom_map(&plan, &stations) {
                return failure(status, &msg, rid);
            }
        } else if let Err((status, msg)) = validate(&plan) {
            return failure(status, &msg, rid);
        }
        if let Some(old) = s
            .missions
            .iter()
            .find(|m| m.client == c.client && m.plan.mission_code == plan.mission_code)
        {
            return if old.plan == plan {
                envelope(
                    200,
                    "DUPLICATE",
                    "Mission already exists",
                    rid,
                    mission_json(old),
                )
            } else {
                failure(409, "missionCode already used for a different plan", rid)
            };
        }
        if s.missions.len() >= 10000 {
            return failure(
                409,
                "Mission retention limit reached; archive before creating more",
                rid,
            );
        }
        let m = Mission {
            id: format!("V1-{}", uid()),
            client: c.client.clone(),
            plan,
            status: "CREATED".into(),
            stage: if custom_ver.is_some() { "CUSTOM_DISPATCH" } else { "ASSIGN" }.into(),
            index: 0,
            robot: None,
            resolved: None,
            loaded: false,
            created: now(),
            updated: now(),
            finished: None,
            error: None,
            cancel: None,
            cancel_at: None,
            cancel_reason: None,
            tasks: vec![],
            reviews: vec![],
            attention_since: None,
            custom_map_version: custom_ver,
            custom_request_id: custom_ver.map(|_| uuid::Uuid::new_v4().to_string()),
            custom_task_id: None,
        };
        let data = mission_json(&m);
        s.missions.push(m);
        return success(rid, data);
    }
    if p == "missions" && c.method == "GET" {
        let q: std::collections::BTreeMap<String, String> =
            reqwest::Url::parse(&format!("http://localhost/?{}", c.query))
                .unwrap()
                .query_pairs()
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect();
        if q.keys().any(|k| {
            !matches!(
                k.as_str(),
                "status" | "robotId" | "from" | "to" | "offset" | "limit"
            )
        }) {
            return failure(400, "Unknown query parameter", rid);
        }
        let time = |k: &str| -> Result<Option<u64>, ()> {
            q.get(k)
                .map(|v| {
                    chrono::DateTime::parse_from_rfc3339(v)
                        .ok()
                        .and_then(|d| u64::try_from(d.timestamp_millis()).ok())
                        .ok_or(())
                })
                .transpose()
        };
        let (Ok(from), Ok(to)) = (time("from"), time("to")) else {
            return failure(400, "from/to require timezone-qualified ISO8601", rid);
        };
        let number = |key: &str, default: usize| {
            q.get(key)
                .map(|v| v.parse::<usize>())
                .unwrap_or(Ok(default))
        };
        let (Ok(offset), Ok(limit)) = (number("offset", 0), number("limit", 100)) else {
            return failure(400, "Invalid pagination", rid);
        };
        if !(1..=1000).contains(&limit) || from.zip(to).is_some_and(|(a, b)| a > b) {
            return failure(400, "Invalid range or limit", rid);
        }
        let list: Vec<_> = s
            .missions
            .iter()
            .filter(|m| {
                m.client == c.client
                    && q.get("status").is_none_or(|v| *v == m.status)
                    && q.get("robotId").is_none_or(|v| m.robot.as_ref() == Some(v))
                    && from.is_none_or(|t| m.created >= t)
                    && to.is_none_or(|t| m.created <= t)
            })
            .collect();
        return success(
            rid,
            json!({"total":list.len(),"offset":offset,"limit":limit,"items":list.into_iter().skip(offset).take(limit).map(mission_json).collect::<Vec<_>>()}),
        );
    }
    if let Some(tail) = p.strip_prefix("missions/") {
        let parts: Vec<_> = tail.split('/').collect();
        let Some(i) = s
            .missions
            .iter()
            .position(|m| m.client == c.client && m.plan.mission_code == parts[0])
        else {
            return failure(404, "Mission not found", rid);
        };
        if c.method == "GET" && parts.len() == 1 {
            return success(rid, mission_json(&s.missions[i]));
        }
        if c.method == "POST" && parts.get(1) == Some(&"resume") && parts.len() == 2 {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase", deny_unknown_fields)]
            struct Resume {
                step_index: usize,
            }
            let v: Resume = match serde_json::from_value(c.body.clone()) {
                Ok(v) => v,
                Err(_) => return failure(400, "Expected stepIndex only", rid),
            };
            let m = &mut s.missions[i];
            if m.status != "WAITING"
                || m.stage != "UPSTREAM"
                || v.step_index != m.index
                || m.cancel.is_some()
            {
                return failure(
                    409,
                    "Not waiting for upstream at this step; abnormal confirmation is separate",
                    rid,
                );
            }
            let fleet = match http(RCS, "GET", "/api/vehicles", Value::Null) {
                Ok(v) => v,
                Err(_) => return failure(409, "Cannot verify current vehicle state", rid),
            };
            let verified = fleet["vehicles"].as_array().is_some_and(|vs| {
                vs.iter().any(|v| {
                    v["vehicle_id"].as_str() == m.robot.as_deref()
                        && v["online"] == true
                        && v["dispatch_code"] != "RECONNECT_REVIEW"
                        && v["execution_fault"].is_null()
                        && !heartbeat::waiting(v)
                        && readiness::condition(v,m.loaded).is_none()
                        && v["paused"] == false
                        && v["active"].is_null()
                        && v["pending_callbacks"] == 0
                        && v["current_node"].as_str() == m.resolved.as_deref()
                })
            });
            if !verified {
                return failure(
                    409,
                    "Robot must be online, stopped and confirmed at the waiting node",
                    rid,
                );
            }
            m.stage = "NEXT".into();
            m.status = "RUNNING".into();
            m.updated = now();
            return success(rid, mission_json(m));
        }
        if c.method == "POST" && parts.get(1) == Some(&"cancel") && parts.len() == 2 {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Cancel {
                mode: String,
                reason: String,
            }
            let v: Cancel = match serde_json::from_value(c.body.clone()) {
                Ok(v) => v,
                Err(_) => return failure(400, "Expected mode and reason", rid),
            };
            if !matches!(v.mode.as_str(), "SAFE" | "FORCE") {
                return failure(422, "Cancel mode unsupported", rid);
            }
            if v.reason.len() > 500 {
                return failure(400, "reason too long", rid);
            }
            let m = &mut s.missions[i];
            if terminal(m) || m.status == "ATTENTION_REQUIRED" {
                return failure(409, "Mission ended or requires internal manual review", rid);
            }
            if m.stage == "RELEASE"
                || (m.stage == "NEXT"
                    && m.index + 1 == m.plan.steps.len()
                    && m.plan.steps[m.index].wait_for == "NONE")
            {
                return failure(
                    409,
                    "All steps already finished; waiting only for verified release",
                    rid,
                );
            }
            if m.cancel.is_some() {
                return if m.cancel.as_ref() == Some(&v.mode) {
                    success(rid, mission_json(m))
                } else {
                    failure(409, "Cancellation already pending in another mode", rid)
                };
            }
            m.cancel = Some(v.mode);
            m.cancel_at = Some(now());
            m.cancel_reason = Some(v.reason);
            if m.status == "REVIEWING" {
                if let Some(a) = m.reviews.last_mut() {
                    a.state = "SUPERSEDED_BY_CANCEL".into();
                }
            }
            m.status = "CANCELLING".into();
            m.updated = now();
            return success(rid, mission_json(m));
        }
        return failure(422, "Unsupported mission operation", rid);
    }
    if let Some(id) = p
        .strip_prefix("events/")
        .and_then(|x| x.strip_suffix("/replay"))
    {
        if c.method != "POST" {
            return failure(422, "POST required", rid);
        }
        if c.body != json!({}) {
            return failure(400, "Replay body must be {}", rid);
        }
        let Some(d) = s
            .deliveries
            .iter_mut()
            .find(|d| d.client == c.client && d.payload["eventId"] == id)
        else {
            return failure(404, "Event not found", rid);
        };
        if d.status != "DEAD_LETTER" {
            return failure(409, "Only dead letters may be replayed", rid);
        }
        d.status = "PENDING".into();
        d.attempts = 0;
        d.next_at = now();
        return success(rid, json!({"eventId":id,"queued":true}));
    }
    failure(422, "API or extension not enabled; check capabilities", rid)
}

fn target(m: &Mission) -> String {
    let t = &m.plan.steps[m.index].target;
    if t.r#type == "NODE" {
        return t.code.clone();
    }
    // AREA choice is saved before any move; never reinterpret an in-flight destination.
    let group = areas();
    let nodes = group[&t.code].as_array().unwrap();
    let fleet = http(RCS, "GET", "/api/vehicles", Value::Null).unwrap_or(Value::Null);
    let car = fleet["vehicles"].as_array().and_then(|v| {
        v.iter()
            .find(|v| v["vehicle_id"].as_str() == m.robot.as_deref())
    });
    nodes
        .iter()
        .filter_map(Value::as_str)
        .min_by(|a, b| {
            let dist = |id: &str| {
                let (x, y) = node(id).unwrap();
                let c = car.unwrap_or(&Value::Null);
                (x - c["x"].as_f64().unwrap_or(0.)).powi(2)
                    + (y - c["y"].as_f64().unwrap_or(0.)).powi(2)
            };
            dist(a).total_cmp(&dist(b))
        })
        .unwrap()
        .into()
}
fn attention(m: &mut Mission, message: &str) {
    m.status = "ATTENTION_REQUIRED".into();
    m.error = Some(message.into());
    m.attention_since.get_or_insert_with(now);
}
fn advance(
    m: &mut Mission,
    events: &mut Vec<(&'static str, String)>,
    excluded: &std::collections::HashSet<String>,
) -> Result<(), String> {
    if m.status == "REVIEWING" {
        return review::advance(m, events);
    }
    if terminal(m) || m.status == "ATTENTION_REQUIRED" {
        return Ok(());
    }
    if m.cancel.is_some() {
        return cancel(m, events);
    }
    if let Some(ver) = m.custom_map_version {
        return advance_custom_map(m, ver, events);
    }
    match m.stage.as_str() {
        "ASSIGN" => {
            let to = target(m);
            let candidates: Vec<String> = if m.plan.robot_ids.is_empty() {
                crate::fleet_config::active_vehicles().into_iter().map(|v| v.vehicle_id).collect()
            } else {
                m.plan.robot_ids.clone()
            };
            let mut candidates: Vec<_> = candidates
                .into_iter()
                .filter(|id| !excluded.contains(id))
                .collect();
            if candidates.is_empty() {
                return Err("Waiting behind a higher-priority candidate reservation".into());
            }
            let fleet = http(RCS, "GET", "/api/vehicles", Value::Null)?;
            let (x, y) = node(&to).unwrap();
            let distance = |id: &str| {
                fleet["vehicles"]
                    .as_array()
                    .and_then(|vs| vs.iter().find(|v| v["vehicle_id"] == id))
                    .map(|v| {
                        (x - v["x"].as_f64().unwrap_or(0.)).powi(2)
                            + (y - v["y"].as_f64().unwrap_or(0.)).powi(2)
                    })
                    .unwrap_or(f64::MAX)
            };
            candidates.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
            let lock = {
                let mut result = Err("Waiting for an eligible candidate robot".into());
                for id in &candidates {
                    result = http(
                        RCS,
                        "POST",
                        "/api/job-lock",
                        json!({"job_id":m.id,"from":to,"requested_vehicle":id}),
                    );
                    if result.is_ok() {
                        break;
                    }
                }
                result
            }?;
            m.robot = lock["vehicle_id"].as_str().map(str::to_owned);
            m.resolved = None;
            m.status = "ASSIGNED".into();
            m.stage = "TARGET".into();
        }
        "TARGET" => {
            m.resolved = Some(target(m));
            m.stage = "MOVE".into();
            m.status = "RUNNING".into();
            if m.index == 0 {
                events.push(("MISSION_STARTED", "WCS assigned a robot".into()));
            }
        }
        "MOVE" => {
            let request_id = format!("{}-step-{}", m.id, m.index);
            let state = http(RCS, "GET", "/api/state", Value::Null)?;
            let existing = state["tasks"]
                .as_array()
                .and_then(|ts| ts.iter().find(|t| t["request_id"] == request_id));
            let fleet = http(RCS, "GET", "/api/vehicles", Value::Null)?;
            let car = fleet["vehicles"]
                .as_array()
                .and_then(|vs| {
                    vs.iter()
                        .find(|v| v["vehicle_id"].as_str() == m.robot.as_deref())
                })
                .ok_or("Robot state missing")?;
            if car["online"] != true {
                return Err("Robot offline; keeping its reservation".into());
            }
            if let Some(reason)=vehicle_fault::reason(car) {
                attention(m,&reason);
                return Ok(());
            }
            if car["dispatch_code"]=="RECONNECT_REVIEW" {
                attention(m,"Robot restarted; reconcile its position and task before continuing");
                return Ok(());
            }
            if heartbeat::waiting(car) {
                return Err("Waiting for the robot heartbeat; keeping its reservation".into());
            }
            if let Some((code,_))=readiness::condition(car,m.loaded) {
                return Err(format!("Robot readiness blocked: {code}"));
            }
            if let Some(t) = existing {
                let id = t["id"].as_str().unwrap().to_string();
                if !m.tasks.contains(&id) {
                    m.tasks.push(id);
                }
                match t["status"].as_str().unwrap_or("") {
                    "COMPLETED" => {
                        if car["current_node"].as_str() == m.resolved.as_deref()
                            && car["active"].is_null()
                            && car["pending_callbacks"] == 0
                        {
                            m.stage = "ACTION".into();
                        } else {
                            return Err("Waiting for fresh arrival confirmation".into());
                        }
                    }
                    "CANCELED" | "FAILED" | "INTERRUPTED" => attention(
                        m,
                        if t["dispatch_issue"].is_object() || t["execution_fault"].is_object() {
                            t["note"].as_str().unwrap_or("RCS dispatch issue; resource retained")
                        } else {
                            "RCS move ended without verified arrival; resource retained"
                        },
                    ),
                    _ => return Err("RCS executing movement or traffic waiting".into()),
                }
            } else if car["current_node"].as_str() == m.resolved.as_deref()
                && car["active"].is_null()
                && car["pending_callbacks"] == 0
            {
                m.stage = "ACTION".into();
            } else {
                let from = car["current_node"]
                    .as_str()
                    .ok_or("Robot is between nodes")?;
                let v = http(
                    RCS,
                    "POST",
                    "/api/tasks",
                    json!({"request_id":request_id,"kind":"MOVE","job_id":m.id,"requested_vehicle":m.robot,"from":from,"to":m.resolved,"allow_loaded":m.loaded}),
                )?;
                let id = v["task"]["id"]
                    .as_str()
                    .ok_or("Missing RCS taskId")?
                    .to_string();
                if !m.tasks.contains(&id) {
                    m.tasks.push(id);
                }
            }
            if m.stage == "ACTION" {
                events.push((
                    "MISSION_STEP_ARRIVED",
                    "Robot arrived at the resolved node".into(),
                ));
            }
        }
        "ACTION" => {
            let step = &m.plan.steps[m.index];
            if step.action != "NONE" {
                let fleet=http(RCS,"GET","/api/vehicles",Value::Null)?;
                let car=fleet["vehicles"].as_array().and_then(|vs|vs.iter().find(|v|v["vehicle_id"].as_str()==m.robot.as_deref())).ok_or("Robot state missing")?;
                if let Some(reason)=vehicle_fault::reason(car) {
                    attention(m,&reason);
                    return Ok(());
                }
                if car["dispatch_code"]=="RECONNECT_REVIEW" {
                    attention(m,"Robot restarted during equipment handoff; reconcile the robot and equipment result");
                    return Ok(());
                }
                if !fleet_health::fresh(car) || heartbeat::waiting(car) || car["current_node"].as_str()!=m.resolved.as_deref() || !car["active"].is_null() || car["pending_callbacks"]!=0 {
                    return Err("Waiting for the robot to be online and stopped at the equipment node".into());
                }
                if let Some((code,_))=readiness::condition(car,step.action=="DROP") {
                    return Err(format!("Equipment action waiting for robot: {code}"));
                }
                let v = http(
                    workflow::ECS,
                    "POST",
                    "/api/interactions",
                    json!({"command_id":format!("{}-action-{}",m.id,m.index),"job_id":m.id,"vehicle_id":m.robot,"station":m.resolved,"action":if step.action=="LIFT"{"PICK"}else{"DROP"}}),
                )?;
                match v["interaction"]["status"].as_str().unwrap_or("") {
                    "COMPLETED" => m.loaded = step.action == "LIFT",
                    "FAILED" | "TIMED_OUT" | "INTERRUPTED" | "CANCELED" => {
                        attention(
                            m,
                            "Equipment action uncertain; internal manual confirmation required",
                        );
                        return Ok(());
                    }
                    _ => return Err("Waiting for ECS equipment action".into()),
                }
            }
            if step.wait_for == "UPSTREAM" {
                m.stage = "UPSTREAM".into();
                m.status = "WAITING".into();
                events.push((
                    "MISSION_WAITING",
                    "Waiting for upstream resume of this step".into(),
                ));
            } else {
                m.stage = "NEXT".into();
            }
        }
        "UPSTREAM" => {}
        "NEXT" => {
            if m.index + 1 < m.plan.steps.len() {
                m.index += 1;
                m.resolved = None;
                m.stage = "TARGET".into();
            } else {
                m.stage = "RELEASE".into();
            }
        }
        "RELEASE" => {
            if m.loaded {
                attention(m, "Cargo still loaded; cannot release reserved robot");
                return Ok(());
            }
            http(RCS, "POST", "/api/job-unlock", json!({"job_id":m.id}))?;
            m.status = "COMPLETED".into();
            m.stage = "DONE".into();
            m.finished = Some(now());
            events.push((
                "MISSION_COMPLETED",
                "All steps completed and resource release verified".into(),
            ));
        }
        _ => attention(m, "Unknown execution stage"),
    }
    Ok(())
}
fn custom_station_code_and_tag(code: &str) -> (String, String) {
    if let Ok(res) = http(RCS, "GET", "/api/maps/active-stations", Value::Null) {
        let inner = res.get("data").filter(|v| v.is_object()).unwrap_or(&res);
        if let Some(by_tag) = inner["stations"]["by_tag"].as_object() {
            for (tag, st) in by_tag {
                let st_code = st["code"].as_str().unwrap_or("");
                let name = st["name"].as_str().unwrap_or("");
                if tag.eq_ignore_ascii_case(code)
                    || st_code.eq_ignore_ascii_case(code)
                    || (!name.is_empty() && name.eq_ignore_ascii_case(code))
                {
                    let canon = if !st_code.is_empty() {
                        st_code.to_owned()
                    } else {
                        format!("TAG_{tag}")
                    };
                    return (canon, tag.to_owned());
                }
            }
        }
    }
    (code.to_owned(), code.to_owned())
}

fn advance_custom_map(
    m: &mut Mission,
    ver: u64,
    events: &mut Vec<(&'static str, String)>,
) -> Result<(), String> {
    if m.plan.steps.len() > 2 {
        return advance_custom_map_multistep(m, ver, events);
    }
    match m.stage.as_str() {
        "CUSTOM_DISPATCH" => {
            let req_id = m
                .custom_request_id
                .get_or_insert_with(|| uuid::Uuid::new_v4().to_string())
                .clone();
            let priority = if m.plan.priority >= 80 { "URGENT" } else { "NORMAL" };
            let requested_vehicle = m.plan.robot_ids.first().cloned();
            let mcs_actor = format!("MCS:{}", m.client);
            let body = if m.plan.steps.len() == 2 {
                json!({
                    "version": ver,
                    "request_id": req_id,
                    "created_by": mcs_actor,
                    "kind": "TRANSPORT",
                    "from": m.plan.steps[0].target.code,
                    "to": m.plan.steps[1].target.code,
                    "vehicle_id": requested_vehicle,
                    "priority": priority,
                })
            } else {
                json!({
                    "version": ver,
                    "request_id": req_id,
                    "created_by": mcs_actor,
                    "kind": "MOVE",
                    "from": "",
                    "to": m.plan.steps[0].target.code,
                    "vehicle_id": requested_vehicle,
                    "priority": priority,
                })
            };
            let (status, res) = http_response(RCS, "POST", "/api/maps/move", body)?;
            if status >= 400 {
                let err_msg = res["error"]
                    .as_str()
                    .unwrap_or("Custom map dispatch rejected by RCS")
                    .to_owned();
                m.status = "FAILED".into();
                m.finished = Some(now());
                m.error = Some(err_msg.clone());
                events.push(("MISSION_FAILED", err_msg));
                return Ok(());
            }
            if let Some(tid) = res["task_id"].as_str() {
                m.custom_task_id = Some(tid.to_owned());
                if !m.tasks.iter().any(|x| x == tid) {
                    m.tasks.push(tid.to_owned());
                }
            }
            m.robot = res["simulation"]["vehicle_id"]
                .as_str()
                .or(res["vehicle_id"].as_str())
                .map(str::to_owned);
            m.resolved = Some(m.plan.steps[0].target.code.clone());
            m.stage = "CUSTOM_TRACK".into();
            if res["queued"] == true {
                m.status = "WAITING".into();
                m.error = res["wait_reason"].as_str().map(str::to_owned);
            } else {
                m.status = "RUNNING".into();
                m.error = None;
            }
            events.push(("MISSION_STARTED", "Custom map mission accepted by RCS".into()));
            Ok(())
        }
        "CUSTOM_TRACK" => {
            let state = http(RCS, "GET", "/api/state", Value::Null)?;
            let task = state["tasks"].as_array().and_then(|ts| {
                ts.iter().find(|t| {
                    m.custom_task_id
                        .as_deref()
                        .is_some_and(|tid| t["id"].as_str() == Some(tid))
                        || m.custom_request_id
                            .as_deref()
                            .is_some_and(|rid| t["request_id"].as_str() == Some(rid))
                })
            });
            let Some(task) = task else {
                return Err("Waiting for custom map task record in RCS".into());
            };
            if let Some(vid) = task["assigned_vehicle"].as_str() {
                m.robot = Some(vid.to_owned());
            }
            let st = task["status"].as_str().unwrap_or("");
            let phase = task["phase"].as_str().unwrap_or("");
            if m.plan.steps.len() == 2 && (phase.contains("載料") || phase.contains("放料") || st == "COMPLETED") {
                if m.index == 0 {
                    events.push((
                        "STEP_COMPLETED",
                        format!("Pickup completed at {}; source station released", m.plan.steps[0].target.code),
                    ));
                }
                m.index = 1;
                m.resolved = Some(m.plan.steps[1].target.code.clone());
                m.loaded = st != "COMPLETED";
            }
            match st {
                "QUEUED" => {
                    m.status = "WAITING".into();
                    m.error = task["wait_reason"].as_str().map(str::to_owned);
                }
                "RUNNING" => {
                    m.status = "RUNNING".into();
                    m.error = None;
                }
                "COMPLETED" => {
                    m.status = "COMPLETED".into();
                    m.loaded = false;
                    m.error = None;
                    m.finished = Some(now());
                    events.push(("MISSION_COMPLETED", "Custom map mission completed".into()));
                }
                "CANCELED" => {
                    m.status = "CANCELLED".into();
                    m.finished = Some(now());
                    events.push(("MISSION_CANCELLED", "Custom map mission cancelled".into()));
                }
                "INTERRUPTED" | "FAULTED" => {
                    let msg = if phase.is_empty() {
                        "Custom map mission interrupted; manual verification required"
                    } else {
                        phase
                    };
                    attention(m, msg);
                    events.push(("MISSION_ATTENTION_REQUIRED", msg.into()));
                }
                _ => {}
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn advance_custom_map_multistep(
    m: &mut Mission,
    ver: u64,
    events: &mut Vec<(&'static str, String)>,
) -> Result<(), String> {
    if m.index >= m.plan.steps.len() {
        m.status = "COMPLETED".into();
        m.loaded = false;
        m.error = None;
        m.finished = Some(now());
        events.push(("MISSION_COMPLETED", "Custom map multi-step mission completed".into()));
        return Ok(());
    }
    let step = m.plan.steps[m.index].clone();
    match m.stage.as_str() {
        "CUSTOM_DISPATCH" => {
            let hash = <Sha256 as sha2::Digest>::digest(
                format!("{}-step-{}", m.id, m.index).as_bytes(),
            );
            let mut b = [0u8; 16];
            b.copy_from_slice(&hash[..16]);
            b[6] = (b[6] & 0x0f) | 0x40;
            b[8] = (b[8] & 0x3f) | 0x80;
            let step_req_id = Uuid::from_bytes(b).to_string();
            let (canon_code, tag_id) = custom_station_code_and_tag(&step.target.code);
            let vehicle_id = m.robot.clone().or_else(|| m.plan.robot_ids.first().cloned());
            let need_empty = step.action == "LIFT";
            // If the locked/requested robot (or an eligible idle robot when unassigned) is already at this step's target, go straight to action.
            if let Ok(fleet) = http(RCS, "GET", "/api/vehicles", Value::Null) {
                let matched_vid = if let Some(ref vid) = vehicle_id {
                    fleet["vehicles"]
                        .as_array()
                        .and_then(|vs| vs.iter().find(|v| v["vehicle_id"].as_str() == Some(vid.as_str())))
                        .filter(|car| {
                            let cur = car["current_node"].as_str().unwrap_or("");
                            car["online"] == true
                                && car["status"].as_str() != Some("MOVING")
                                && car["status"].as_str() != Some("FAULTED")
                                && (cur.eq_ignore_ascii_case(&tag_id)
                                    || cur.eq_ignore_ascii_case(&step.target.code)
                                    || cur.eq_ignore_ascii_case(&canon_code))
                        })
                        .and_then(|car| car["vehicle_id"].as_str().map(str::to_owned))
                } else {
                    fleet["vehicles"]
                        .as_array()
                        .and_then(|vs| {
                            vs.iter().find(|car| {
                                let cur = car["current_node"].as_str().unwrap_or("");
                                car["online"] == true
                                    && car["dispatch_eligible"] == true
                                    && (!need_empty || car["loaded"] != true)
                                    && car["status"].as_str() != Some("MOVING")
                                    && car["status"].as_str() != Some("FAULTED")
                                    && (cur.eq_ignore_ascii_case(&tag_id)
                                        || cur.eq_ignore_ascii_case(&step.target.code)
                                        || cur.eq_ignore_ascii_case(&canon_code))
                            })
                        })
                        .and_then(|car| car["vehicle_id"].as_str().map(str::to_owned))
                };
                if let Some(vid) = matched_vid {
                    if m.robot.is_none() {
                        m.robot = Some(vid);
                    }
                    m.resolved = Some(step.target.code.clone());
                    m.stage = "CUSTOM_STEP_ACTION".into();
                    m.status = "RUNNING".into();
                    m.error = None;
                    return Ok(());
                }
            }
            let priority = if m.plan.priority >= 80 { "URGENT" } else { "NORMAL" };
            let body = json!({
                "version": ver,
                "request_id": step_req_id,
                "job_id": m.id,
                "created_by": format!("MCS:{}", m.client),
                "kind": "MOVE",
                "from": "",
                "to": step.target.code,
                "vehicle_id": vehicle_id,
                "priority": priority,
                "require_empty": need_empty && m.robot.is_none(),
            });
            let (status, res) = http_response(RCS, "POST", "/api/maps/move", body)?;
            if status >= 400 {
                let err_msg = res["error"]
                    .as_str()
                    .unwrap_or("Custom map step dispatch rejected by RCS")
                    .to_owned();
                if status == 400 {
                    m.status = "FAILED".into();
                    m.finished = Some(now());
                    m.error = Some(err_msg.clone());
                    events.push(("MISSION_FAILED", err_msg));
                } else {
                    m.status = "WAITING".into();
                    m.error = Some(err_msg);
                }
                return Ok(());
            }
            m.custom_request_id = Some(step_req_id);
            if let Some(tid) = res["task_id"].as_str() {
                m.custom_task_id = Some(tid.to_owned());
                if !m.tasks.iter().any(|x| x == tid) {
                    m.tasks.push(tid.to_owned());
                }
            }
            if m.robot.is_none() {
                m.robot = res["simulation"]["vehicle_id"]
                    .as_str()
                    .or(res["vehicle_id"].as_str())
                    .map(str::to_owned);
            }
            m.resolved = Some(step.target.code.clone());
            m.stage = "CUSTOM_STEP_MOVE".into();
            if res["queued"] == true {
                m.status = "WAITING".into();
                m.error = res["wait_reason"].as_str().map(str::to_owned);
            } else {
                m.status = "RUNNING".into();
                m.error = None;
            }
            if m.index == 0 {
                events.push((
                    "MISSION_STARTED",
                    format!("Custom map multi-step mission started ({} steps)", m.plan.steps.len()),
                ));
            }
            Ok(())
        }
        "CUSTOM_STEP_MOVE" => {
            let state = http(RCS, "GET", "/api/state", Value::Null)?;
            let task = state["tasks"].as_array().and_then(|ts| {
                ts.iter().find(|t| {
                    m.custom_task_id
                        .as_deref()
                        .is_some_and(|tid| t["id"].as_str() == Some(tid))
                        || m.custom_request_id
                            .as_deref()
                            .is_some_and(|rid| t["request_id"].as_str() == Some(rid))
                })
            });
            let Some(task) = task else {
                return Err("Waiting for custom map step task record in RCS".into());
            };
            if let Some(vid) = task["assigned_vehicle"].as_str() {
                m.robot = Some(vid.to_owned());
            }
            let st = task["status"].as_str().unwrap_or("");
            let phase = task["phase"].as_str().unwrap_or("");
            match st {
                "QUEUED" => {
                    m.status = "WAITING".into();
                    m.error = task["wait_reason"].as_str().map(str::to_owned);
                }
                "RUNNING" => {
                    m.status = "RUNNING".into();
                    m.error = None;
                }
                "COMPLETED" => {
                    m.stage = "CUSTOM_STEP_ACTION".into();
                    m.status = "RUNNING".into();
                    m.error = None;
                }
                "CANCELED" => {
                    if m.loaded {
                        attention(m, "Multi-step move cancelled while loaded; manual cargo verification required");
                        events.push(("MISSION_ATTENTION_REQUIRED", "Multi-step move cancelled while loaded".into()));
                    } else {
                        m.status = "CANCELLED".into();
                        m.finished = Some(now());
                        events.push(("MISSION_CANCELLED", "Custom map multi-step mission cancelled".into()));
                    }
                }
                "INTERRUPTED" | "FAULTED" => {
                    let msg = if phase.is_empty() {
                        "Custom map multi-step move interrupted; manual verification required"
                    } else {
                        phase
                    };
                    attention(m, msg);
                    events.push(("MISSION_ATTENTION_REQUIRED", msg.into()));
                }
                _ => {}
            }
            Ok(())
        }
        "CUSTOM_STEP_ACTION" => {
            if step.action == "NONE" {
                events.push((
                    "STEP_COMPLETED",
                    format!("Step {} waypoint {} reached", m.index + 1, step.target.code),
                ));
                m.index += 1;
                m.custom_task_id = None;
                m.custom_request_id = None;
                if m.index >= m.plan.steps.len() {
                    m.status = "COMPLETED".into();
                    m.loaded = false;
                    m.error = None;
                    m.finished = Some(now());
                    events.push(("MISSION_COMPLETED", "Custom map multi-step mission completed".into()));
                } else {
                    m.stage = "CUSTOM_DISPATCH".into();
                }
                return Ok(());
            }
            let pick = step.action == "LIFT";
            let vid = m.robot.clone().ok_or("Missing assigned vehicle for multi-step handshake")?;
            let (canon_station, _) = custom_station_code_and_tag(&step.target.code);
            let cmd_id = format!("{}-S{}-{}", m.id, m.index + 1, if pick { "PICK" } else { "DROP" });
            let (code, body) = http_response(
                workflow::ECS,
                "POST",
                "/api/map-handshake",
                json!({
                    "command_id": cmd_id,
                    "job_id": m.id,
                    "vehicle_id": vid,
                    "station": canon_station,
                    "action": if pick { "PICK" } else { "DROP" },
                    "vehicle_loaded": m.loaded,
                }),
            )?;
            if code == 409 {
                m.status = "WAITING".into();
                m.error = Some(
                    body["error"]
                        .as_str()
                        .unwrap_or("Waiting for ECS station readiness / interlocks")
                        .to_owned(),
                );
                return Ok(());
            }
            if code >= 400 {
                let err_msg = body["error"].as_str().unwrap_or("ECS handshake failed").to_owned();
                attention(m, &err_msg);
                events.push(("MISSION_ATTENTION_REQUIRED", err_msg));
                return Ok(());
            }
            if body["interaction"]["status"].as_str() == Some("COMPLETED") {
                m.loaded = pick;
                m.error = None;
                events.push((
                    "STEP_COMPLETED",
                    format!(
                        "Step {} {} completed at {}",
                        m.index + 1,
                        if pick { "LIFT" } else { "DROP" },
                        canon_station
                    ),
                ));
                m.index += 1;
                m.custom_task_id = None;
                m.custom_request_id = None;
                if m.index >= m.plan.steps.len() {
                    m.status = "COMPLETED".into();
                    m.loaded = false;
                    m.finished = Some(now());
                    events.push(("MISSION_COMPLETED", "Custom map multi-step mission completed".into()));
                } else {
                    m.stage = "CUSTOM_DISPATCH".into();
                }
            } else {
                m.status = "WAITING".into();
                m.error = Some(
                    body["interaction"]["phase"]
                        .as_str()
                        .unwrap_or("Waiting for ECS handshake completion")
                        .to_owned(),
                );
            }
            Ok(())
        }
        _ => Ok(()),
    }
}
fn cancel(m: &mut Mission, events: &mut Vec<(&'static str, String)>) -> Result<(), String> {
    if m.custom_map_version.is_some() {
        let Some(tid) = m.custom_task_id.clone() else {
            if m.loaded {
                attention(m, "Custom map mission cancelled while loaded; manual cargo verification required");
                events.push(("MISSION_ATTENTION_REQUIRED", "Cancelled while loaded".into()));
            } else {
                m.status = "CANCELLED".into();
                m.finished = Some(now());
                events.push(("MISSION_CANCELLED", "Cancelled before custom map dispatch".into()));
            }
            return Ok(());
        };
        let _ = http_response(RCS, "POST", &format!("/api/cancel/{tid}"), json!({}));
        let state = http(RCS, "GET", "/api/state", Value::Null)?;
        if let Some(task) = state["tasks"]
            .as_array()
            .and_then(|ts| ts.iter().find(|t| t["id"].as_str() == Some(tid.as_str())))
        {
            match task["status"].as_str().unwrap_or("") {
                "CANCELED" => {
                    m.status = "CANCELLED".into();
                    m.finished = Some(now());
                    events.push(("MISSION_CANCELLED", "Custom map mission cancelled".into()));
                    return Ok(());
                }
                "COMPLETED" => {
                    m.status = "COMPLETED".into();
                    m.loaded = false;
                    m.finished = Some(now());
                    events.push(("MISSION_COMPLETED", "Custom map mission already completed".into()));
                    return Ok(());
                }
                "INTERRUPTED" | "FAULTED" => {
                    let msg = task["phase"]
                        .as_str()
                        .unwrap_or("Custom map cancellation requires manual confirmation");
                    attention(m, msg);
                    events.push(("MISSION_ATTENTION_REQUIRED", msg.into()));
                    return Ok(());
                }
                _ => {}
            }
        }
        if now().saturating_sub(m.cancel_at.unwrap_or(now())) > 60000 {
            attention(m, "Custom map cancellation timed out; manual confirmation required");
            events.push((
                "MISSION_ATTENTION_REQUIRED",
                "Custom map cancellation timed out".into(),
            ));
        }
        return Ok(());
    }
    if m.robot.is_none() {
        m.status = "CANCELLED".into();
        m.finished = Some(now());
        events.push(("MISSION_CANCELLED", "Cancelled before assignment".into()));
        return Ok(());
    }
    if now().saturating_sub(m.cancel_at.unwrap_or(now())) > 60000 {
        attention(
            m,
            "Cancellation could not be verified in 60 seconds; resources retained",
        );
        return Ok(());
    }
    let state = http(RCS, "GET", "/api/state", Value::Null)?;
    let tasks: Vec<_> = state["tasks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| {
            t["job_id"] == m.id
                && !matches!(
                    t["status"].as_str(),
                    Some("COMPLETED" | "CANCELED" | "FAILED")
                )
        })
        .collect();
    let drain: Vec<_> = if m.cancel.as_deref() == Some("SAFE") {
        tasks
            .iter()
            .filter(|t| matches!(t["status"].as_str(), Some("RUNNING" | "DISPATCHING")))
            .map(|t| t["id"].clone())
            .collect()
    } else {
        vec![]
    };
    http(
        RCS,
        "POST",
        "/api/job-cancel",
        json!({"job_id":m.id,"drain_tasks":drain}),
    )?;
    if m.cancel.as_deref() == Some("FORCE") {
        http(
            workflow::ECS,
            "POST",
            "/api/interactions/cancel-job",
            json!({"job_id":m.id}),
        )?;
    }
    for t in &tasks {
        if m.cancel.as_deref() == Some("FORCE") || t["status"] == "QUEUED" {
            let _ = http(
                RCS,
                "POST",
                &format!("/api/cancel/{}", t["id"].as_str().unwrap()),
                json!({}),
            );
        }
    }
    if !tasks.is_empty() {
        return Err("Cancellation waiting for current movement to stop/finish".into());
    }
    let equipment = http(workflow::ECS, "GET", "/api/equipment", Value::Null)?;
    for op in equipment["interactions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|o| o["job_id"] == m.id)
    {
        match op["status"].as_str().unwrap_or("") {
            "COMPLETED" => {
                if op["command_id"] == format!("{}-action-{}", m.id, m.index) {
                    m.loaded = op["action"] == "PICK";
                }
            }
            "CANCELED" | "FAILED" | "TIMED_OUT" | "INTERRUPTED" => {
                attention(
                    m,
                    "Equipment result uncertain during cancellation; manual review required",
                );
                return Ok(());
            }
            _ => return Err("SAFE cancellation waiting for current equipment action".into()),
        }
    }
    if m.loaded {
        attention(
            m,
            "Cancellation stopped with cargo loaded; manual review required",
        );
        return Ok(());
    }
    http(RCS, "POST", "/api/job-unlock", json!({"job_id":m.id}))?;
    m.status = "CANCELLED".into();
    m.finished = Some(now());
    events.push((
        "MISSION_CANCELLED",
        "Cancellation verified; resources released".into(),
    ));
    Ok(())
}
pub fn start(role: &str) -> Result<(), String> {
    if role == "central" {
        if !file("api-clients.json").exists() {
            write_atomic(
                "api-clients.json",
                &Config {
                    clients: vec![Client {
                        client_id: "local-demo".into(),
                        api_key: format!("{}{}", uid(), uid()),
                        callback_url: None,
                        callback_secret: format!("{}{}", uid(), uid()),
                    }],
                },
            )?;
        }
        config()?;
    }
    if role != "wcs" {
        return Ok(());
    }
    let mut s: Store = match fs::read(file("missions-v1.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Store::default(),
        Err(e) => return Err(e.to_string()),
    };
    // A restarted simulator loses vehicle-local state. Never infer that old motion or
    // equipment completed. Keep ownership and require internal review of active plans.
    for i in 0..s.missions.len() {
        if !terminal(&s.missions[i])
            && s.missions[i].robot.is_some()
            && s.missions[i].status != "ATTENTION_REQUIRED"
            && s.missions[i].status != "REVIEWING"
        {
            attention(&mut s.missions[i],"WCS restarted; verify vehicle, equipment and reservations before internal recovery");
            let m = s.missions[i].clone();
            emit(
                &mut s,
                &m,
                "MISSION_ATTENTION_REQUIRED",
                "Restart requires manual review",
            );
        }
    }
    if !save(&mut s) {
        return Err("Could not persist v1 startup state".into());
    }
    let shared = Arc::new(Mutex::new(s));
    let _ = STATE.set(shared.clone());
    let worker = shared.clone();
    thread::spawn(move || loop {
        thread::sleep(Duration::from_millis(500));
        let indexes = {
            let s = worker.lock().unwrap();
            if s.storage_error.is_some() {
                continue;
            }
            let mut indexes: Vec<_> = (0..s.missions.len()).collect();
            indexes.sort_by_key(|i| {
                (
                    std::cmp::Reverse(s.missions[*i].plan.priority),
                    s.missions[*i].created,
                )
            });
            indexes
        };
        for i in indexes {
            let (before, excluded) = {
                let s = worker.lock().unwrap();
                if s.storage_error.is_some() {
                    break;
                }
                // A higher-priority queued plan keeps first claim on its candidate
                // set even if a robot becomes free midway through this cycle.
                // Other candidate sets can still run; active missions are not preempted.
                let mut excluded = std::collections::HashSet::new();
                for (j, m) in s.missions.iter().enumerate().filter(|(j, m)| {
                    m.stage == "ASSIGN"
                        && m.status == "CREATED"
                        && (m.plan.priority > s.missions[i].plan.priority
                            || (m.plan.priority == s.missions[i].plan.priority && *j < i))
                }) {
                    let _ = j;
                    if m.plan.robot_ids.is_empty() {
                        excluded.extend(crate::fleet_config::active_vehicles().into_iter().map(|v| v.vehicle_id));
                    } else {
                        excluded.extend(m.plan.robot_ids.iter().cloned());
                    }
                }
                (s.missions[i].clone(), excluded)
            };
            if terminal(&before) || before.status == "ATTENTION_REQUIRED" {
                continue;
            }
            let mut m = before.clone();
            let mut events = vec![];
            match advance(&mut m, &mut events, &excluded) {
                Ok(()) => {
                    if m.status != "ATTENTION_REQUIRED" {
                        m.error = None;
                    }
                }
                Err(e) => m.error = Some(e),
            }
            let mut s = worker.lock().unwrap();
            if serde_json::to_vec(&s.missions[i]).unwrap() != serde_json::to_vec(&before).unwrap() {
                let current = &s.missions[i];
                if current.cancel.is_some() && before.cancel.is_none() {
                    // Keep evidence from any in-flight action, but let cancellation
                    // win over the late result and prevent the next normal step.
                    m.cancel = current.cancel.clone();
                    m.cancel_at = current.cancel_at;
                    m.cancel_reason = current.cancel_reason.clone();
                    m.reviews = current.reviews.clone();
                    m.attention_since = current.attention_since;
                    if m.status != "COMPLETED" {
                        m.status = "CANCELLING".into();
                        m.finished = None;
                        events.retain(|(kind, _)| *kind != "MISSION_COMPLETED");
                        if before.status == "REVIEWING" {
                            events.retain(|(kind, _)| {
                                !matches!(*kind, "MISSION_REVIEW_COMPLETED" | "MISSION_WAITING")
                            });
                        }
                    }
                } else {
                    continue;
                }
            }
            if m.status == "ATTENTION_REQUIRED" && before.status != "ATTENTION_REQUIRED" {
                events.push((
                    "MISSION_ATTENTION_REQUIRED",
                    m.error.clone().unwrap_or_default(),
                ));
            }
            // Ordinary upstream waits must not keep rewriting timestamps on every tick.
            if serde_json::to_vec(&m).unwrap() != serde_json::to_vec(&before).unwrap()
                || !events.is_empty()
            {
                m.updated = now();
                for (kind, msg) in events {
                    emit(&mut s, &m, kind, &msg);
                }
                s.missions[i] = m;
                if !save(&mut s) {
                    break;
                }
            }
        }
    });
    thread::spawn(move || deliver_loop(shared));
    Ok(())
}
fn signature(raw: &str, secret: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(raw.as_bytes());
    mac.finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn deliver_loop(shared: Shared<Store>) {
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
        .expect("TLS HTTP client");
    loop {
        thread::sleep(Duration::from_millis(250));
        let cfg = match config() {
            Ok(c) => c,
            Err(_) => continue,
        };
        let item = {
            let mut s = shared.lock().unwrap();
            if s.storage_error.is_some() {
                continue;
            }
            let next = s.deliveries.iter().position(|d| {
                matches!(d.status.as_str(), "PENDING" | "UNCONFIGURED")
                    && d.next_at <= now()
                    && cfg
                        .clients
                        .iter()
                        .any(|c| c.client_id == d.client && c.callback_url.is_some())
            });
            if let Some(i) = next {
                let d = &mut s.deliveries[i];
                d.status = "PENDING".into();
                d.attempts += 1;
                // Save the attempt before network I/O. A crash may duplicate delivery,
                // but cannot drop the event. Receivers deduplicate the stable eventId.
                d.next_at = now() + 15000;
                let copy = d.clone();
                if save(&mut s) {
                    Some((i, copy))
                } else {
                    None
                }
            } else {
                None
            }
        };
        let Some((i, d)) = item else {
            continue;
        };
        let cfg = cfg
            .clients
            .iter()
            .find(|c| c.client_id == d.client)
            .unwrap();
        let result = client
            .post(cfg.callback_url.as_ref().unwrap())
            .header("Content-Type", "application/json")
            .header("X-Signature", signature(&d.raw, &cfg.callback_secret))
            .body(d.raw.clone())
            .send();
        let mut s = shared.lock().unwrap();
        let event = &mut s.deliveries[i];
        let (status, ack) = match result {
            Ok(r) => (Some(r.status().as_u16()), r.status().is_success()),
            Err(_) => (None, false),
        };
        event.receipts.push(
            json!({"attempt":d.attempts,"at":iso(now()),"httpStatus":status,"acknowledged":ack}),
        );
        if ack {
            event.status = "DELIVERED".into();
        } else if d.attempts >= 5 {
            event.status = "DEAD_LETTER".into();
        } else {
            event.next_at = now() + [1000, 5000, 30000, 120000][(d.attempts - 1) as usize];
        }
        save(&mut s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signatures_use_raw_body() {
        assert_eq!(
            signature("The quick brown fox jumps over the lazy dog", "key"),
            "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8"
        );
        assert_ne!(signature("{}", "key"), signature("{ }", "key"));
    }
    #[test]
    fn loaded_missions_cannot_release_the_vehicle() {
        let p:Plan=serde_json::from_value(json!({"missionCode":"X","steps":[{"target":{"type":"NODE","code":"A"},"action":"LIFT"}]})).unwrap();
        assert_eq!(validate(&p).unwrap_err().0, 422);
    }
    #[test]
    fn custom_map_multistep_validation_enforces_cargo_rules() {
        let stations = json!({
            "graph": { "nodes": { "1": {}, "11": {}, "12": {}, "13": {} } },
            "stations": {
                "by_tag": {
                    "1": {"code": "TAG_1", "name": "TAG_1"},
                    "11": {"code": "TAG_11", "name": "TAG_11"},
                    "12": {"code": "TAG_12", "name": "TAG_12"},
                    "13": {"code": "TAG_13", "name": "TAG_13"}
                }
            }
        });
        // Valid 3-step: waypoint NONE -> LIFT -> DROP
        let p3: Plan = serde_json::from_value(json!({
            "missionCode": "MS-3",
            "steps": [
                {"target": {"type": "NODE", "code": "TAG_1"}, "action": "NONE"},
                {"target": {"type": "NODE", "code": "TAG_11"}, "action": "LIFT"},
                {"target": {"type": "NODE", "code": "TAG_12"}, "action": "DROP"}
            ]
        })).unwrap();
        assert!(validate_custom_map(&p3, &stations).is_ok());

        // Valid 4-step: LIFT -> DROP -> LIFT -> DROP
        let p4: Plan = serde_json::from_value(json!({
            "missionCode": "MS-4",
            "steps": [
                {"target": {"type": "NODE", "code": "TAG_11"}, "action": "LIFT"},
                {"target": {"type": "NODE", "code": "TAG_12"}, "action": "DROP"},
                {"target": {"type": "NODE", "code": "TAG_12"}, "action": "LIFT"},
                {"target": {"type": "NODE", "code": "TAG_13"}, "action": "DROP"}
            ]
        })).unwrap();
        assert!(validate_custom_map(&p4, &stations).is_ok());

        // Reject double LIFT (409)
        let double_lift: Plan = serde_json::from_value(json!({
            "missionCode": "MS-BAD1",
            "steps": [
                {"target": {"type": "NODE", "code": "TAG_11"}, "action": "LIFT"},
                {"target": {"type": "NODE", "code": "TAG_12"}, "action": "LIFT"},
                {"target": {"type": "NODE", "code": "TAG_13"}, "action": "DROP"}
            ]
        })).unwrap();
        assert_eq!(validate_custom_map(&double_lift, &stations).unwrap_err().0, 409);

        // Reject ending loaded (422)
        let ends_loaded: Plan = serde_json::from_value(json!({
            "missionCode": "MS-BAD2",
            "steps": [
                {"target": {"type": "NODE", "code": "TAG_1"}, "action": "NONE"},
                {"target": {"type": "NODE", "code": "TAG_11"}, "action": "LIFT"}
            ]
        })).unwrap();
        assert_eq!(validate_custom_map(&ends_loaded, &stations).unwrap_err().0, 422);
    }
}
