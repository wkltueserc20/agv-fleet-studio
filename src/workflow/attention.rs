//! Operator attention queue: thresholds, external webhook notification, claim/ack, and escalation audit.
//! Escalation and notifications change visibility and audit trail, never resource ownership.
use super::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Policy {
    pub warning_ms: u64,
    pub critical_ms: u64,
    pub webhook_url: String,
    pub primary_assignee: String,
    pub escalation_assignee: String,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            warning_ms: 300_000,
            critical_ms: 900_000,
            webhook_url: String::new(),
            primary_assignee: String::new(),
            escalation_assignee: String::new(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ClaimRecord {
    pub job_id: String,
    pub operator: String,
    pub note: String,
    pub claimed_at: u64,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct NoticeLog {
    pub id: String,
    pub job_id: String,
    pub severity: String,
    pub kind: String,
    pub target: String,
    pub operator: String,
    pub message: String,
    pub at: u64,
    #[serde(default)]
    pub delivered: Option<bool>,
    #[serde(default)]
    pub delivery_note: String,
}

const MAX_NOTICE_LOGS: usize = 200;

fn push_log(s: &mut Jobs, entry: NoticeLog) {
    s.attention_logs.push(entry);
    if s.attention_logs.len() > MAX_NOTICE_LOGS {
        let drop_count = s.attention_logs.len() - MAX_NOTICE_LOGS;
        s.attention_logs.drain(0..drop_count);
    }
}

fn valid_webhook_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return true;
    }
    reqwest::Url::parse(trimmed).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
}

fn send_webhook(url: &str, payload: Value) -> (bool, String) {
    let client = match reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
    {
        Ok(c) => c,
        Err(e) => return (false, format!("無法建立 HTTP 用戶端：{e}")),
    };
    let body = serde_json::to_vec(&payload).unwrap_or_default();
    match client
        .post(url)
        .header("content-type", "application/json")
        .body(body)
        .send()
    {
        Ok(resp) if resp.status().is_success() => {
            (true, format!("HTTP {}", resp.status().as_u16()))
        }
        Ok(resp) => (false, format!("HTTP {}", resp.status().as_u16())),
        Err(e) => (false, format!("連線失敗：{e}")),
    }
}

pub(super) fn track(j: &mut Job) {
    if matches!(j.status.as_str(), "COMPLETED" | "CANCELED") {
        j.attention_since = None;
    } else if matches!(j.status.as_str(), "INTERRUPTED" | "RESUMING" | "RECOVERING") {
        j.attention_since
            .get_or_insert_with(|| j.alarm.as_ref().map_or(j.updated_at, |a| a.occurred_at));
    }
}

pub(super) fn policy(shared: &Shared<Jobs>, r: &Request) -> Response {
    let mut p: Policy = match parse(r) {
        Ok(v) => v,
        Err(e) => return e,
    };
    if p.warning_ms < 1000 || p.warning_ms >= p.critical_ms || p.critical_ms > 86_400_000 {
        return error(400, "提醒門檻需符合 1000 ≤ 黃色 < 紅色 ≤ 86400000 毫秒");
    }
    p.webhook_url = p.webhook_url.trim().to_owned();
    p.primary_assignee = p.primary_assignee.trim().to_owned();
    p.escalation_assignee = p.escalation_assignee.trim().to_owned();
    if p.webhook_url.len() > 300 || !valid_webhook_url(&p.webhook_url) {
        return error(400, "外部通知 Webhook 須為有效的 http:// 或 https:// 網址（最多 300 字元）");
    }
    if p.primary_assignee.chars().count() > 40
        || p.escalation_assignee.chars().count() > 40
        || p.primary_assignee.chars().any(char::is_control)
        || p.escalation_assignee.chars().any(char::is_control)
    {
        return error(400, "值班／升級通知對象最多 40 個字元");
    }
    let mut s = shared.lock().unwrap();
    if s.storage_error.is_some() {
        return error(503, "WCS 儲存異常");
    }
    s.attention_policy = p;
    save_jobs(&mut s);
    if s.storage_error.is_some() {
        return error(503, "提醒與通知設定尚未保存");
    }
    let mode = if s.attention_policy.webhook_url.is_empty() {
        "workbench_only"
    } else {
        "webhook_and_workbench"
    };
    ok(json!({
        "policy": s.attention_policy,
        "applies_to": "current_and_future_attention",
        "notification": mode,
        "releases_resources": false
    }))
}

#[derive(Deserialize)]
struct ClaimInput {
    job_id: String,
    #[serde(default)]
    operator: String,
    #[serde(default)]
    note: String,
    #[serde(default)]
    release: bool,
}

pub(super) fn claim(shared: &Shared<Jobs>, r: &Request) -> Response {
    let input: ClaimInput = match parse(r) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let job_id = input.job_id.trim();
    let operator = input.operator.trim();
    let note = input.note.trim();
    if job_id.is_empty() || job_id.len() > 120 {
        return error(400, "請指定有效的作業編號");
    }
    if !input.release && (operator.is_empty() || operator.chars().count() > 40 || operator.chars().any(char::is_control)) {
        return error(400, "請填寫接手處理人姓名（1 至 40 字元）");
    }
    if note.chars().count() > 200 || note.chars().any(char::is_control) {
        return error(400, "備註最多 200 字元");
    }
    let mut s = shared.lock().unwrap();
    if s.storage_error.is_some() {
        return error(503, "WCS 儲存異常");
    }
    let t = now();
    let webhook = s.attention_policy.webhook_url.clone();
    let (kind, msg, op_name, claim_val) = if input.release {
        let prev = s.attention_claims.remove(job_id);
        let who = if !operator.is_empty() {
            operator.to_owned()
        } else {
            prev.as_ref().map_or_else(|| "操作員".into(), |c| c.operator.clone())
        };
        let msg = if note.is_empty() {
            format!("{who} 釋放異常接手（未解除任何車輛或道路資源）")
        } else {
            format!("{who} 釋放異常接手：{note}")
        };
        ("RELEASE", msg, who, Value::Null)
    } else {
        let rec = ClaimRecord {
            job_id: job_id.to_owned(),
            operator: operator.to_owned(),
            note: note.to_owned(),
            claimed_at: t,
        };
        let msg = if note.is_empty() {
            format!("{operator} 已讀並接手處理（資源維持保留，直到完成核對）")
        } else {
            format!("{operator} 已讀並接手處理：{note}")
        };
        s.attention_claims.insert(job_id.to_owned(), rec.clone());
        ("CLAIM", msg, operator.to_owned(), json!(rec))
    };
    let log_id = format!("ATT-{}", &uuid::Uuid::new_v4().to_string()[..8]);
    push_log(
        &mut s,
        NoticeLog {
            id: log_id.clone(),
            job_id: job_id.to_owned(),
            severity: "INFO".into(),
            kind: kind.into(),
            target: op_name.clone(),
            operator: op_name.clone(),
            message: msg.clone(),
            at: t,
            delivered: None,
            delivery_note: String::new(),
        },
    );
    save_jobs(&mut s);
    if s.storage_error.is_some() {
        return error(503, "接手紀錄保存失敗");
    }
    if !webhook.is_empty() {
        let payload = json!({
            "event": if input.release { "ATTENTION_RELEASED" } else { "ATTENTION_CLAIMED" },
            "job_id": job_id,
            "operator": op_name,
            "note": note,
            "at": t
        });
        std::thread::spawn(move || {
            let _ = send_webhook(&webhook, payload);
        });
    }
    ok(json!({"ok": true, "job_id": job_id, "claim": claim_val, "log_id": log_id}))
}

pub(super) fn test_webhook(shared: &Shared<Jobs>) -> Response {
    let (url, primary) = {
        let s = shared.lock().unwrap();
        if s.storage_error.is_some() {
            return error(503, "WCS 儲存異常");
        }
        (
            s.attention_policy.webhook_url.clone(),
            s.attention_policy.primary_assignee.clone(),
        )
    };
    if url.is_empty() {
        return error(400, "請先設定並儲存外部通知 Webhook 網址。");
    }
    let t = now();
    let payload = json!({
        "event": "ATTENTION_TEST",
        "severity": "INFO",
        "assignee": if primary.is_empty() { "值班人員" } else { primary.as_str() },
        "message": "AGV 調度工作台 WCS 異常外部通知測試",
        "at": t
    });
    let (delivered, delivery_note) = send_webhook(&url, payload);
    let mut s = shared.lock().unwrap();
    push_log(
        &mut s,
        NoticeLog {
            id: format!("ATT-{}", &uuid::Uuid::new_v4().to_string()[..8]),
            job_id: "SYSTEM".into(),
            severity: "INFO".into(),
            kind: "TEST".into(),
            target: url.clone(),
            operator: String::new(),
            message: if delivered {
                "外部 Webhook 測試通知已送達".into()
            } else {
                format!("外部 Webhook 測試通知送達失敗：{delivery_note}")
            },
            at: t,
            delivered: Some(delivered),
            delivery_note: delivery_note.clone(),
        },
    );
    save_jobs(&mut s);
    ok(json!({"ok": delivered, "delivered": delivered, "delivery_note": delivery_note}))
}

fn severity(age: u64, p: &Policy) -> &'static str {
    if age >= p.critical_ms {
        "CRITICAL"
    } else if age >= p.warning_ms {
        "WARNING"
    } else {
        "WAITING"
    }
}

