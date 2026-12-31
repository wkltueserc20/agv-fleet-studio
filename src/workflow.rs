//! First-stage workflow orchestration and simulated equipment handshakes.
use super::*;
mod cancel;
mod limits;
mod attention;
pub mod continuation;
pub mod recovery;

pub const WCS: u16 = 8215;
pub const ECS: u16 = 8216;
static JOBS: OnceLock<Shared<Jobs>> = OnceLock::new();
static EQUIPMENT: OnceLock<Shared<Equipment>> = OnceLock::new();

#[derive(Clone, Serialize, Deserialize)]
pub struct VehicleLock {
    pub job_id: String,
    pub vehicle_id: String,
    pub at: u64,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct JobCancellation {
    pub job_id: String,
    pub at: u64,
    pub released_at: Option<u64>,
    #[serde(default)] pub drain_tasks: Vec<String>,
}
pub fn canceled(state: &RcsState, job: &str) -> bool {
    state.job_cancellations.iter().any(|item|item.job_id==job)
}
pub fn cancel_barrier(s: &Shared<RcsState>, r: &Request) -> Response {
    if r.source!="wcs" {return error(403,"僅供 WCS 取消協調");}
    let v:Value=match parse(r){Ok(v)=>v,Err(e)=>return e};
    let Some(job)=v["job_id"].as_str().filter(|id|!id.is_empty()&&id.len()<=120)else{return error(400,"job_id 必填");};
    let mut s=s.lock().unwrap();
    if s.storage_error.is_some(){return error(503,"RCS 儲存異常，取消屏障尚未確認");}
    if let Some(fence)=s.job_cancellations.iter().find(|f|f.job_id==job){return ok(json!({"job_id":job,"fence":fence,"duplicate":true}));}
    if s.job_cancellations.len()>=10000{return error(409,"取消紀錄達上限");}
    let drain_tasks:Vec<String>=match v.get("drain_tasks") {Some(value)=>match serde_json::from_value(value.clone()){Ok(v)=>v,Err(_)=>return error(400,"Invalid drain_tasks")},None=>vec![]};
    if drain_tasks.len()>1 || drain_tasks.iter().any(|id|!s.tasks.iter().any(|t|t.id==*id&&t.job_id.as_deref()==Some(job)&&t.kind=="MOVE"&&matches!(t.status.as_str(),"RUNNING"|"DISPATCHING"))) {
        return error(409,"Only the already executing MOVE may drain during SAFE cancellation");
    }
    s.job_cancellations.push(JobCancellation{job_id:job.into(),at:now(),released_at:None,drain_tasks});save(&mut s);
    if s.storage_error.is_some(){return error(503,"取消屏障保存失敗");}
    ok(json!({"job_id":job,"fenced":true}))
}

pub fn eligible(state: &RcsState, task: &Task, car: &Value) -> bool {
    if car["battery_percent"].as_f64()==Some(0.0){return false;}
    if task.charge_move {
        return state.charging.owns_move(task,car) && readiness::condition(car,false).is_none();
    }
    !task.job_id.as_deref().is_some_and(|job|canceled(state,job))
        && readiness::condition(car,task.allow_loaded).is_none()
        && (task.job_id.is_some() || !state.charging.blocked_new(car))
        && task.requested_vehicle.as_deref().is_none_or(|id| car["vehicle_id"] == id)
        && state.job_locks.iter().all(|lock| {
            car["vehicle_id"] != lock.vehicle_id || task.job_id.as_deref() == Some(&lock.job_id)
        })
}

pub fn vehicle_lock(s: &Shared<RcsState>, r: &Request, release: bool) -> Response {
    if r.source != "wcs" {return error(403,"僅供 WCS 作業協調使用（本機來源標頭非正式認證）");}
    let value: Value = match parse(r) { Ok(v) => v, Err(e) => return e };
    let Some(job) = value["job_id"].as_str().filter(|id| !id.is_empty() && id.len() <= 120) else {
        return error(400, "job_id 必填");
    };
    let fleet = fleet_states();
    let mut state = s.lock().unwrap();
    if !release && state.maps.custom_map_id().is_some() {return error(409,"場域地圖模式暫停舊版 WCS 車輛鎖定。");}
    if state.storage_error.is_some() { return error(503, "RCS 儲存異常"); }
    if release {
        let Some(lock) = state.job_locks.iter().find(|l| l.job_id == job).cloned() else {
            return ok(json!({"released":true,"duplicate":true}));
        };
        let safe = fleet.iter().any(|v| v["vehicle_id"] == lock.vehicle_id && fleet_health::fresh(v) && fleet_health::session_matches(&state,v)
            && heartbeat::ready(&state,v)
            && v["execution_fault"].is_null()
            && readiness::condition(v,false).is_none()
            && v["active"].is_null() && v["pending_callbacks"] == 0)
            && !state.roads.leases.iter().any(|l| l.vehicle_id == lock.vehicle_id)
            && !state.traffic.leases.iter().any(|l| l.vehicle_id == lock.vehicle_id)
            && !state.tasks.iter().any(|t| t.job_id.as_deref() == Some(job)
                && !matches!(t.status.as_str(), "COMPLETED" | "CANCELED" | "FAILED"));
        if !safe { return error(409, "尚有任務、回報或未確認道路預約，保留作業用車"); }
        state.job_locks.retain(|l| l.job_id != job);
        if let Some(fence)=state.job_cancellations.iter_mut().find(|f|f.job_id==job){fence.released_at.get_or_insert(now());}
        save(&mut state);
        if state.storage_error.is_some() { return error(503, "解除鎖定儲存失敗"); }
        return ok(json!({"released":true}));
    }
    if canceled(&state,job){return error(409,"作業正在取消，不再鎖定新車輛");}
    if let Some(lock) = state.job_locks.iter().find(|l| l.job_id == job) {
        return ok(json!({"vehicle_id":lock.vehicle_id,"duplicate":true}));
    }
    let from = value["from"].as_str().and_then(node);
    let Some(from) = from else { return error(400, "無效起點"); };
    if value["requested_vehicle"].as_str().is_some_and(|id| vehicle_port(id).is_none()) {
        return error(400, "未知車號");
    }
    let mut available: Vec<&Value> = fleet.iter().filter(|v| {
        let id = v["vehicle_id"].as_str().unwrap_or("");
        fleet_health::movement_ready(&state,v)
            && readiness::condition(v,false).is_none()
            && !state.charging.blocked_new(v)
            && value["requested_vehicle"].as_str().is_none_or(|requested| requested == id)
            && !state.job_locks.iter().any(|l| l.vehicle_id == id)
            && !state.roads.leases.iter().any(|l| l.vehicle_id == id)
            && !state.traffic.leases.iter().any(|l| l.vehicle_id == id)
            && !state.tasks.iter().any(|t| t.assigned_vehicle.as_deref() == Some(id)
                && matches!(t.status.as_str(), "RUNNING" | "DISPATCHING"))
    }).collect();
    available.sort_by(|a,b| {
        let distance = |v: &Value| (v["x"].as_f64().unwrap_or(0.)-from.0).powi(2)
            + (v["y"].as_f64().unwrap_or(0.)-from.1).powi(2);
        distance(a).partial_cmp(&distance(b)).unwrap_or(std::cmp::Ordering::Equal)
    });
    let Some(car) = available.first() else { return error(409, "等待可用且未被其他作業鎖定的車輛"); };
    let id = car["vehicle_id"].as_str().unwrap().to_string();
    state.job_locks.push(VehicleLock { job_id:job.into(),vehicle_id:id.clone(),at:now() });
    save(&mut state);
    if state.storage_error.is_some() { return error(503, "作業用車鎖定儲存失敗"); }
    ok(json!({"vehicle_id":id,"duplicate":false}))
}

#[derive(Clone, Serialize, Deserialize)]
struct Job {
    id: String, request_id: String, from: String, to: String,
    requested_vehicle: Option<String>, vehicle_id: Option<String>,
    status: String, step: String, paused: bool, loaded: bool,
    created_at: u64, updated_at: u64, wait_reason: Option<String>,
    task_ids: Vec<String>, events: Vec<Value>,
    #[serde(default)] cancel_requested_at: Option<u64>,
    #[serde(default)] cancel_deadline_at: Option<u64>,
    #[serde(default)] canceled_at: Option<u64>,
    #[serde(default)] cancel_reason: Option<String>,
    #[serde(default)] cancel_phase: Option<String>,
    #[serde(default)] cancel_requires_review: bool,
    #[serde(default)] cancel_evidence: Value,
    #[serde(default)] cancel_verify_since: Option<u64>,
    #[serde(default)] recovery: Option<recovery::Recovery>,
    #[serde(default)] continuations: Vec<continuation::Attempt>,
    #[serde(default)] timeout_policy: limits::WcsPolicy,
    #[serde(default)] wait_started_at: Option<u64>,
    #[serde(default)] wait_deadline_at: Option<u64>,
    #[serde(default)] alarm: Option<limits::Alarm>,
    #[serde(default)] attention_since: Option<u64>,
    #[serde(default)] created_by: Option<String>,
    #[serde(default)] canceled_by: Option<String>,
}
#[derive(Default, Serialize, Deserialize)]
struct Jobs {
    #[serde(default)]
    attention_policy: attention::Policy,
    #[serde(default)]
    attention_claims: std::collections::BTreeMap<String, attention::ClaimRecord>,
    #[serde(default)]
    attention_logs: Vec<attention::NoticeLog>,
    #[serde(default)]
    policy: limits::WcsPolicy,
    jobs: Vec<Job>,
    #[serde(skip)]
    storage_error: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
struct Device {
    id: String, material_ready: bool, can_receive: bool, fault: bool, auto_complete: bool,
    #[serde(default)] custom_signals: std::collections::BTreeMap<String, bool>,
    #[serde(default)] numeric_signals: std::collections::BTreeMap<String, f64>,
}
#[derive(Clone, Serialize, Deserialize)]
struct Interaction {
    command_id: String, job_id: String, vehicle_id: String, station: String, action: String,
    status: String, requested_at: u64, allowed_at: Option<u64>, completed_at: Option<u64>,
    phase: String,
    #[serde(default)] canceled_at: Option<u64>,
    #[serde(default)] timeout_policy: limits::EcsPolicy,
    #[serde(default)] allow_deadline_at: Option<u64>,
    #[serde(default)] completion_deadline_at: Option<u64>,
    #[serde(default)] alarm: Option<limits::Alarm>,
}
#[derive(Default, Serialize, Deserialize)]
struct Equipment {
    #[serde(default)] policy: limits::EcsPolicy,
    #[serde(default)] reconciliations: Vec<recovery::Receipt>,
    #[serde(default)] confirmed_results: Vec<continuation::Review>,
    #[serde(default)] canceled_jobs: Vec<String>,
    devices: Vec<Device>, interactions: Vec<Interaction>, #[serde(skip)] storage_error: Option<String>,
}
fn path(name: &str) -> PathBuf { db_path().with_file_name(name) }
fn equipment_station(id: &str) -> bool {
    node(id).is_some() && matches!(navigation::station_meta(id).1,"machine"|"warehouse")
}
fn persist<T: Serialize>(name: &str, state: &T) -> Result<(), String> {
    let p=path(name);
    fs::create_dir_all(p.parent().unwrap()).map_err(|e|e.to_string())?;
    let temporary=p.with_extension("tmp");
    let payload=serde_json::to_vec_pretty(state).map_err(|e|e.to_string())?;
    fs::write(&temporary,&payload).map_err(|e|e.to_string())?;
    let mut last_err = None;
    for attempt in 0..4 {
        match fs::rename(&temporary,&p) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = Some(e.to_string());
                if attempt < 3 {
                    thread::sleep(Duration::from_millis(60 * (attempt + 1) as u64));
                }
            }
        }
    }
    Err(last_err.unwrap_or_else(|| "persist rename failed".into()))
}
fn save_jobs(state: &mut Jobs) { state.storage_error=persist("wcs.json",state).err(); }
fn save_equipment(state: &mut Equipment) { state.storage_error=persist("ecs.json",state).err(); }
fn read<T: for<'a> Deserialize<'a> + Default>(name: &str) -> Result<T,String> {
    match fs::read(path(name)) {
        Ok(bytes)=>serde_json::from_slice(&bytes).map_err(|e|format!("{name}: {e}")),
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(T::default()),
        Err(e)=>Err(e.to_string()),
    }
}
fn change(job: &mut Job, step: &str, reason: &str) {
    job.step=step.into(); job.status=if step=="DONE" {"COMPLETED"} else {"RUNNING"}.into();
    job.wait_reason=None; job.updated_at=now();
    limits::enter(job,step);
    job.events.push(json!({"at":now(),"step":step,"message":reason}));
}
fn wait(job: &mut Job, reason: String) { job.status="WAITING".into();job.wait_reason=Some(reason);job.updated_at=now(); }
fn interrupt(job: &mut Job, reason: &str) {
    job.status="INTERRUPTED".into();job.wait_reason=Some(reason.into());job.updated_at=now();
    job.events.push(json!({"at":now(),"step":job.step,"message":reason}));
}

