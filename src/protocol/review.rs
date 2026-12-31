//! Local WCS operator review, distinct from an upstream resume command.
use super::*;

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Confirmation {
    request_id: String,
    operator: String,
    note: String,
    decision: String,
    step_index: usize,
    phase: String,
    expected_updated_at: String,
    vehicle_stopped: bool,
    cargo_confirmed: bool,
    equipment_ready: bool,
    roads_clear: bool,
    loaded: bool,
    #[serde(default)]
    interaction_completed: bool,
    #[serde(default)]
    target_node: Option<String>,
    #[serde(default)]
    simulation_position: bool,
}
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Attempt {
    confirmation: Confirmation,
    pub(super) state: String,
    requested_at: u64,
    deadline_at: u64,
    resolved_at: Option<u64>,
    original_reason: Option<String>,
    evidence: Value,
}
fn pending(m: &Mission) -> bool {
    matches!(m.status.as_str(), "ATTENTION_REQUIRED" | "REVIEWING")
        || m.status == "CANCELLING" && m.attention_since.is_some()
}
pub(super) fn management_json(m: &Mission) -> Value {
    let mut value = mission_json(m);
    value["reviewHistory"] = json!(m.reviews);
    value["attentionSince"] = json!(m.attention_since.map(iso));
    value["clientId"] = json!(m.client);
    value
}
pub fn has_pending_attention() -> bool {
    STATE
        .get()
        .is_some_and(|s| s.lock().unwrap().missions.iter().any(pending))
}
pub fn attention_items(rcs: Option<&Value>, warning: u64, critical: u64) -> Vec<Value> {
    let Some(state) = STATE.get() else {
        return vec![];
    };
    let s = state.lock().unwrap();
    let checked = now();
    let empty = vec![];
    s.missions.iter().filter(|m|pending(m)).map(|m|{
        let since=m.attention_since.unwrap_or(m.updated);let age=checked.saturating_sub(since);
        let resources=rcs.filter(|v|v["job_locks"].is_array()).map(|v|{
            let tasks=v["tasks"].as_array().unwrap_or(&empty);
            let ids:Vec<_>=tasks.iter().filter(|t|t["job_id"]==m.id).filter_map(|t|t["id"].as_str()).collect();
            let related:Vec<_>=tasks.iter().filter(|t|ids.contains(&t["id"].as_str().unwrap_or(""))||t["parent_task"].as_str().is_some_and(|id|ids.contains(&id))).filter_map(|t|t["id"].as_str()).collect();
            let owned=|x:&&Value|related.contains(&x["task_id"].as_str().unwrap_or(""));
            json!({"known":true,"checked_at":checked,"vehicle_locks":v["job_locks"].as_array().unwrap_or(&empty).iter().filter(|l|l["job_id"]==m.id).collect::<Vec<_>>(),
                "road_reservations":v["roads"]["reservations"].as_array().unwrap_or(&empty).iter().filter(owned).collect::<Vec<_>>(),
                "station_reservations":v["stations"]["stations"].as_array().unwrap_or(&empty).iter().flat_map(|x|x["reservations"].as_array().unwrap_or(&empty)).filter(owned).collect::<Vec<_>>()})
        }).unwrap_or_else(||json!({"known":false,"checked_at":checked,"reason":"資源無法確認，不代表已解除"}));
        json!({"kind":"v1","job_id":m.id,"mission_code":m.plan.mission_code,"client_id":m.client,"status":m.status,"step":m.stage,
            "from":m.plan.steps.first().map(|s|&s.target.code),"to":m.plan.steps.last().map(|s|&s.target.code),"vehicle_id":m.robot,
            "loaded":m.loaded,"station":m.resolved,"reason":m.error,"alarm":null,"attention_since":since,"waiting_ms":age,
            "severity":if age>=critical{"CRITICAL"}else if age>=warning{"WARNING"}else{"WAITING"},"resources":resources,
            "can_continue":false,"can_cancel":false,"can_recover":false})
    }).collect()
}
pub(super) fn handler(r: &Request) -> Option<Response> {
    if r.method == "GET" && r.path == "/v1-review" {
        return Some(Response {
            code: 200,
            content_type: "text/html; charset=utf-8",
            extra_headers: vec![],
            body: include_str!("../../web/v1-review.html")
                .replace("<!-- APP-THEME -->", APP_THEME)
                .replace("<!-- APP-SHELL -->", &app_shell("wcs"))
                .into_bytes(),
        });
    }
    let Some(id) = r.path.strip_prefix("/api/v1-review/") else {
        return None;
    };
    if !matches!(r.source.as_str(), "browser" | "wcs") {
        return Some(error(
            403,
            "人工確認僅供內部 WCS 操作畫面，不接受介接服務轉送",
        ));
    }
    if r.method != "POST" || id.is_empty() || id.contains('/') {
        return Some(error(404, "找不到人工確認接口"));
    }
    // Only WCS serves this route. Integration never proxies it, including for
    // clients with an upstream API key. This remains loopback operator access.
    let confirmation: Confirmation = match parse(r) {
        Ok(v) => v,
        Err(e) => return Some(e),
    };
    if Uuid::parse_str(&confirmation.request_id).is_err()
        || confirmation.operator.trim().is_empty()
        || confirmation.operator.len() > 120
        || confirmation.note.trim().is_empty()
        || confirmation.note.len() > 1000
        || !confirmation.vehicle_stopped
        || !confirmation.cargo_confirmed
        || !confirmation.equipment_ready
        || !confirmation.roads_clear
        || !matches!(confirmation.decision.as_str(), "CONTINUE" | "CLOSE")
    {
        return Some(error(
            400,
            "請填 UUID、處理人與說明，並確認停止、載貨、設備及道路狀態",
        ));
    }
    let mut s = STATE.get()?.lock().unwrap();
    if s.storage_error.is_some() {
        return Some(error(503, "WCS 儲存異常，未接受人工操作"));
    }
    let Some(index) = s.missions.iter().position(|m| m.id == id) else {
        return Some(error(404, "找不到新版任務"));
    };
    let is_custom_map = s.missions[index].custom_map_version.is_some();
    if confirmation.decision == "CLOSE" {
        if is_custom_map {
            if confirmation.loaded {
                return Some(error(
                    400,
                    "場域任務人工結案前須先確認貨物已卸除（loaded=false）",
                ));
            }
        } else if confirmation.loaded
            || !confirmation.simulation_position
            || !confirmation
                .target_node
                .as_deref()
                .is_some_and(|n| matches!(n, "P1" | "P2" | "P3" | "I1" | "I2"))
        {
            return Some(error(
                400,
                "人工結案須確認貨物已處理，並明確同意模擬位置設定及選擇等待點",
            ));
        }
    }
    if confirmation.decision == "CONTINUE"
        && (confirmation.target_node.is_some() || confirmation.simulation_position)
    {
        return Some(error(400, "接續不得改變車輛位置"));
    }
    if s.missions.iter().enumerate().any(|(i, m)| {
        i != index
            && m.reviews
                .iter()
                .any(|a| a.confirmation.request_id == confirmation.request_id)
    }) {
        return Some(error(409, "確認編號已用於其他任務"));
    }
    let before = serde_json::to_vec(&*s).unwrap();
    let m = &mut s.missions[index];
    if let Some(i) = m
        .reviews
        .iter()
        .position(|a| a.confirmation.request_id == confirmation.request_id)
    {
        let a = &m.reviews[i];
        if a.confirmation != confirmation {
            return Some(error(409, "相同確認編號不能改變內容"));
        }
        if a.state == "DONE" || m.status == "REVIEWING" {
            return Some(response(
                if a.state == "DONE" { 200 } else { 202 },
                json!({"mission":management_json(m),"duplicate":true}),
            ));
        }
        if i + 1 != m.reviews.len() || m.status != "ATTENTION_REQUIRED" {
            return Some(error(409, "確認已被後續操作取代"));
        }
        m.reviews[i].state = "REQUESTED".into();
        m.reviews[i].deadline_at = now() + 60_000;
    } else {
        if m.status != "ATTENTION_REQUIRED"
            || m.index != confirmation.step_index
            || m.stage != confirmation.phase
            || iso(m.updated) != confirmation.expected_updated_at
        {
            return Some(error(409, "任務狀態已改變，請重新查看後確認"));
        }
        if m.reviews.last().is_some_and(|a| {
            a.state != "DONE"
                && (a.confirmation.decision == "CLOSE" || confirmation.decision == "CONTINUE")
        }) {
            return Some(error(
                409,
                "請用原內容重試未完成的確認；接續核對失敗時也可改為取消結案",
            ));
        }
        if confirmation.decision == "CONTINUE"
            && (m.cancel.is_some()
                || !matches!(
                    m.stage.as_str(),
                    "TARGET" | "MOVE" | "ACTION" | "UPSTREAM" | "NEXT" | "RELEASE"
                ))
        {
            return Some(error(409, "已取消或此步驟不能接續，請改人工結案"));
        }
        if m.reviews.len() >= 100 {
            return Some(error(409, "此任務人工確認次數已達上限"));
        }
        m.reviews.push(Attempt {
            confirmation: confirmation.clone(),
            state: "REQUESTED".into(),
            requested_at: now(),
            deadline_at: now() + 60_000,
            resolved_at: None,
            original_reason: m.error.clone(),
            evidence: Value::Null,
        });
    }
    if confirmation.decision == "CLOSE" {
        m.cancel.get_or_insert_with(|| "FORCE".into());
        m.cancel_at.get_or_insert_with(now);
        m.cancel_reason
            .get_or_insert_with(|| "Internal operator reconciliation".into());
    }
    m.attention_since.get_or_insert(m.updated);
    m.status = "REVIEWING".into();
    m.updated = now();
    m.error = Some("已保存人工確認，核對完成前不恢復任務或解除保留".into());
    let data = management_json(m);
    if !save(&mut s) {
        let err = s.storage_error.clone();
        *s = serde_json::from_slice(&before).unwrap();
        s.storage_error = err;
        return Some(error(503, "人工確認尚未保存，未執行操作"));
    }
    Some(response(
        202,
        json!({"mission":data,"accepted":true,"duplicate":false}),
    ))
}
fn close_custom_map_mission(m: &Mission) -> Result<Value, String> {
    if let Some(vid) = m.robot.as_deref() {
        let res = http(RCS, "GET", &format!("/api/maps/simulation?vehicle={vid}"), Value::Null)?;
        let sim = &res["simulation"];
        let st = sim["status"].as_str().unwrap_or("");
        if st == "FAULTED" {
            return Err(format!("{vid} 仍處於 FAULTED 異常狀態，請先於 RCS 執行故障復歸"));
        }
        if st == "MOVING" {
            return Err(format!("{vid} 仍在移動中，請先等待停止或取消任務"));
        }
        if sim["loaded"] == true {
            return Err(format!("{vid} 車上仍顯示有貨（loaded=true），請先於 RCS 執行「人工確認空車」"));
        }
        return Ok(json!({
            "checkedAt": iso(now()),
            "vehicleId": vid,
            "vehicleStatus": st,
            "loaded": false,
            "node": sim["current_node"],
        }));
    }
    Ok(json!({"checkedAt": iso(now()), "vehicleId": Value::Null, "loaded": false}))
}
fn rc_state() -> Result<Value, String> {
    let v = http(RCS, "GET", "/api/state", Value::Null)?;
    if !v["storage_error"].is_null() || !v["tasks"].is_array() || !v["job_locks"].is_array() {
        return Err("RCS 儲存或資源狀態不完整".into());
    }
    Ok(v)
}
fn equipment() -> Result<Value, String> {
    let v = http(workflow::ECS, "GET", "/api/equipment", Value::Null)?;
    if !v["storage_error"].is_null() || !v["interactions"].is_array() {
        return Err("ECS 儲存或交接狀態不完整".into());
    }
    Ok(v)
}
fn car(m: &Mission) -> Result<Value, String> {
    let fleet = http(RCS, "GET", "/api/vehicles", Value::Null)?;
    let car = fleet["vehicles"]
        .as_array()
        .and_then(|vs| {
            vs.iter()
                .find(|v| v["vehicle_id"].as_str() == m.robot.as_deref())
        })
        .ok_or("找不到原車車況")?;
    if car["online"] != true
        || !car["active"].is_null()
        || car["pending_callbacks"] != 0
        || now().saturating_sub(car["sample_at"].as_u64().unwrap_or(0)) > 5000
    {
        return Err("原車必須在線、停止且回報送完；保留資源等待核對".into());
    }
    Ok(car.clone())
}
fn continue_mission(m: &mut Mission, c: &Confirmation) -> Result<Value, String> {
    let car = car(m)?;
    let expected = if m.stage == "TARGET" {
        car["current_node"].as_str()
    } else {
        m.resolved.as_deref()
    }
    .ok_or("原車不在已確認節點，不能接續")?;
    let check = http(
        RCS,
        "POST",
        "/api/job-continue-check",
        json!({"job_id":m.id,"vehicle_id":m.robot,"expected_node":expected}),
    )?;
    let ecs = equipment()?;
    if ecs["devices"].as_array().is_some_and(|devices| {
        devices
            .iter()
            .any(|d| d["id"] == expected && d["fault"] != false)
    }) {
        return Err("目前站點設備仍有故障，不能接續".into());
    }
    if ecs["canceled_jobs"]
        .as_array()
        .is_some_and(|xs| xs.iter().any(|v| v == &json!(m.id)))
    {
        return Err("設備已取消此任務，不能接續".into());
    }
    let mut evidence = json!({"rcs":check,"operatorAttestation":true});
    let mut next_loaded = m.loaded;
    let mut action_done = false;
    if m.stage == "ACTION" && m.plan.steps[m.index].action != "NONE" {
        let command_id = format!("{}-action-{}", m.id, m.index);
        let op = ecs["interactions"]
            .as_array()
            .and_then(|ops| ops.iter().find(|o| o["command_id"] == command_id))
            .ok_or("沒有原交接紀錄，不能假定已完成或重做；請改人工結案")?;
        if !c.interaction_completed
            || op["job_id"] != m.id
            || op["vehicle_id"].as_str() != m.robot.as_deref()
            || op["station"].as_str() != m.resolved.as_deref()
            || !matches!(
                op["status"].as_str(),
                Some("COMPLETED" | "TIMED_OUT" | "FAILED" | "INTERRUPTED")
            )
        {
            return Err("須明確確認原交接已完成；仍執行中或已取消的交接不得接續".into());
        }
        let action = &m.plan.steps[m.index].action;
        next_loaded = action == "LIFT";
        if c.loaded != next_loaded {
            return Err("載貨確認與取／放料完成結果不符".into());
        }
        let result = http(
            workflow::ECS,
            "POST",
            "/api/interactions/confirm-result",
            json!({"job_id":m.id,"command_id":command_id,"vehicle_id":m.robot,"station":m.resolved,"action":if action=="LIFT"{"PICK"}else{"DROP"},
            "confirmation":{"request_id":c.request_id,"operator":c.operator,"note":c.note,"equipment_ready":true,"vehicle_stopped":true,"cargo_confirmed":true,"interaction_result":"COMPLETED"}}),
        )?;
        evidence["ecs"] = result;
        action_done = true;
    } else {
        if c.interaction_completed {
            return Err("此步驟不應填取放料已完成".into());
        }
        if c.loaded != m.loaded {
            return Err("載貨確認與原任務紀錄不符；請改人工結案".into());
        }
        if ecs["interactions"].as_array().is_some_and(|ops| {
            ops.iter().any(|o| {
                o["job_id"] == m.id
                    && (matches!(o["status"].as_str(), Some("REQUESTED" | "ALLOWED"))
                        || matches!(
                            o["status"].as_str(),
                            Some("TIMED_OUT" | "FAILED" | "INTERRUPTED" | "CANCELED")
                        ) && !ecs["confirmed_results"].as_array().is_some_and(|results| {
                            results
                                .iter()
                                .any(|r| r["job_id"] == m.id && r["command_id"] == o["command_id"])
                        }))
            })
        }) {
            return Err("仍有執行中或結果不明的交接，不能略過".into());
        }
    }
    // Recheck after ECS I/O, before publishing a resumable WCS state.
    evidence["rcsAfter"] = http(
        RCS,
        "POST",
        "/api/job-continue-check",
        json!({"job_id":m.id,"vehicle_id":m.robot,"expected_node":expected}),
    )?;
    m.loaded = next_loaded;
    if m.stage == "MOVE" {
        m.stage = "ACTION".into();
    }
    if action_done {
        m.stage = if m.plan.steps[m.index].wait_for == "UPSTREAM" {
            "UPSTREAM"
        } else {
            "NEXT"
        }
        .into();
    }
    m.status = if m.stage == "UPSTREAM" {
        "WAITING"
    } else {
        "RUNNING"
    }
    .into();
    m.attention_since = None;
    Ok(evidence)
}
fn close_mission(m: &mut Mission, c: &Confirmation) -> Result<Value, String> {
    let confirmation = json!({"request_id":c.request_id,"operator":c.operator,"note":c.note,"target":c.target_node,"vehicle_stopped":true,"cargo_cleared":true,
        "equipment_reset":true,"roads_clear":true,"simulation_position":true});
    let state = rc_state()?;
    // A durable RCS recovery receipt wins over stale WCS state. Check it before
    // stopping or repositioning a car that may now be executing an unrelated job.
    if let Some(receipt) = state["job_recoveries"]
        .as_array()
        .and_then(|rs| rs.iter().find(|r| r["job_id"] == m.id))
    {
        if receipt["confirmation"] != confirmation || receipt["vehicle_id"] != json!(m.robot) {
            return Err("已有不同的資源復歸紀錄".into());
        }
        let ecs = equipment()?;
        let review = ecs["reconciliations"]
            .as_array()
            .and_then(|rs| {
                rs.iter()
                    .find(|r| r["job_id"] == m.id && r["confirmation"] == confirmation)
            })
            .ok_or("尚未核對 ECS 人工對帳收據")?;
        return Ok(json!({"rcs":receipt,"ecs":review,"recoveredAcknowledgement":true}));
    }
    let lock = state["job_locks"]
        .as_array()
        .and_then(|ls| ls.iter().find(|l| l["job_id"] == m.id));
    if m.custom_map_version.is_none() && lock.and_then(|l| l["vehicle_id"].as_str()) != m.robot.as_deref() {
        return Err("原車資源保留不符，不會移動或停止其他任務的車".into());
    }
    http(RCS, "POST", "/api/job-cancel", json!({"job_id":m.id}))?;
    for t in state["tasks"].as_array().unwrap().iter().filter(|t| {
        t["job_id"] == m.id
            && !matches!(
                t["status"].as_str(),
                Some("COMPLETED" | "CANCELED" | "FAILED" | "INTERRUPTED")
            )
    }) {
        let _ = http(
            RCS,
            "POST",
            &format!("/api/cancel/{}", t["id"].as_str().unwrap_or("")),
            json!({}),
        );
    }
    http(
        workflow::ECS,
        "POST",
        "/api/interactions/cancel-job",
        json!({"job_id":m.id}),
    )?;
    if m.robot.is_some() {
        car(m)?;
    }
    let body = json!({"job_id":m.id,"vehicle_id":m.robot,"confirmation":confirmation});
    let ecs = http(
        workflow::ECS,
        "POST",
        "/api/interactions/reconcile-job",
        body.clone(),
    )?;
    let rcs = http(RCS, "POST", "/api/job-recover", body)?;
    Ok(json!({"ecs":ecs,"rcs":rcs,"simulationOnly":true}))
}
pub(super) fn advance(
    m: &mut Mission,
    events: &mut Vec<(&'static str, String)>,
) -> Result<(), String> {
    let attempt = m.reviews.last().cloned().ok_or("缺少已保存的人工確認")?;
    let c = &attempt.confirmation;
    if m.index != c.step_index || m.stage != c.phase {
        m.reviews.last_mut().unwrap().state = "BLOCKED".into();
        attention(m, "任務步驟與已保存的確認不符；停止核對並保留資源");
        return Err("任務步驟與已保存的確認不符".into());
    }
    if now() >= attempt.deadline_at {
        // An expired attestation cannot start new side effects. A previously
        // committed recovery may still be acknowledged without touching the car.
        let committed = c.decision == "CLOSE"
            && rc_state().ok().is_some_and(|v| {
                v["job_recoveries"]
                    .as_array()
                    .is_some_and(|rs| rs.iter().any(|r| r["job_id"] == m.id))
            });
        if !committed {
            m.reviews.last_mut().unwrap().state = "BLOCKED".into();
            attention(m, "人工核對期限已到；保留資源，請重新確認後使用原內容重試");
            return Err("人工核對期限已到，未開始新的接續或復歸動作".into());
        }
    }
    let result = if m.custom_map_version.is_some() {
        if c.decision != "CLOSE" {
            Err("場域地圖任務異常僅支援人工結案（CLOSE），請先於 RCS 完成故障復歸與清貨".into())
        } else {
            close_custom_map_mission(m)
        }
    } else if c.decision == "CONTINUE" {
        continue_mission(m, c)
    } else {
        close_mission(m, c)
    };
    match result {
        Ok(evidence) => {
            if c.decision == "CLOSE" {
                m.status = "CANCELLED".into();
                m.loaded = false;
                m.finished = Some(now());
                m.stage = "CLOSED".into();
            }
            let a = m.reviews.last_mut().unwrap();
            a.state = "DONE".into();
            a.resolved_at = Some(now());
            a.evidence = evidence;
            m.error = None;
            if c.decision == "CONTINUE" && c.phase == "MOVE" {
                events.push((
                    "MISSION_STEP_ARRIVED",
                    "Arrival verified during internal operator review".into(),
                ));
            }
            events.push((
                if c.decision == "CLOSE" {
                    "MISSION_CANCELLED"
                } else {
                    "MISSION_REVIEW_COMPLETED"
                },
                if c.decision == "CLOSE" {
                    "Operator reconciliation verified; cancelled without replaying old work"
                } else {
                    "Internal review verified; original task may continue"
                }
                .into(),
            ));
            if c.decision == "CONTINUE" && m.stage == "UPSTREAM" {
                events.push((
                    "MISSION_WAITING",
                    "Review verified; still requires upstream release".into(),
                ));
            }
            Ok(())
        }
        Err(reason) => {
            let a = m.reviews.last_mut().unwrap();
            a.evidence = json!({"checkedAt":iso(now()),"error":reason});
            if now() >= a.deadline_at {
                a.state = "BLOCKED".into();
                attention(m, &format!("人工核對逾時，保留資源：{reason}"));
            } else {
                a.state = "VERIFYING".into();
            }
            Err(reason)
        }
    }
}