fn evaluate_notifications(shared: &Shared<Jobs>, items: &[Value], checked_at: u64) {
    let mut dispatches: Vec<(String, String, Value)> = Vec::new();
    {
        let mut s = shared.lock().unwrap();
        if s.storage_error.is_some() {
            return;
        }
        let active_ids: std::collections::BTreeSet<&str> = items
            .iter()
            .filter_map(|i| i["job_id"].as_str())
            .collect();
        let mut dirty = false;
        // Clean up stale claims for jobs that have left the attention queue.
        let stale: Vec<String> = s
            .attention_claims
            .keys()
            .filter(|id| !active_ids.contains(id.as_str()))
            .cloned()
            .collect();
        for id in stale {
            s.attention_claims.remove(&id);
            dirty = true;
        }
        let policy = s.attention_policy.clone();
        for item in items {
            let Some(job_id) = item["job_id"].as_str() else {
                continue;
            };
            let sev = item["severity"].as_str().unwrap_or("WAITING");
            if !matches!(sev, "WARNING" | "CRITICAL") {
                continue;
            }
            let kind = if sev == "CRITICAL" { "ESCALATE" } else { "NOTIFY" };
            let already_logged = s
                .attention_logs
                .iter()
                .any(|l| l.job_id == job_id && l.kind == kind);
            if already_logged {
                continue;
            }
            let target = if sev == "CRITICAL" {
                if policy.escalation_assignee.is_empty() {
                    "升級值班主管".into()
                } else {
                    policy.escalation_assignee.clone()
                }
            } else if policy.primary_assignee.is_empty() {
                "值班操作員".into()
            } else {
                policy.primary_assignee.clone()
            };
            let claimed_by = s
                .attention_claims
                .get(job_id)
                .map(|c| c.operator.clone())
                .unwrap_or_default();
            let reason = item["reason"].as_str().unwrap_or("異常待人工確認");
            let msg = if sev == "CRITICAL" {
                format!(
                    "已達紅色升級門檻 → 通知 {}（{}；{}）",
                    target,
                    reason,
                    if claimed_by.is_empty() {
                        "尚未有人接手".into()
                    } else {
                        format!("目前由 {claimed_by} 接手")
                    }
                )
            } else {
                format!("已達黃色提醒門檻 → 通知 {target}（{reason}）")
            };
            let log_id = format!("ATT-{}", &uuid::Uuid::new_v4().to_string()[..8]);
            push_log(
                &mut s,
                NoticeLog {
                    id: log_id.clone(),
                    job_id: job_id.to_owned(),
                    severity: sev.into(),
                    kind: kind.into(),
                    target: target.clone(),
                    operator: claimed_by.clone(),
                    message: msg.clone(),
                    at: checked_at,
                    delivered: if policy.webhook_url.is_empty() {
                        None
                    } else {
                        Some(false)
                    },
                    delivery_note: if policy.webhook_url.is_empty() {
                        "僅工作台紀錄（未設定 Webhook）".into()
                    } else {
                        "排程送出中…".into()
                    },
                },
            );
            dirty = true;
            if !policy.webhook_url.is_empty() {
                dispatches.push((
                    log_id,
                    policy.webhook_url.clone(),
                    json!({
                        "event": if sev == "CRITICAL" { "ATTENTION_ESCALATED" } else { "ATTENTION_NOTIFIED" },
                        "job_id": job_id,
                        "severity": sev,
                        "assignee": target,
                        "claimed_by": if claimed_by.is_empty() { Value::Null } else { json!(claimed_by) },
                        "station": item["station"],
                        "vehicle_id": item["vehicle_id"],
                        "waiting_ms": item["waiting_ms"],
                        "reason": reason,
                        "at": checked_at
                    }),
                ));
            }
        }
        if dirty {
            save_jobs(&mut s);
        }
    }
    for (log_id, url, payload) in dispatches {
        let shared_ref = shared.clone();
        std::thread::spawn(move || {
            let (ok_send, note) = send_webhook(&url, payload);
            let mut s = shared_ref.lock().unwrap();
            if let Some(entry) = s.attention_logs.iter_mut().find(|l| l.id == log_id) {
                entry.delivered = Some(ok_send);
                entry.delivery_note = note;
                save_jobs(&mut s);
            }
        });
    }
}