pub fn start(role: &str) -> Result<(),String> {
    if role=="wcs" {
        let mut state: Jobs=read("wcs.json")?;
        for job in &mut state.jobs {
            if job.status=="RESUMING" {
                job.paused=false;job.events.push(json!({"at":now(),"step":job.step,"message":"WCS 重啟，繼續核對人工接續要求與交接收據，不重做取放料"}));
            } else if job.status=="RECOVERING" {
                job.paused=false;
                job.events.push(json!({"at":now(),"step":job.step,"message":"WCS 重啟，繼續核對人工復歸收據，不恢復原搬運作業"}));
            } else if job.cancel_requested_at.is_some() && job.status=="CANCELING" {
                job.paused=false;
                job.events.push(json!({"at":now(),"step":job.step,"message":"WCS 重啟，繼續確認取消結果，不恢復正常流程"}));
            } else if !matches!(job.status.as_str(),"COMPLETED"|"CANCELED"|"INTERRUPTED") && job.vehicle_id.is_some() {
                interrupt(job,"WCS 已重啟：保留用車與進度，需人工確認，不重做取放料");
            }
        }
        for job in &mut state.jobs{attention::track(job);}
        save_jobs(&mut state);
        if let Some(e)=&state.storage_error {return Err(e.clone());}
        let state=Arc::new(Mutex::new(state)); let _=JOBS.set(state.clone());
        thread::spawn(move||loop {
            thread::sleep(Duration::from_millis(500));
            let jobs={let s=state.lock().unwrap(); if s.storage_error.is_some(){continue;} s.jobs.clone()};
            let busy_vehicles: std::collections::HashSet<String> = jobs
                .iter()
                .filter(|j| !matches!(j.status.as_str(), "COMPLETED" | "CANCELED"))
                .filter_map(|j| j.vehicle_id.clone())
                .collect();
            let custom_ver = operating_custom_map();
            for mut job in jobs {
                if matches!(job.status.as_str(),"COMPLETED"|"CANCELED"|"INTERRUPTED"){continue;}
                if job.status=="RECOVERING"{recovery::advance(&mut job);}
                else if job.cancel_requested_at.is_some(){cancel::advance(&mut job);}
                else if job.status=="RESUMING"{continuation::advance(&mut job);}
                else {
                    limits::monitor(&mut job);
                    if job.status!="INTERRUPTED"&&!job.paused {
                        if let Some(vid) = custom_ver {
                            if !is_map_task_id(&job.id) {
                                step_custom_map(&mut job, vid, &busy_vehicles);
                            }
                        } else {
                            step(&mut job);
                        }
                    }
                }
                let mut s=state.lock().unwrap();
                if let Some(current)=s.jobs.iter_mut().find(|j|j.id==job.id) {
                    // A cancel arriving during an HTTP operation must survive
                    // the worker's older snapshot; its next turn only cancels.
                    if current.cancel_requested_at.is_some() && job.cancel_requested_at.is_none() {
                        job.attention_since=job.attention_since.or(current.attention_since);
                        job.cancel_requested_at=current.cancel_requested_at;
                        job.cancel_deadline_at=current.cancel_deadline_at;
                        job.cancel_reason=current.cancel_reason.clone();
                        job.cancel_requires_review=current.cancel_requires_review||job.status=="INTERRUPTED";
                        job.events.extend(current.events.iter().filter(|e|e["kind"]=="CANCEL_REQUESTED").cloned());
                        if job.status=="COMPLETED" {
                            job.cancel_phase=Some("TOO_LATE".into());
                            job.wait_reason=Some("取消要求到達時，整張作業已完成，未撤銷已完成的交接".into());
                            job.events.push(json!({"at":now(),"step":job.step,"message":"取消未撤銷已完成的作業，完成結果保留"}));
                        } else {
                            job.cancel_phase=Some("REQUESTED".into());job.status="CANCELING".into();job.wait_reason=Some("已收到取消，開始協調停止與確認結果".into());
                        }
                        job.events.sort_by_key(|event|event["at"].as_u64().unwrap_or(0));
                    }
                    attention::track(&mut job);
                    job.paused=if job.cancel_requested_at.is_some(){false}else{current.paused}; *current=job;
                }
                save_jobs(&mut s);
                if s.storage_error.is_some(){break;}
            }
        });
    } else if role=="ecs" {
        let mut state: Equipment=read("ecs.json")?;
        for n in NODES.iter().filter(|n|equipment_station(n.0)) {
            if !state.devices.iter().any(|d|d.id==n.0) {
                state.devices.push(Device{id:n.0.into(),material_ready:true,can_receive:true,fault:false,auto_complete:true,custom_signals:Default::default(),numeric_signals:Default::default()});
            }
        }
        for op in &mut state.interactions {
            if matches!(op.status.as_str(),"REQUESTED"|"ALLOWED") {limits::fail_interaction(op,"ECS_RESTART","ECS 重啟，交接結果待確認","INTERRUPTED");}
        }
        save_equipment(&mut state);
        if let Some(e)=&state.storage_error {return Err(e.clone());}
        let state=Arc::new(Mutex::new(state));let _=EQUIPMENT.set(state.clone());
        thread::spawn(move||loop {
            thread::sleep(Duration::from_millis(250));let mut s=state.lock().unwrap();
            if s.storage_error.is_some(){continue;}
            let changed=limits::ecs_tick(&mut s);
            if changed {save_equipment(&mut s);}
        });
    }
    Ok(())
}

