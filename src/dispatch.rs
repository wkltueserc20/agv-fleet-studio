use super::*;

pub(super) fn rejected(status: u16, task_id: Option<&str>, code: &str, message: &str) -> Response {
    let mut response = ok(json!({
        "accepted": false, "task_id": task_id, "vehicle_id": vehicle_id(),
        "code": code, "error": message
    }));
    response.code = status;
    response
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct DispatchIssue {
    outcome: String,
    code: String,
    message: String,
}

impl DispatchIssue {
    pub(super) fn unknown(code: &str, message: impl Into<String>) -> Self {
        Self {
            outcome: "UNKNOWN".into(),
            code: code.into(),
            message: message.into(),
        }
    }
}

fn classify(
    reply: Result<(u16, Value), String>,
    task_id: &str,
    vehicle: &str,
) -> Option<DispatchIssue> {
    let (status, body) = match reply {
        Ok(response) => response,
        Err(message) => return Some(DispatchIssue::unknown("DELIVERY_RESPONSE_LOST", message)),
    };
    let matching = body["task_id"] == task_id && body["vehicle_id"] == vehicle;
    if matching && (200..300).contains(&status) && body["accepted"] == true {
        return None;
    }
    if matching && body["accepted"] == false {
        let code = body["code"].as_str().unwrap_or("");
        let known = matches!(
            (status, code),
            (400, "INVALID_MISSION")
                | (
                    409,
                    "VEHICLE_RESTARTED"
                        | "VEHICLE_MISMATCH"
                        | "VEHICLE_BUSY"
                        | "VEHICLE_PAUSED"
                    | "CALLBACK_PENDING"
                    | "VEHICLE_FAULTED"
                    | "MANUAL_MODE" | "MAINTENANCE_MODE" | "EMERGENCY_STOP"
                    | "PROTECTIVE_STOP" | "CARGO_UNKNOWN" | "CARGO_LOADED" | "LOW_BATTERY"
                )
        );
        if let Some(message) = body["error"].as_str().filter(|m| known && !m.is_empty()) {
            return Some(DispatchIssue {
                outcome: "REJECTED".into(),
                code: code.into(),
                message: message.into(),
            });
        }
    }
    Some(DispatchIssue::unknown(
        "DELIVERY_RESPONSE_UNVERIFIED",
        format!("HTTP {status} 回應無法確認接單結果"),
    ))
}

pub(super) fn record(
    s: &mut RcsState,
    task_id: &str,
    vehicle: &str,
    reply: Result<(u16, Value), String>,
) {
    let Some(task) = s
        .tasks
        .iter_mut()
        .find(|t| t.id == task_id && t.status == "DISPATCHING")
    else {
        // A callback may already have confirmed acceptance or completion.
        return;
    };
    let mut issue = classify(reply, task_id, vehicle);
    if issue.as_ref().is_some_and(|v| v.outcome == "REJECTED")
        && s.roads.leases.iter().any(|l| l.task_id == task_id)
    {
        issue = Some(DispatchIssue::unknown(
            "DELIVERY_CONFLICT",
            "車端拒絕與既有道路許可矛盾",
        ));
    }
    let at = now();
    task.updated_at = at;
    let message = match issue {
        None => {
            task.status = "RUNNING".into();
            task.phase = format!("{vehicle} 已接單");
            task.timing.accepted_at = Some(at);
            format!("{vehicle} 已接受任務")
        }
        Some(issue) => {
            let rejected = issue.outcome == "REJECTED";
            if rejected {
                task.status = "FAILED".into();
                task.phase = "車端拒絕接單".into();
                // Drop only the waiting point reserved for this unsent yield.
                if task.kind == "YIELD" {
                    s.traffic.leases.retain(|lease| lease.task_id != task_id);
                }
            } else {
                task.status = "INTERRUPTED".into();
                task.phase = "交付結果待確認".into();
                task.timing.interrupted_at = Some(at);
            }
            task.note = format!(
                "{vehicle} [{}] {}。{}",
                issue.code,
                issue.message,
                if rejected {
                    "此任務已結束。"
                } else {
                    "保留原指派，請核對車端狀態。"
                }
            );
            task.wait_reason = None;
            task.wait_since = None;
            task.dispatch_issue = Some(issue);
            task.note.clone()
        }
    };
    log_event(s, task_id, &message);
    save(s);
}