pub(super) fn snapshot(shared: &Shared<Jobs>) -> Value {
    let (jobs, policy, storage_error, claims) = {
        let s = shared.lock().unwrap();
        (
            s.jobs.clone(),
            s.attention_policy.clone(),
            s.storage_error.clone(),
            s.attention_claims.clone(),
        )
    };
    let pending: Vec<_> = jobs
        .iter()
        .filter(|j| {
            j.status == "INTERRUPTED"
                || j.attention_since.is_some()
                    && matches!(j.status.as_str(), "RESUMING" | "RECOVERING" | "CANCELING")
        })
        .collect();
    let rcs = if pending.is_empty() && !protocol::has_pending_attention() {
        Ok(Value::Null)
    } else {
        http(RCS, "GET", "/api/state", Value::Null).and_then(|v| {
            if !v["storage_error"].is_null() {
                Err("RCS 儲存異常，資源保留需另行確認".into())
            } else if [
                &v["tasks"],
                &v["job_locks"],
                &v["roads"]["reservations"],
                &v["stations"]["stations"],
            ]
            .iter()
            .all(|a| a.is_array())
            {
                Ok(v)
            } else {
                Err("RCS 資源格式不完整，無法確認保留".into())
            }
        })
    };
    let checked_at = now();
    let empty = vec![];
    let mut items: Vec<Value> = pending
        .into_iter()
        .map(|j| {
            let since = j
                .attention_since
                .unwrap_or_else(|| j.alarm.as_ref().map_or(j.updated_at, |a| a.occurred_at));
            let age = checked_at.saturating_sub(since);
            let resources = rcs
                .as_ref()
                .ok()
                .filter(|v| !v.is_null())
                .map(|s| {
                    let tasks = s["tasks"].as_array().unwrap_or(&empty);
                    let own: Vec<_> = tasks
                        .iter()
                        .filter(|t| t["job_id"] == j.id)
                        .filter_map(|t| t["id"].as_str())
                        .collect();
                    let related: Vec<_> = tasks
                        .iter()
                        .filter(|t| {
                            t["kind"] == "YIELD"
                                && t["parent_task"].as_str().is_some_and(|id| own.contains(&id))
                        })
                        .filter_map(|t| t["id"].as_str())
                        .collect();
                    let belongs = |v: &&Value| {
                        v["task_id"]
                            .as_str()
                            .is_some_and(|id| own.contains(&id) || related.contains(&id))
                    };
                    json!({"known":true,"checked_at":checked_at,
                        "vehicle_locks":s["job_locks"].as_array().unwrap_or(&empty).iter().filter(|l|l["job_id"]==j.id).collect::<Vec<_>>(),
                        "road_reservations":s["roads"]["reservations"].as_array().unwrap_or(&empty).iter().filter(belongs).collect::<Vec<_>>(),
                        "station_reservations":s["stations"]["stations"].as_array().unwrap_or(&empty).iter().flat_map(|station|station["reservations"].as_array().unwrap_or(&empty)).filter(belongs).collect::<Vec<_>>()})
                })
                .unwrap_or_else(|| {
                    json!({"known":false,"checked_at":checked_at,"reason":"無法確認目前保留，不代表資源已解除"})
                });
            let station = j.alarm.as_ref().map(|a| a.station.clone()).unwrap_or_else(|| {
                if matches!(j.step.as_str(), "WAIT_DEST" | "TO_DEST" | "DROP" | "RELEASE") {
                    j.to.clone()
                } else {
                    j.from.clone()
                }
            });
            let is_ebd = j.id.starts_with("EBD-");
            json!({"job_id":j.id,"status":j.status,"step":j.step,"from":j.from,"to":j.to,"vehicle_id":j.vehicle_id,"loaded":j.loaded,
                "station":station,"reason":j.wait_reason,"alarm":j.alarm,"attention_since":since,"waiting_ms":age,"severity":severity(age,&policy),"resources":resources,
                "claim":claims.get(&j.id),
                "can_continue":!is_ebd&&j.status=="INTERRUPTED"&&j.cancel_requested_at.is_none()&&j.recovery.is_none()&&matches!(j.step.as_str(),"WAIT_SOURCE"|"WAIT_DEST"|"PICK"|"DROP"),
                "can_recover":!is_ebd&&j.status=="INTERRUPTED"&&j.cancel_requested_at.is_some(),"can_cancel":is_ebd||j.cancel_requested_at.is_none()})
        })
        .collect();
    let mut v1_items = protocol::attention_items(
        rcs.as_ref().ok().filter(|v| !v.is_null()),
        policy.warning_ms,
        policy.critical_ms,
    );
    for item in &mut v1_items {
        if let Some(id) = item["job_id"].as_str() {
            item["claim"] = json!(claims.get(id));
        }
    }
    items.extend(v1_items);
    items.sort_by_key(|v| v["attention_since"].as_u64().unwrap_or(0));
    evaluate_notifications(shared, &items, checked_at);
    let logs: Vec<NoticeLog> = {
        let s = shared.lock().unwrap();
        s.attention_logs.iter().rev().take(30).cloned().collect()
    };
    let mode = if policy.webhook_url.is_empty() {
        "workbench_only"
    } else {
        "webhook_and_workbench"
    };
    let claimed_count = items.iter().filter(|i| !i["claim"].is_null()).count();
    json!({
        "checked_at": checked_at,
        "policy": policy,
        "storage_error": storage_error,
        "rcs_error": rcs.err(),
        "notification": mode,
        "releases_resources": false,
        "summary": {
            "total": items.len(),
            "warning": items.iter().filter(|i| i["severity"] == "WARNING").count(),
            "critical": items.iter().filter(|i| i["severity"] == "CRITICAL").count(),
            "claimed": claimed_count
        },
        "items": items,
        "logs": logs
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thresholds_are_inclusive_and_do_not_change_execution() {
        let p = Policy::default();
        assert_eq!(severity(299_999, &p), "WAITING");
        assert_eq!(severity(300_000, &p), "WARNING");
        assert_eq!(severity(899_999, &p), "WARNING");
        assert_eq!(severity(900_000, &p), "CRITICAL");
    }

    #[test]
    fn webhook_url_validation_rejects_invalid_schemes() {
        assert!(valid_webhook_url(""));
        assert!(valid_webhook_url("https://hooks.example.com/agv"));
        assert!(valid_webhook_url("http://192.168.1.50:9000/alert"));
        assert!(!valid_webhook_url("ftp://example.com/alert"));
        assert!(!valid_webhook_url("not-a-url"));
    }
}