fn resolve_custom_station(input: &str) -> Option<(String, String)> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let map = http(RCS, "GET", "/api/map", Value::Null).ok()?;
    let nodes = map["graph"]["nodes"]
        .as_array()
        .or_else(|| map["nodes"].as_array())?;
    for n in nodes {
        if n["kind"].as_str() != Some("station") {
            continue;
        }
        let id = n["id"].as_str().unwrap_or("");
        let code = n["code"].as_str().unwrap_or("");
        if id.eq_ignore_ascii_case(trimmed) || (!code.is_empty() && code.eq_ignore_ascii_case(trimmed)) {
            let canonical = if !code.is_empty() { code.to_owned() } else { id.to_owned() };
            return Some((canonical, id.to_owned()));
        }
    }
    None
}

fn device_ready_custom(station: &str, pick: bool) -> Result<Result<(), String>, String> {
    let state = http(ECS, "GET", "/api/equipment", Value::Null)?;
    if !state["storage_error"].is_null() {
        return Err("ECS 儲存異常，暫停前進".into());
    }
    let Some(device) = state["devices"]
        .as_array()
        .and_then(|ds| ds.iter().find(|d| d["id"].as_str() == Some(station)))
    else {
        return Ok(Err(format!("找不到 ECS 設備 {station}")));
    };
    let fault = device["fault"].as_bool().unwrap_or(false);
    let mat = device["material_ready"].as_bool().unwrap_or(false);
    let recv = device["can_receive"].as_bool().unwrap_or(false);
    if fault {
        return Ok(Err(format!("等待 {station} 解除設備故障")));
    }
    if pick && !mat {
        return Ok(Err(format!("等待 {station} 有料信號（material_ready=true）")));
    }
    if !pick && !recv {
        return Ok(Err(format!("等待 {station} 可收料信號（can_receive=true）")));
    }
    if !pick && mat {
        return Ok(Err(format!("防疊料等待：{station} 目前已有料，等待清空後再送往放料")));
    }
    let custom_bool: std::collections::BTreeMap<String, bool> =
        serde_json::from_value(device["custom_signals"].clone()).unwrap_or_default();
    let custom_num: std::collections::BTreeMap<String, f64> =
        serde_json::from_value(device["numeric_signals"].clone()).unwrap_or_default();
    if let Some(src_val) = state["sources"]
        .as_array()
        .and_then(|arr| arr.iter().find(|s| s["station_id"].as_str() == Some(station)))
    {
        if let Ok(src_cfg) = serde_json::from_value::<crate::ecs_sources::EcsSourceConfig>(src_val.clone()) {
            let action = if pick { "PICK" } else { "DROP" };
            if let Err(reason) = crate::ecs_sources::evaluate_signals_list(
                station, action, &src_cfg.signals, mat, recv, fault, &custom_bool, &custom_num,
            ) {
                return Ok(Err(reason));
            }
        }
    }
    Ok(Ok(()))
}

fn deterministic_uuid(seed: &str) -> String {
    let mut h1: u64 = 0xcbf29ce484222325;
    let mut h2: u64 = 0x100000001b3u64.wrapping_mul(0x9e3779b97f4a7c15);
    for (i, &b) in seed.as_bytes().iter().enumerate() {
        h1 ^= b as u64;
        h1 = h1.wrapping_mul(0x100000001b3);
        h2 ^= (b as u64).wrapping_add((i as u64).wrapping_mul(31));
        h2 = h2.wrapping_mul(0x9e3779b97f4a7c15);
    }
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&h1.to_be_bytes());
    bytes[8..].copy_from_slice(&h2.to_be_bytes());
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    uuid::Uuid::from_bytes(bytes).to_string()
}

fn step_custom_map(job: &mut Job, version_id: u64, busy_vehicles: &std::collections::HashSet<String>) {
    let result = (|| -> Result<(), String> {
        match job.step.as_str() {
            "WAIT_SOURCE" => match device_ready_custom(&job.from, true)? {
                Ok(()) => change(job, "RESERVE", "ECS 來源設備與自訂互鎖皆就緒，準備鎖車"),
                Err(reason) => wait(job, reason),
            },
            "RESERVE" => {
                if let Some(req_v) = job.requested_vehicle.clone() {
                    let fleet = http(RCS, "GET", "/api/vehicles", Value::Null)?;
                    let vehicles = fleet["vehicles"].as_array().ok_or("無法讀取 RCS 車輛清單")?;
                    let ok_car = vehicles.iter().any(|v| {
                        v["vehicle_id"].as_str() == Some(req_v.as_str())
                            && v["online"] == true
                            && v["status"].as_str() != Some("MOVING")
                            && v["status"].as_str() != Some("FAULTED")
                            && !busy_vehicles.contains(&req_v)
                    });
                    if ok_car {
                        job.vehicle_id = Some(req_v.clone());
                        change(job, "TO_SOURCE", &format!("WCS 已鎖定指定用車 {req_v}，交由 RCS 派車前往取料站"));
                    } else {
                        wait(job, format!("等待指定車輛 {req_v} 上線空閒（WCS 排程等待中）"));
                    }
                } else {
                    change(job, "TO_SOURCE", "WCS 委由 RCS 依場域路網自動挑選最近可達空閒車");
                }
            }
            "TO_SOURCE" | "TO_DEST" => {
                let source = job.step == "TO_SOURCE";
                let target = if source { job.from.clone() } else { job.to.clone() };
                let req_id = deterministic_uuid(&format!("{}-{}", job.id, if source { "source" } else { "dest" }));
                let existing = http(RCS, "GET", "/api/state", Value::Null)?;
                let task = existing["tasks"]
                    .as_array()
                    .and_then(|ts| ts.iter().find(|t| t["request_id"].as_str() == Some(req_id.as_str())))
                    .cloned();
                if let Some(task) = task {
                    let tid = task["id"].as_str().unwrap_or("").to_owned();
                    if !tid.is_empty() && !job.task_ids.contains(&tid) {
                        job.task_ids.push(tid.clone());
                    }
                    if job.vehicle_id.is_none() {
                        if let Some(av) = task["assigned_vehicle"].as_str() {
                            job.vehicle_id = Some(av.to_owned());
                        }
                    }
                    match task["status"].as_str().unwrap_or("") {
                        "COMPLETED" => change(
                            job,
                            if source { "PICK" } else { "DROP" },
                            &format!("RCS 已確認車輛抵達 {target}，交由 ECS 執行設備握手"),
                        ),
                        "CANCELED" | "FAILED" | "INTERRUPTED" => {
                            let note = task["note"]
                                .as_str()
                                .or(task["phase"].as_str())
                                .unwrap_or("RCS 移動子任務中止");
                            interrupt(job, &format!("RCS 子任務 {tid} 異常：{note}"));
                        }
                        _ => {
                            let detail = task["wait_reason"]
                                .as_str()
                                .or(task["phase"].as_str())
                                .unwrap_or("執行中");
                            wait(job, format!("等待 RCS 移動子任務 {tid}：{detail}"));
                        }
                    }
                    return Ok(());
                }
                let vid_opt = job.vehicle_id.clone();
                if !source && vid_opt.is_none() {
                    return Err("缺少 WCS 鎖定用車".into());
                }
                let fleet = http(RCS, "GET", "/api/vehicles", Value::Null)?;
                let target_tag = resolve_custom_station(&target)
                    .map(|(_, id)| id)
                    .unwrap_or_else(|| target.clone());
                if let Some(ref vid) = vid_opt {
                    let car = fleet["vehicles"]
                        .as_array()
                        .and_then(|vs| vs.iter().find(|v| v["vehicle_id"].as_str() == Some(vid.as_str())))
                        .ok_or("等待用車即時狀態")?;
                    let cur_node = car["current_node"].as_str().unwrap_or("");
                    if car["online"] == true
                        && car["status"].as_str() != Some("MOVING")
                        && car["status"].as_str() != Some("FAULTED")
                        && (cur_node == target_tag || cur_node.eq_ignore_ascii_case(&target))
                    {
                        change(
                            job,
                            if source { "PICK" } else { "DROP" },
                            &format!("{vid} 已在目標站點 {target}，直接進入 ECS 設備握手"),
                        );
                        return Ok(());
                    }
                } else if source {
                    if let Some(car) = fleet["vehicles"].as_array().and_then(|vs| {
                        vs.iter().find(|v| {
                            let Some(vid) = v["vehicle_id"].as_str() else {
                                return false;
                            };
                            let cur_node = v["current_node"].as_str().unwrap_or("");
                            v["online"] == true
                                && v["dispatch_eligible"] == true
                                && v["loaded"] != true
                                && v["status"].as_str() != Some("MOVING")
                                && v["status"].as_str() != Some("FAULTED")
                                && !busy_vehicles.contains(vid)
                                && (cur_node == target_tag || cur_node.eq_ignore_ascii_case(&target))
                        })
                    }) {
                        if let Some(vid) = car["vehicle_id"].as_str() {
                            job.vehicle_id = Some(vid.to_owned());
                            change(
                                job,
                                "PICK",
                                &format!("{vid} 已在取料站點 {target}，直接進入 ECS 設備握手"),
                            );
                            return Ok(());
                        }
                    }
                }
                let exclude_list: Vec<String> = if source && vid_opt.is_none() {
                    busy_vehicles.iter().cloned().collect()
                } else {
                    Vec::new()
                };
                let (code, body) = http_response(
                    RCS,
                    "POST",
                    "/api/maps/move",
                    json!({
                        "version": version_id,
                        "vehicle_id": vid_opt,
                        "priority": "NORMAL",
                        "request_id": req_id,
                        "job_id": job.id,
                        "created_by": job.created_by.clone().unwrap_or_else(|| "WCS".into()),
                        "kind": "MOVE",
                        "from": "",
                        "to": target,
                        "require_empty": source,
                        "exclude_vehicles": exclude_list
                    }),
                )?;
                if code >= 400 {
                    let msg = body["error"].as_str().unwrap_or("RCS 派車拒絕").to_owned();
                    if code == 400 {
                        interrupt(job, &format!("RCS 無法規劃路徑至 {target}：{msg}"));
                    } else {
                        wait(job, format!("等待 RCS 接受移動指令：{msg}"));
                    }
                    return Ok(());
                }
                if job.vehicle_id.is_none() {
                    if let Some(av) = body["simulation"]["vehicle_id"].as_str().or(body["vehicle_id"].as_str()) {
                        job.vehicle_id = Some(av.to_owned());
                    }
                }
                if let Some(tid) = body["task_id"].as_str() {
                    if !job.task_ids.contains(&tid.to_owned()) {
                        job.task_ids.push(tid.to_owned());
                    }
                }
                let who = job.vehicle_id.as_deref().unwrap_or("RCS 選派車輛");
                wait(job, format!("WCS 已委派 RCS 移動 {who} 前往 {target}"));
            }
            "PICK" | "DROP" => {
                let pick = job.step == "PICK";
                let station = if pick { job.from.clone() } else { job.to.clone() };
                let vid = job.vehicle_id.clone().ok_or("缺少 WCS 鎖定用車")?;
                let (code, body) = http_response(
                    ECS,
                    "POST",
                    "/api/map-handshake",
                    json!({
                        "command_id": format!("{}-{}", job.id, job.step),
                        "job_id": job.id,
                        "vehicle_id": vid,
                        "station": station,
                        "action": if pick { "PICK" } else { "DROP" },
                        "vehicle_loaded": !pick
                    }),
                )?;
                if code == 409 {
                    let reason = body["error"].as_str().unwrap_or("等待 ECS 設備條件就緒").to_owned();
                    wait(job, reason);
                    return Ok(());
                }
                if code >= 400 {
                    let reason = body["error"].as_str().unwrap_or("ECS 握手失敗").to_owned();
                    return Err(reason);
                }
                if body["interaction"]["status"].as_str() == Some("COMPLETED") {
                    job.loaded = pick;
                    change(
                        job,
                        if pick { "WAIT_DEST" } else { "RELEASE" },
                        if pick {
                            "WCS 已確認 ECS 取料握手完成，檢查目的站就緒"
                        } else {
                            "WCS 已確認 ECS 放料握手完成，準備結案"
                        },
                    );
                } else {
                    wait(job, format!("等待 ECS 設備握手：{}", body["interaction"]["phase"].as_str().unwrap_or("交接中")));
                }
            }
            "WAIT_DEST" => match device_ready_custom(&job.to, false)? {
                Ok(()) => change(job, "TO_DEST", "ECS 目的設備可收料且自訂互鎖就緒，派車送往放料站"),
                Err(reason) => wait(job, reason),
            },
            "RELEASE" => {
                change(job, "DONE", "WCS 整張搬運作業（RCS 移動＋ECS 雙邊握手）已完成");
            }
            _ => interrupt(job, "未知流程步驟"),
        }
        Ok(())
    })();
    if let Err(reason) = result {
        wait(job, reason);
    }
}

fn device_ready(job: &Job, station: &str, pick: bool) -> Result<bool,String> {
    let state=http(ECS,"GET","/api/equipment",Value::Null)?;
    if !state["storage_error"].is_null(){return Err("ECS 儲存異常，暫停前進".into());}
    let device=state["devices"].as_array().and_then(|ds|ds.iter().find(|d|d["id"]==station)).ok_or("找不到機台")?;
    let ready=device["fault"]==false && device[if pick {"material_ready"}else{"can_receive"}]==true;
    let _=job;
    Ok(ready)
}
fn step(job: &mut Job) {
    if is_map_task_id(&job.id) || operating_custom_map().is_some() { return; }
    let result=(||->Result<(),String>{
        match job.step.as_str() {
            "WAIT_SOURCE" => {
                if device_ready(job,&job.from,true)? {change(job,"RESERVE","來源設備有料且無故障");}
                else {wait(job,format!("等待 {} 有料／解除故障",job.from));}
            }
            "RESERVE" => {
                let v=http(RCS,"POST","/api/job-lock",json!({"job_id":job.id,"requested_vehicle":job.requested_vehicle,"from":job.from}))?;
                job.vehicle_id=v["vehicle_id"].as_str().map(str::to_owned);change(job,"TO_SOURCE","RCS 已鎖定同一台車供整張作業使用");
            }
            "TO_SOURCE"|"TO_DEST" => {
                let source=job.step=="TO_SOURCE";
                let request_id=format!("{}-{}",job.id,if source{"source"}else{"dest"});
                let to=if source {job.from.clone()}else{job.to.clone()};
                // A car already at the requested station needs no artificial move.
                let fleet=http(RCS,"GET","/api/vehicles",Value::Null)?;
                let car=fleet["vehicles"].as_array().and_then(|vs|vs.iter().find(|v|v["vehicle_id"].as_str()==job.vehicle_id.as_deref())).ok_or("等待用車資訊")?;
                if let Some(reason)=vehicle_fault::reason(car) {
                    interrupt(job,&reason);
                    return Ok(());
                }
                if car["dispatch_code"]=="RECONNECT_REVIEW" {
                    interrupt(job,"原車重啟後位置或任務待核對，保持作業用車與預約");
                    return Ok(());
                }
                if !fleet_health::fresh(car) {return Err("原車斷線或車況過期，保留任務與作業用車".into());}
                if heartbeat::waiting(car) {return Err("等待原車心跳，保留作業用車".into());}
                if let Some((_,reason))=readiness::condition(car,job.loaded) {
                    return Err(format!("{reason}，保留作業用車"));
                }
                let existing=http(RCS,"GET","/api/state",Value::Null)?;
                let task=existing["tasks"].as_array().and_then(|ts|ts.iter().find(|t|t["request_id"]==request_id)).cloned();
                if let Some(task)=task {
                    if !job.task_ids.contains(&task["id"].as_str().unwrap_or("").to_string()) {job.task_ids.push(task["id"].as_str().unwrap().into());}
                    match task["status"].as_str().unwrap_or("") {
                        "COMPLETED"=>change(job,if source{"PICK"}else{"DROP"},"RCS 已確認移動完成，接著等待設備交接"),
                        "CANCELED"|"FAILED"|"INTERRUPTED"=>{
                            let reason = if task["dispatch_issue"].is_object() || task["execution_fault"].is_object() {
                                task["note"].as_str().unwrap_or("子任務交付異常")
                            } else {
                                "子任務中止或結果不確定"
                            };
                            interrupt(job,&format!("{reason} 保留作業用車待人工處理"));
                        },
                        _=>wait(job,format!("等待 RCS 任務 {}：{}",task["id"].as_str().unwrap_or(""),task["wait_reason"].as_str().or(task["phase"].as_str()).unwrap_or("執行中"))),
                    }
                } else if car["online"]==true && car["active"].is_null() && car["current_node"]==to && car["pending_callbacks"]==0 {
                    change(job,if source{"PICK"}else{"DROP"},"車已在交接點，不建立原地移動任務");
                } else {
                    let from=car["current_node"].as_str().ok_or("車停在路段中，等待位置確認")?;
                    let v=http(RCS,"POST","/api/tasks",json!({"request_id":request_id,"kind":"MOVE","from":from,"to":to,"requested_vehicle":job.vehicle_id,"job_id":job.id,"allow_loaded":job.loaded}))?;
                    job.task_ids.push(v["task"]["id"].as_str().ok_or("缺少 RCS 任務編號")?.into());
                    wait(job,"RCS 已建立點到點子任務".into());
                }
            }
            "PICK"|"DROP" => {
                let pick=job.step=="PICK";
                let station=if pick{&job.from}else{&job.to};
                let fleet=http(RCS,"GET","/api/vehicles",Value::Null)?;
                let car=fleet["vehicles"].as_array().and_then(|vs|vs.iter().find(|v|v["vehicle_id"].as_str()==job.vehicle_id.as_deref())).ok_or("等待原車資訊")?;
                if let Some(reason)=vehicle_fault::reason(car) {
                    interrupt(job,&reason);
                    return Ok(());
                }
                if car["dispatch_code"]=="RECONNECT_REVIEW" {
                    interrupt(job,"原車重啟，取放料結果須人工核對");
                    return Ok(());
                }
                if !fleet_health::fresh(car) || heartbeat::waiting(car) || car["current_node"]!=*station || !car["active"].is_null() || car["pending_callbacks"]!=0 {
                    return Err("等待原車恢復連線並確認停在交接點，保留作業用車".into());
                }
                if let Some((_,reason))=readiness::condition(car,!pick) {
                    return Err(format!("{reason}，暫停設備交接"));
                }
                let v=http(ECS,"POST","/api/interactions",json!({"command_id":format!("{}-{}",job.id,job.step),"job_id":job.id,"vehicle_id":job.vehicle_id,"station":if pick{&job.from}else{&job.to},"action":if pick{"PICK"}else{"DROP"}}))?;
                let op=&v["interaction"];
                match op["status"].as_str().unwrap_or("") {
                    "COMPLETED"=>{job.loaded=pick;change(job,if pick{"WAIT_DEST"}else{"RELEASE"},if pick{"ECS 已確認模擬取料完成"}else{"ECS 已確認模擬放料完成"});}
                    "INTERRUPTED"|"TIMED_OUT"|"FAILED"|"CANCELED"=>{let issue=serde_json::from_value(op["alarm"].clone()).unwrap_or_else(|_|limits::alarm("ECS_RESULT_UNCERTAIN","ECS",if pick{&job.from}else{&job.to},Some(format!("{}-{}",job.id,job.step)),"設備交接停止或結果待確認"));limits::raise(job,issue);},
                    _=>wait(job,format!("等待 ECS：{}",op["phase"].as_str().unwrap_or("設備交接"))),
                }
            }
            "WAIT_DEST" => {
                if device_ready(job,&job.to,false)? {change(job,"TO_DEST","目的設備可收料且無故障");}
                else {wait(job,format!("等待 {} 可收料／解除故障；用車保持鎖定",job.to));}
            }
            "RELEASE" => {
                http(RCS,"POST","/api/job-unlock",json!({"job_id":job.id}))?;
                change(job,"DONE","移動與模擬設備交接均完成，已解除作業用車鎖定");
            }
            _=>interrupt(job,"未知流程步驟"),
        }
        Ok(())
    })();
    if let Err(reason)=result {wait(job,reason);}
}

pub fn handler(role: &str, r: &Request) -> Response {
    if role=="wcs" {if let Some(result)=protocol::wcs_handler(r) {return result;}}
    if r.method=="GET" && r.path=="/" {return Response{code:200,body:include_str!("../web/services.html")
        .replace("__SERVICE__",role)
        .replace("<!-- APP-THEME -->",APP_THEME)
        .replace("<!-- APP-SHELL -->",&app_shell(role))
        .replace("<!-- SERVICES-THEME -->",include_str!("../web/services.css"))
        .replace("<!-- SERVICES-SCRIPT -->",include_str!("../web/services.js"))
        .replace("<!-- ATTENTION-SCRIPT -->",include_str!("../web/attention.js"))
        .into_bytes(),content_type:"text/html; charset=utf-8",extra_headers:vec![]};}
    if r.method=="GET" && r.path=="/health" {return ok(json!({"ok":true,"role":role,"mode":"simulation"}));}
    if r.method=="GET" && r.path=="/api/traces" {return ok(json!({"traces":trace_store().lock().unwrap().iter().cloned().collect::<Vec<_>>()}));}
    if r.method=="GET" && r.path=="/api/catalog" {return ok(catalog::catalog());}
    if role=="wcs" { jobs_handler(r) }else{ equipment_handler(r) }
}
fn jobs_handler(r: &Request) -> Response {
    let shared=JOBS.get().unwrap();
    if r.method=="GET" && r.path=="/api/charging-demand" {
        if r.source!="rcs"{return error(403,"僅供 RCS 判斷車輛是否空閒");}
        let pending=shared.try_lock().map_or(true,|s|s.storage_error.is_some()||s.jobs.iter().any(|job|
            job.vehicle_id.is_none() && !matches!(job.status.as_str(),"COMPLETED"|"CANCELED"|"INTERRUPTED"|"FAILED")));
        return ok(json!({"pending":pending||protocol::charging_demand()}));
    }
    if r.method=="GET"&&r.path=="/api/attention"{return ok(attention::snapshot(shared));}
    if r.method=="POST"&&r.path=="/api/attention/policy"{return attention::policy(shared,r);}
    if r.method=="POST"&&r.path=="/api/attention/claim"{return attention::claim(shared,r);}
    if r.method=="POST"&&r.path=="/api/attention/test-webhook"{return attention::test_webhook(shared);}
    if matches!(r.method.as_str(),"GET"|"POST")&&r.path=="/api/policy"{return limits::wcs_policy(shared,r);}
    if r.method=="GET" && r.path=="/api/dashboard" {
        let map_mode = if operating_custom_map().is_some() { "CUSTOM_MAP" } else { "FIXED_MAP" };
        let jobs={let s=shared.lock().unwrap();json!({"jobs":s.jobs,"policy":s.policy,"storage_error":s.storage_error})};
        let equipment=http(ECS,"GET","/api/equipment",Value::Null);
        let mut traces:Vec<Value>=trace_store().lock().unwrap().iter().map(|t|json!(t)).collect();
        if let Ok(v)=http(ECS,"GET","/api/traces",Value::Null){if let Some(items)=v["traces"].as_array(){traces.extend(items.iter().cloned());}}
        return ok(json!({"map_mode":map_mode,"jobs":jobs["jobs"],"policy":jobs["policy"],"storage_error":jobs["storage_error"],"equipment":equipment.as_ref().ok(),"equipment_error":equipment.as_ref().err(),"traffic":traces,"attention":attention::snapshot(shared)}));
    }
    if r.method=="POST" && r.path=="/api/map-switched" {
        if r.source!="rcs" { return error(403, "僅供 RCS 切換地圖同步使用"); }
        let mut s = shared.lock().unwrap();
        if s.storage_error.is_some() { return error(503, "WCS 儲存異常"); }
        let t = now();
        let mut canceled = 0usize;
        for job in s.jobs.iter_mut() {
            if is_map_task_id(&job.id) && matches!(job.status.as_str(), "QUEUED" | "WAITING") {
                job.status = "CANCELED".into();
                job.canceled_at = Some(t);
                job.wait_reason = None;
                job.wait_started_at = None;
                job.wait_deadline_at = None;
                job.attention_since = None;
                job.updated_at = t;
                job.events.push(json!({"at": t, "step": job.step, "message": "派車地圖已切換，自動取消舊地圖排隊／等待作業"}));
                canceled += 1;
            }
        }
        if canceled > 0 { save_jobs(&mut s); }
        return ok(json!({"ok": true, "canceled": canceled}));
    }
    if r.method=="POST" && matches!(r.path.as_str(), "/api/map-job-sync" | "/api/ebd-job-sync") {
        if r.source!="rcs" { return error(403, "僅供 RCS 場域作業同步使用"); }
        #[derive(Deserialize)]
        struct MapJobSync {
            job_id: String,
            request_id: String,
            from: String,
            to: String,
            #[serde(default)]
            vehicle_id: Option<String>,
            step: String,
            status: String,
            #[serde(default)]
            loaded: bool,
            #[serde(default)]
            wait_reason: Option<String>,
            message: String,
        }
        let v: MapJobSync = match parse(r) { Ok(v) => v, Err(e) => return e };
        let mut s = shared.lock().unwrap();
        if s.storage_error.is_some() { return error(503, "WCS 儲存異常"); }
        let t = now();
        if let Some(job) = s.jobs.iter_mut().find(|j| j.id == v.job_id) {
            let step_changed = job.step != v.step || job.status != v.status;
            job.step = v.step.clone();
            job.status = v.status.clone();
            if v.vehicle_id.is_some() { job.vehicle_id = v.vehicle_id; }
            job.loaded = v.loaded;
            job.wait_reason = v.wait_reason;
            job.updated_at = t;
            if v.status == "CANCELED" && job.canceled_at.is_none() { job.canceled_at = Some(t); }
            if v.status == "INTERRUPTED" && job.attention_since.is_none() { job.attention_since = Some(t); }
            if step_changed && !v.message.is_empty() {
                job.events.push(json!({"at": t, "step": v.step, "message": v.message}));
            }
            let out = job.clone();
            save_jobs(&mut s);
            return ok(json!({"job": out}));
        }
        let job = Job {
            id: v.job_id.clone(),
            request_id: v.request_id,
            from: v.from,
            to: v.to,
            requested_vehicle: v.vehicle_id.clone(),
            vehicle_id: v.vehicle_id,
            status: v.status.clone(),
            step: v.step.clone(),
            paused: false,
            loaded: v.loaded,
            created_at: t,
            updated_at: t,
            wait_reason: v.wait_reason,
            task_ids: vec![v.job_id],
            events: vec![json!({"at": t, "step": v.step, "message": v.message})],
            cancel_requested_at: None,
            cancel_deadline_at: None,
            canceled_at: (v.status == "CANCELED").then_some(t),
            cancel_reason: None,
            cancel_phase: None,
            cancel_requires_review: false,
            cancel_evidence: Value::Null,
            cancel_verify_since: None,
            recovery: None,
            continuations: vec![],
            timeout_policy: s.policy.clone(),
            wait_started_at: None,
            wait_deadline_at: None,
            alarm: None,
            attention_since: (v.status == "INTERRUPTED").then_some(t),
            created_by: Some("RCS:SYNC".into()),
            canceled_by: None,
        };
        s.jobs.push(job.clone());
        save_jobs(&mut s);
        return ok(json!({"job": job}));
    }
    if r.method=="GET" && matches!(r.path.as_str(),"/api/jobs"|"/api/state") {
        let map_mode = if operating_custom_map().is_some() { "CUSTOM_MAP" } else { "FIXED_MAP" };
        let s=shared.lock().unwrap();return ok(json!({"role":"wcs","map_mode":map_mode,"jobs":s.jobs,"policy":s.policy,"storage_error":s.storage_error}));
    }
    if r.method=="POST" && r.path=="/api/jobs" {
        #[derive(Deserialize)] struct NewJob {request_id:String,from:String,to:String,#[serde(default)]requested_vehicle:Option<String>}
        let mut n:NewJob=match parse(r){Ok(v)=>v,Err(e)=>return e};
        if n.request_id.is_empty()||n.request_id.len()>100||n.requested_vehicle.as_deref().is_some_and(|id|vehicle_port(id).is_none()) {
            return error(400,"無效作業請求");
        }
        if operating_custom_map().is_some() {
            let Some((from_code, _)) = resolve_custom_station(&n.from) else {
                return error(400, "取料站必須是現行場域地圖的有效站點");
            };
            let Some((to_code, _)) = resolve_custom_station(&n.to) else {
                return error(400, "放料站必須是現行場域地圖的有效站點");
            };
            if from_code == to_code {
                return error(400, "取料站與放料站不可相同");
            }
            if let Ok(eq) = http(ECS, "GET", "/api/equipment", Value::Null) {
                if let Some(devs) = eq["devices"].as_array() {
                    if !devs.is_empty() {
                        let has_from = devs.iter().any(|d| d["id"].as_str() == Some(from_code.as_str()));
                        let has_to = devs.iter().any(|d| d["id"].as_str() == Some(to_code.as_str()));
                        if !has_from {
                            return error(400, &format!("取料站 {from_code} 不是 ECS 機台站（例如充電站或待命點），無法建立整張搬運作業"));
                        }
                        if !has_to {
                            return error(400, &format!("放料站 {to_code} 不是 ECS 機台站（例如充電站或待命點），無法建立整張搬運作業"));
                        }
                    }
                }
            }
            n.from = from_code;
            n.to = to_code;
        } else if n.from==n.to||!equipment_station(&n.from)||!equipment_station(&n.to) {
            return error(400,"無效作業請求");
        }
        let mut s=shared.lock().unwrap();
        if s.storage_error.is_some(){return error(503,"WCS 儲存異常，無法確認作業已持久保存");}
        if let Some(job)=s.jobs.iter().find(|j|j.request_id==n.request_id) {
            return if job.from==n.from&&job.to==n.to&&job.requested_vehicle==n.requested_vehicle {ok(json!({"job":job,"duplicate":true}))}else{error(409,"相同請求編號已用於不同作業")};
        }
        if s.storage_error.is_some(){return error(503,"WCS 儲存異常");}
        if s.jobs.len()>=10000{return error(409,"作業數量達上限");}
        let actor = security::actor_label(r).or_else(|| Some("本機操作".into()));
        let actor_txt = actor.as_deref().unwrap_or("本機操作");
        let mut job=Job{id:format!("JOB-{}-{}",now(),s.jobs.len()+1),request_id:n.request_id,from:n.from,to:n.to,requested_vehicle:n.requested_vehicle,vehicle_id:None,status:"QUEUED".into(),step:"WAIT_SOURCE".into(),paused:false,loaded:false,created_at:now(),updated_at:now(),wait_reason:None,task_ids:vec![],events:vec![json!({"at":now(),"step":"WAIT_SOURCE","message":format!("介接服務已建立整張作業（操作人：{actor_txt}），等待來源設備")})],cancel_requested_at:None,cancel_deadline_at:None,canceled_at:None,cancel_reason:None,cancel_phase:None,cancel_requires_review:false,cancel_evidence:Value::Null,cancel_verify_since:None,recovery:None,continuations:vec![],timeout_policy:s.policy.clone(),wait_started_at:None,wait_deadline_at:None,alarm:None,attention_since:None,created_by:actor,canceled_by:None};
        limits::enter(&mut job,"WAIT_SOURCE");
        s.jobs.push(job.clone());save_jobs(&mut s);
        if s.storage_error.is_some(){return error(503,"作業保存失敗，請用原 request_id 重試");}
        let mut response=ok(json!({"job":job,"duplicate":false}));response.code=201;return response;
    }
    if r.method=="POST" && r.path.starts_with("/api/jobs/") && r.path.ends_with("/continue") {return continuation::request(shared,r);}
    if r.method=="POST" && r.path.starts_with("/api/jobs/") && r.path.ends_with("/recover") {
        return recovery::request(shared,r);
    }
    if r.method=="POST" && r.path.starts_with("/api/jobs/") && r.path.ends_with("/cancel") {
        return cancel::request(shared,r);
    }
    if r.method=="POST" && r.path.starts_with("/api/jobs/") && r.path.ends_with("/pause") {
        let id=r.path.trim_start_matches("/api/jobs/").trim_end_matches("/pause");
        let v:Value=match parse(r){Ok(v)=>v,Err(e)=>return e};
        let Some(paused)=v["paused"].as_bool()else{return error(400,"paused 需為布林值");};
        let mut s=shared.lock().unwrap();
        if s.storage_error.is_some(){return error(503,"WCS 儲存異常");}
        let Some(job)=s.jobs.iter_mut().find(|j|j.id==id)else{return error(404,"找不到作業");};
        if matches!(job.status.as_str(),"COMPLETED"|"CANCELED"|"CANCELING"|"RECOVERING"|"RESUMING"|"INTERRUPTED"){return error(409,"已結束、取消中或待確認作業不能恢復執行");}
        job.paused=paused;job.updated_at=now();save_jobs(&mut s);
        if s.storage_error.is_some(){return error(503,"設定保存失敗");}
        return ok(json!({"paused":paused}));
    }
    error(404,"未知 WCS API")
}
fn equipment_handler(r: &Request) -> Response {
    if r.method=="GET" && matches!(r.path.as_str(),"/api/equipment"|"/api/state") {
        let mut custom_map_mode=false;
        let mut active_map_id: u64 = 0;
        let mut active_map_name = "預設模擬地圖".to_string();
        let mut map_station_ids:Vec<String>=Vec::new();
        let mut station_labels=serde_json::Map::new();
        if let Ok(active)=http(RCS,"GET","/api/maps/active-stations",Value::Null) {
            if let Some(by_tag)=active["stations"]["by_tag"].as_object() {
                custom_map_mode=true;
                active_map_id = active["id"].as_u64().unwrap_or(0);
                active_map_name = active["name"].as_str().unwrap_or("場域地圖").to_string();
                let mut sorted: Vec<(&String, &Value)> = by_tag.iter().collect();
                sorted.sort_by_key(|(tag, _)| tag.parse::<u64>().unwrap_or(u64::MAX));
                for (tag, st) in sorted {
                    let purpose=st["purpose"].as_str().unwrap_or("");
                    if matches!(purpose,"transfer"|"machine") {
                        let code=st["code"].as_str().filter(|c|!c.is_empty()).unwrap_or(tag);
                        let label=st["label"].as_str().filter(|l|!l.is_empty()).unwrap_or(code);
                        if !code.is_empty() && !map_station_ids.iter().any(|x|x==code) {
                            map_station_ids.push(code.to_string());
                            let display = if label == code {
                                format!("{code} (Tag {tag})")
                            } else {
                                format!("{code} · {label} (Tag {tag})")
                            };
                            station_labels.insert(code.to_string(),json!(display));
                        }
                    }
                }
            }
        }
        let mut s=EQUIPMENT.get().unwrap().lock().unwrap();
        let view_devices:Vec<Device>=if custom_map_mode {
            let mut added=false;
            for id in &map_station_ids {
                if !s.devices.iter().any(|d|d.id==*id) {
                    s.devices.push(Device{id:id.clone(),material_ready:true,can_receive:true,fault:false,auto_complete:true,custom_signals:Default::default(),numeric_signals:Default::default()});
                    added=true;
                }
            }
            if added { save_equipment(&mut s); }
            map_station_ids.iter().filter_map(|id|s.devices.iter().find(|d|d.id==*id).cloned()).collect()
        } else {
            s.devices.iter().filter(|d|equipment_station(&d.id)).cloned().collect()
        };
        return ok(json!({
            "role":"ecs",
            "custom_map_mode":custom_map_mode,
            "ebd_mode":custom_map_mode,
            "active_map_id":active_map_id,
            "active_map_name":active_map_name,
            "station_labels":station_labels,
            "policy":s.policy,
            "devices":view_devices,
            "sources":crate::ecs_sources::all_sources(),
            "templates":crate::ecs_sources::all_templates(),
            "sources_file":crate::ecs_sources::config_path().display().to_string(),
            "interactions":s.interactions,
            "reconciliations":s.reconciliations,
            "confirmed_results":s.confirmed_results,
            "canceled_jobs":s.canceled_jobs,
            "storage_error":s.storage_error
        }));
    }
    let mut s=EQUIPMENT.get().unwrap().lock().unwrap();
    if s.storage_error.is_some(){return error(503,"ECS 儲存異常");}
    if matches!(r.method.as_str(),"GET"|"POST")&&r.path=="/api/policy"{return limits::ecs_policy(&mut s,r);}
    if r.method=="POST" && r.path=="/api/interactions/confirm-result" {return continuation::equipment(&mut s,r);}
    if r.method=="POST" && r.path=="/api/interactions/reconcile-job" {
        return recovery::equipment(&mut s,r);
    }
    if r.method=="POST" && r.path=="/api/interactions/cancel-job" {
        return cancel::equipment(&mut s,r);
    }
    if r.method=="GET" && r.path=="/api/equipment/sources" {
        return ok(json!({
            "sources": crate::ecs_sources::all_sources(),
            "templates": crate::ecs_sources::all_templates(),
            "config_file": crate::ecs_sources::config_path().display().to_string()
        }));
    }
    if r.method=="POST" && r.path=="/api/equipment/sources" {
        let body: Value = match parse(r) { Ok(v) => v, Err(e) => return e };
        let action = body["action"].as_str().unwrap_or("upsert");
        if action == "save_template" {
            let tpl: crate::ecs_sources::EcsSignalTemplate = match serde_json::from_value(body) {
                Ok(v) => v,
                Err(e) => return error(400, &format!("自訂模板格式錯誤：{e}")),
            };
            let name = tpl.name.clone();
            return match crate::ecs_sources::upsert_template(tpl) {
                Ok(templates) => {
                    append_daily_log("ecs", &json!({
                        "at": now(),
                        "station": "TEMPLATE",
                        "template": name,
                        "message": format!("ECS 已保存自訂訊號模板「{name}」")
                    }));
                    ok(json!({"ok":true,"templates":templates,"message":format!("已存為自訂模板「{name}」")}))
                }
                Err(e) => error(400, &e),
            };
        }
        if action == "delete_template" {
            let name = body["name"].as_str().unwrap_or("").trim();
            if name.is_empty() { return error(400, "請指定要刪除的模板名稱"); }
            return match crate::ecs_sources::remove_template(name) {
                Ok(templates) => {
                    append_daily_log("ecs", &json!({
                        "at": now(),
                        "station": "TEMPLATE",
                        "template": name,
                        "message": format!("ECS 已刪除自訂訊號模板「{name}」")
                    }));
                    ok(json!({"ok":true,"templates":templates,"message":format!("已刪除模板「{name}」")}))
                }
                Err(e) => error(400, &e),
            };
        }
        if action == "batch_apply" {
            #[derive(Deserialize)]
            struct BatchApply {
                station_ids: Vec<String>,
                #[serde(default)]
                preset: String,
                signals: Vec<crate::ecs_sources::EcsSignalDef>,
            }
            let req_data: BatchApply = match serde_json::from_value(body) {
                Ok(v) => v,
                Err(e) => return error(400, &format!("批次套用格式錯誤：{e}")),
            };
            let cnt = req_data.station_ids.len();
            let list_str = req_data.station_ids.join("、");
            return match crate::ecs_sources::batch_apply_signals(&req_data.station_ids, &req_data.preset, req_data.signals) {
                Ok(sources) => {
                    append_daily_log("ecs", &json!({
                        "at": now(),
                        "station": "BATCH",
                        "stations": req_data.station_ids,
                        "message": format!("ECS 已批次套用訊號點位至 {cnt} 個站點（{list_str}）")
                    }));
                    ok(json!({"ok":true,"sources":sources,"message":format!("已批次套用至 {cnt} 個站點（保留各站原 IP 與來源設定）")}))
                }
                Err(e) => error(400, &e),
            };
        }
        if action == "remove" {
            let sid = body["station_id"].as_str().unwrap_or("").trim();
            if sid.is_empty() { return error(400, "請指定站點代號"); }
            return match crate::ecs_sources::remove_source(sid) {
                Ok(sources) => {
                    append_daily_log("ecs", &json!({
                        "at": now(),
                        "station": sid,
                        "source_type": "SIM",
                        "message": format!("ECS 站點 {sid} 訊號來源已還原為本機模擬（SIM）")
                    }));
                    ok(json!({"ok":true,"sources":sources,"message":format!("{sid} 已還原為本機模擬（SIM）")}))
                }
                Err(e) => error(400, &e),
            };
        }
        let cfg: crate::ecs_sources::EcsSourceConfig = match serde_json::from_value(body) {
            Ok(v) => v,
            Err(e) => return error(400, &format!("訊號來源設定格式錯誤：{e}")),
        };
        let sid = cfg.station_id.clone();
        let stype = cfg.source_type.clone();
        let endpoint = if cfg.host.is_empty() { "推播／本機".to_string() } else { format!("{}:{}", cfg.host, cfg.port) };
        return match crate::ecs_sources::upsert_source(cfg) {
            Ok(sources) => {
                append_daily_log("ecs", &json!({
                    "at": now(),
                    "station": sid,
                    "source_type": stype,
                    "endpoint": endpoint,
                    "message": format!("ECS 站點 {sid} 訊號來源已更新為 {stype}（{endpoint}）")
                }));
                ok(json!({"ok":true,"sources":sources,"message":format!("{sid} 訊號來源已儲存並立即生效（{stype}）")}))
            }
            Err(e) => error(400, &e),
        };
    }
    if r.method=="POST" && r.path=="/api/equipment/external/signals" {
        #[derive(Deserialize)]
        struct ExtSignals {
            station_id: String,
            material_ready: bool,
            can_receive: bool,
            #[serde(default)]
            fault: bool,
            #[serde(default)]
            auto_complete: Option<bool>,
            #[serde(default)]
            custom_signals: std::collections::BTreeMap<String, bool>,
            #[serde(default)]
            numeric_signals: std::collections::BTreeMap<String, f64>,
            #[serde(default)]
            source_name: Option<String>,
        }
        let v: ExtSignals = match parse(r) { Ok(v) => v, Err(e) => return e };
        let sid = v.station_id.trim().to_owned();
        if sid.is_empty() || sid.len() > 64 { return error(400, "無效站點代號"); }
        for (k, &val) in &v.numeric_signals {
            if let Err(msg) = crate::ecs_sources::validate_numeric_value(&sid, k, val) {
                return error(400, &msg);
            }
        }
        let auto_c = v.auto_complete.unwrap_or_else(|| {
            s.devices.iter().find(|d| d.id == sid).map(|d| d.auto_complete).unwrap_or(true)
        });
        if let Some(d) = s.devices.iter_mut().find(|d| d.id == sid) {
            d.material_ready = v.material_ready;
            d.can_receive = v.can_receive;
            d.fault = v.fault;
            d.auto_complete = auto_c;
            for (k, val) in &v.custom_signals {
                d.custom_signals.insert(k.clone(), *val);
            }
            for (k, val) in &v.numeric_signals {
                d.numeric_signals.insert(k.clone(), *val);
            }
        } else {
            s.devices.push(Device { id: sid.clone(), material_ready: v.material_ready, can_receive: v.can_receive, fault: v.fault, auto_complete: auto_c, custom_signals: v.custom_signals.clone(), numeric_signals: v.numeric_signals.clone() });
        }
        save_equipment(&mut s);
        let src = v.source_name.unwrap_or_else(|| "外部 HTTP_API".into());
        append_daily_log("ecs", &json!({
            "at": now(),
            "station": sid,
            "source": src,
            "material_ready": v.material_ready,
            "can_receive": v.can_receive,
            "fault": v.fault,
            "custom_signals": v.custom_signals,
            "numeric_signals": v.numeric_signals,
            "message": format!("ECS 收到外部訊號（{src}）{sid}：有料={}、可收料={}、故障={}", v.material_ready, v.can_receive, v.fault)
        }));
        return if s.storage_error.is_none() { ok(json!({"ok":true,"station_id":sid,"source":src})) } else { error(503, "外部訊號保存失敗") };
    }
    if r.method=="POST" && r.path=="/api/equipment/sim/signals" {
        #[derive(Deserialize)]struct Signals{id:String,material_ready:bool,can_receive:bool,fault:bool,auto_complete:bool,#[serde(default)]custom_signals:Option<std::collections::BTreeMap<String,bool>>,#[serde(default)]numeric_signals:Option<std::collections::BTreeMap<String,f64>>}
        let v:Signals=match parse(r){Ok(v)=>v,Err(e)=>return e};
        if v.id.trim().is_empty() || v.id.len() > 64 { return error(400, "無效設備代號"); }
        if let Some(ns) = &v.numeric_signals {
            for (k, &val) in ns {
                if let Err(msg) = crate::ecs_sources::validate_numeric_value(&v.id, k, val) {
                    return error(400, &msg);
                }
            }
        }
        let station_id = v.id.clone();
        let mat = v.material_ready;
        let recv = v.can_receive;
        let flt = v.fault;
        if let Some(d)=s.devices.iter_mut().find(|d|d.id==v.id) {
            let mut merged = d.custom_signals.clone();
            if let Some(cs) = v.custom_signals {
                for (k, val) in cs { merged.insert(k, val); }
            }
            let mut merged_num = d.numeric_signals.clone();
            if let Some(ns) = v.numeric_signals {
                for (k, val) in ns { merged_num.insert(k, val); }
            }
            *d=Device{id:v.id,material_ready:v.material_ready,can_receive:v.can_receive,fault:v.fault,auto_complete:v.auto_complete,custom_signals:merged,numeric_signals:merged_num};
        } else {
            s.devices.push(Device{id:v.id,material_ready:v.material_ready,can_receive:v.can_receive,fault:v.fault,auto_complete:v.auto_complete,custom_signals:v.custom_signals.unwrap_or_default(),numeric_signals:v.numeric_signals.unwrap_or_default()});
        }
        save_equipment(&mut s);
        append_daily_log("ecs", &json!({
            "at": now(),
            "station": station_id,
            "material_ready": mat,
            "can_receive": recv,
            "fault": flt,
            "message": format!("ECS 機台 {station_id} 信號更新：有料={mat}、可收料={recv}、故障={flt}")
        }));
        return if s.storage_error.is_none(){ok(json!({"ok":true,"simulation":true}))}else{error(503,"信號保存失敗")};
    }
    if r.method=="POST" && r.path=="/api/equipment/sim/batch-material" {
        #[derive(Deserialize)]struct BatchMat{material_ready:bool}
        let v:BatchMat=match parse(r){Ok(v)=>v,Err(e)=>return e};
        for d in &mut s.devices {
            d.material_ready = v.material_ready;
        }
        let dev_count = s.devices.len();
        save_equipment(&mut s);
        append_daily_log("ecs", &json!({
            "at": now(),
            "station": "ALL",
            "material_ready": v.material_ready,
            "message": format!("ECS 批次設定全部 {dev_count} 台機台為{}", if v.material_ready { "有料" } else { "無料" })
        }));
        return if s.storage_error.is_none(){ok(json!({"ok":true,"material_ready":v.material_ready}))}else{error(503,"批次信號保存失敗")};
    }
    if r.method=="POST" && matches!(r.path.as_str(), "/api/map-handshake" | "/api/ebd-handshake") {
        if r.source!="rcs" && r.source!="wcs" { return error(403, "僅供 WCS／RCS 場域設備握手使用"); }
        #[derive(Deserialize)]struct MapOp{command_id:String,job_id:String,vehicle_id:String,station:String,action:String,#[serde(default)]vehicle_loaded:Option<bool>}
        let v:MapOp=match parse(r){Ok(v)=>v,Err(e)=>return e};
        if !matches!(v.action.as_str(),"PICK"|"DROP")||v.command_id.is_empty()||v.command_id.len()>180||v.station.is_empty()||v.station.len()>64||vehicle_port(&v.vehicle_id).is_none(){return error(400,"無效設備交接資料");}
        if v.action=="PICK" && v.vehicle_loaded==Some(true) {
            return error(409,"防雙料碰撞：車端回報已載貨，拒絕取料握手");
        }
        if v.action=="DROP" && v.vehicle_loaded==Some(false) {
            return error(409,"防空放保護：車端回報空車，拒絕放料握手");
        }
        if let Some(op)=s.interactions.iter().find(|op|op.command_id==v.command_id){
            return ok(json!({"interaction":op,"duplicate":true}));
        }
        if !s.devices.iter().any(|d|d.id==v.station){
            s.devices.push(Device{id:v.station.clone(),material_ready:true,can_receive:true,fault:false,auto_complete:true,custom_signals:Default::default(),numeric_signals:Default::default()});
        }
        if let Some(dev)=s.devices.iter().find(|d|d.id==v.station) {
            if dev.fault {
                return error(409,&format!("機台 {} 目前為模擬故障狀態，拒絕交接",v.station));
            }
            if v.action=="PICK" && !dev.material_ready {
                return error(409,&format!("機台 {} 目前無待取料（material_ready=false）",v.station));
            }
            if v.action=="DROP" && !dev.can_receive {
                return error(409,&format!("機台 {} 目前不可收料（can_receive=false）",v.station));
            }
            if v.action=="DROP" && dev.material_ready {
                return error(409,&format!("防疊料保護：機台 {} 目前已有料（material_ready=true），拒絕放料",v.station));
            }
            if let Err(reason) = crate::ecs_sources::evaluate_interlocks(
                &v.station, &v.action, dev.material_ready, dev.can_receive, dev.fault, &dev.custom_signals, &dev.numeric_signals
            ) {
                return error(409, &reason);
            }
        }
        if let Some(dev)=s.devices.iter_mut().find(|d|d.id==v.station) {
            dev.material_ready = v.action == "DROP";
        }
        let t=now();
        let op=Interaction{command_id:v.command_id,job_id:v.job_id,vehicle_id:v.vehicle_id,station:v.station,action:v.action.clone(),status:"COMPLETED".into(),requested_at:t,allowed_at:Some(t),completed_at:Some(t),phase:if v.action=="PICK"{"模擬取料交接完成".into()}else{"模擬放料交接完成".into()},canceled_at:None,timeout_policy:s.policy.clone(),allow_deadline_at:None,completion_deadline_at:None,alarm:None};
        s.interactions.push(op.clone());
        save_equipment(&mut s);
        return if s.storage_error.is_none(){ok(json!({"interaction":op,"duplicate":false}))}else{error(503,"設備交接保存失敗")};
    }
    if r.method=="POST" && r.path=="/api/interactions" {
        #[derive(Deserialize)]struct Command{command_id:String,job_id:String,vehicle_id:String,station:String,action:String}
        let v:Command=match parse(r){Ok(v)=>v,Err(e)=>return e};
        if s.canceled_jobs.contains(&v.job_id){return error(409,"整張作業已要求取消，拒絕新增設備交接");}
        if !matches!(v.action.as_str(),"PICK"|"DROP")||v.command_id.is_empty()||v.command_id.len()>180||v.job_id.is_empty()||vehicle_port(&v.vehicle_id).is_none()||!equipment_station(&v.station){return error(400,"無效設備操作");}
        if let Some(op)=s.interactions.iter().find(|op|op.command_id==v.command_id) {
            return if op.job_id==v.job_id&&op.station==v.station&&op.action==v.action&&op.vehicle_id==v.vehicle_id{ok(json!({"interaction":op,"duplicate":true}))}else{error(409,"command_id 已用於不同設備操作")};
        }
        if s.interactions.iter().any(|op|op.station==v.station&&matches!(op.status.as_str(),"REQUESTED"|"ALLOWED"|"INTERRUPTED"|"TIMED_OUT"|"FAILED")&&!s.reconciliations.iter().any(|r|r.job_id==op.job_id)&&!s.confirmed_results.iter().any(|r|r.command_id==op.command_id)){return error(409,"設備交接中或有待確認交接");}
        if s.interactions.len()>=20000{return error(409,"設備操作紀錄達上限");}
        let op=Interaction{command_id:v.command_id,job_id:v.job_id,vehicle_id:v.vehicle_id,station:v.station,action:v.action,status:"REQUESTED".into(),requested_at:now(),allowed_at:None,completed_at:None,phase:"已通知設備，等待允許信號（模擬）".into(),canceled_at:None,timeout_policy:s.policy.clone(),allow_deadline_at:Some(now().saturating_add(s.policy.allow_wait_ms)),completion_deadline_at:None,alarm:None};
        s.interactions.push(op.clone());save_equipment(&mut s);
        return if s.storage_error.is_none(){ok(json!({"interaction":op,"duplicate":false}))}else{error(503,"設備操作保存失敗")};
    }
    error(404,"未知 ECS API")
}
