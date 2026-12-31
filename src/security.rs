use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::{Mutex, OnceLock},
    time::SystemTime,
};

use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::Sha256;

use crate::{error, now, ok, parse, Request, Response};

type HmacSha256 = Hmac<Sha256>;

const SESSION_COOKIE: &str = "agv_session";
const SESSION_TTL_MS: u64 = 12 * 60 * 60 * 1000;
const MIN_INTERNAL_TOKEN_LEN: usize = 16;

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct OperatorRecord {
    pub username: String,
    pub role: String,
    pub salt: String,
    pub password_hash: String,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
}

fn default_enabled() -> bool {
    true
}

#[derive(Clone, Serialize)]
pub(crate) struct Session {
    pub username: String,
    pub role: String,
    pub created_at: u64,
    pub expires_at: u64,
}

#[derive(Default)]
struct CachedOperators {
    path: Option<PathBuf>,
    modified: Option<SystemTime>,
    operators: Vec<OperatorRecord>,
}

static INTERNAL_TOKEN: OnceLock<Option<String>> = OnceLock::new();
static CACHE: OnceLock<Mutex<CachedOperators>> = OnceLock::new();

fn cache() -> &'static Mutex<CachedOperators> {
    CACHE.get_or_init(|| Mutex::new(CachedOperators::default()))
}

pub(crate) fn configure() -> Result<(), String> {
    let internal_token = match std::env::var("RCS_INTERNAL_TOKEN") {
        Ok(raw) => {
            let trimmed = raw.trim().to_string();
            if trimmed.is_empty() {
                None
            } else if trimmed.len() < MIN_INTERNAL_TOKEN_LEN {
                return Err(format!(
                    "RCS_INTERNAL_TOKEN 長度至少需要 {MIN_INTERNAL_TOKEN_LEN} 字元"
                ));
            } else {
                Some(trimmed)
            }
        }
        Err(_) => None,
    };

    let _ = INTERNAL_TOKEN.set(internal_token);
    let _ = load_operators_fresh()?;
    Ok(())
}

fn operators_file_path() -> PathBuf {
    if let Ok(explicit) = std::env::var("RCS_OPERATORS_FILE") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    let dir = std::env::var("RCS_DATA_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("data"));
    dir.join("operators.json")
}

fn validate_operators(records: &[OperatorRecord]) -> Result<(), String> {
    for record in records {
        if record.username.trim().is_empty()
            || !record
                .username
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err("operators.json 包含無效 username（僅限英數、底線與連字號）".into());
        }
        if role_rank(&record.role) == 0 {
            return Err(format!(
                "operators.json 角色 {} 無效（僅支援 viewer / operator / supervisor / equipment_eng / fleet_eng / admin）",
                record.role
            ));
        }
        if record.salt.trim().is_empty() || record.password_hash.trim().is_empty() {
            return Err(format!(
                "operators.json 帳號 {} 缺少 salt 或 password_hash",
                record.username
            ));
        }
    }
    Ok(())
}

fn load_operators_fresh() -> Result<Vec<OperatorRecord>, String> {
    let path = operators_file_path();
    let mut guard = cache().lock().unwrap();
    if !path.exists() {
        guard.path = Some(path);
        guard.modified = None;
        guard.operators.clear();
        return Ok(vec![]);
    }
    let mtime = fs::metadata(&path).and_then(|m| m.modified()).ok();
    if guard.path.as_ref() == Some(&path) && guard.modified == mtime {
        return Ok(guard.operators.clone());
    }
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("無法讀取操作員權限設定檔 {}：{e}", path.display()))?;
    let records: Vec<OperatorRecord> = serde_json::from_str(&raw)
        .map_err(|e| format!("操作員權限設定檔 {} 格式錯誤：{e}", path.display()))?;
    validate_operators(&records)?;
    guard.path = Some(path);
    guard.modified = mtime;
    guard.operators = records.clone();
    Ok(records)
}

fn current_operators() -> Vec<OperatorRecord> {
    load_operators_fresh().unwrap_or_default()
}

fn save_operators(records: &[OperatorRecord]) -> Result<(), String> {
    validate_operators(records)?;
    let path = operators_file_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.tmp");
    let data = serde_json::to_vec_pretty(records).map_err(|e| e.to_string())?;
    fs::write(&tmp, data).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    let mut guard = cache().lock().unwrap();
    guard.path = Some(path.clone());
    guard.modified = fs::metadata(&path).and_then(|m| m.modified()).ok();
    guard.operators = records.to_vec();
    Ok(())
}

pub(crate) fn internal_token() -> Option<&'static str> {
    INTERNAL_TOKEN.get().and_then(|v| v.as_deref())
}

pub(crate) fn auth_enabled() -> bool {
    current_operators().iter().any(|op| op.enabled)
}

fn session_signing_key(ops: &[OperatorRecord]) -> String {
    if let Some(tok) = internal_token() {
        return format!("agv-session-v1:{tok}");
    }
    let seed = ops
        .iter()
        .find(|o| o.role == "admin")
        .or_else(|| ops.first())
        .map(|o| format!("{}:{}", o.salt, o.password_hash))
        .unwrap_or_else(|| "local-default".into());
    hash_password("agv-cross-service-session-key", &seed)
}

fn sign_session(session: &Session, ops: &[OperatorRecord]) -> String {
    let payload = format!(
        "{}.{}.{}.{}",
        session.username, session.role, session.created_at, session.expires_at
    );
    let sig = hash_password(&session_signing_key(ops), &payload);
    format!("{payload}.{sig}")
}

fn verify_signed_session(token: &str, ops: &[OperatorRecord]) -> Option<Session> {
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 5 {
        return None;
    }
    let (username, role, created_str, expires_str, sig) =
        (parts[0], parts[1], parts[2], parts[3], parts[4]);
    let created_at: u64 = created_str.parse().ok()?;
    let expires_at: u64 = expires_str.parse().ok()?;
    if expires_at <= now() {
        return None;
    }
    let payload = format!("{username}.{role}.{created_at}.{expires_at}");
    if !verify_password(&session_signing_key(ops), &payload, sig) {
        return None;
    }
    // Verify operator is still enabled with the same role.
    let op = ops.iter().find(|o| o.enabled && o.username == username)?;
    Some(Session {
        username: op.username.clone(),
        role: op.role.clone(),
        created_at,
        expires_at,
    })
}

pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub(crate) fn hash_password(salt: &str, password: &str) -> String {
    let mut mac =
        HmacSha256::new_from_slice(salt.as_bytes()).expect("HMAC accepts keys of any size");
    mac.update(password.as_bytes());
    mac.finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub(crate) fn verify_password(salt: &str, password: &str, expected_hex: &str) -> bool {
    let actual = hash_password(salt, password);
    constant_time_eq(actual.as_bytes(), expected_hex.trim().to_ascii_lowercase().as_bytes())
}

pub(crate) fn role_rank(role: &str) -> u8 {
    match role {
        "admin" => 6,
        "fleet_eng" => 5,
        "equipment_eng" => 4,
        "supervisor" => 3,
        "operator" => 2,
        "viewer" => 1,
        _ => 0,
    }
}

pub(crate) fn has_capability(role: &str, cap: &str) -> bool {
    match cap {
        "view" => role_rank(role) >= 1,
        "dispatch" => matches!(role, "operator" | "supervisor" | "fleet_eng" | "admin"),
        "wcs_manage" => matches!(role, "supervisor" | "fleet_eng" | "admin"),
        "ecs_manage" => matches!(role, "equipment_eng" | "admin"),
        "fleet_manage" => matches!(role, "fleet_eng" | "admin"),
        "auth_admin" => role == "admin",
        _ => false,
    }
}

pub(crate) fn capability_label(cap: &str) -> &'static str {
    match cap {
        "dispatch" => "下單與任務取消（operator 以上）",
        "wcs_manage" => "WCS 異常復歸與流程管理（supervisor / fleet_eng / admin）",
        "ecs_manage" => "ECS 設備訊號與 PLC 設定（equipment_eng / admin）",
        "fleet_manage" => "RCS 車隊、地圖與策略設定（fleet_eng / admin）",
        "auth_admin" => "帳號與權限管理（僅限 admin）",
        _ => "管理權限",
    }
}

pub(crate) fn require_capability(r: &Request, cap: &str) -> Result<Option<Session>, Response> {
    if !auth_enabled() || is_internal_verified(r) {
        return Ok(None);
    }
    let Some(session) = current_session(r) else {
        return Err(error(401, "請先登入操作員帳號後再執行此操作"));
    };
    if !has_capability(&session.role, cap) {
        return Err(error(
            403,
            &format!(
                "權限不足：此操作需要「{}」（目前帳號角色為 {}）",
                capability_label(cap),
                session.role
            ),
        ));
    }
    Ok(Some(session))
}

pub(crate) fn reset_admin_password(new_password: &str) -> Result<String, String> {
    if new_password.len() < 4 {
        return Err("新密碼長度至少需要 4 字元".into());
    }
    let mut ops = current_operators();
    let salt = format!("agv-admin-{}", uuid::Uuid::new_v4().simple());
    let password_hash = hash_password(&salt, new_password);
    if let Some(existing) = ops.iter_mut().find(|o| o.username == "admin") {
        existing.role = "admin".into();
        existing.salt = salt;
        existing.password_hash = password_hash;
        existing.enabled = true;
    } else {
        ops.insert(
            0,
            OperatorRecord {
                username: "admin".into(),
                role: "admin".into(),
                salt,
                password_hash,
                enabled: true,
            },
        );
    }
    save_operators(&ops)?;
    Ok(format!(
        "已重設管理員帳號 admin 的密碼並啟用（保留其他 {} 組帳號），免重啟立即生效。設定檔：{}",
        ops.len().saturating_sub(1),
        operators_file_path().display()
    ))
}

pub(crate) fn verify_internal_source(
    raw_source: Option<String>,
    headers: &BTreeMap<String, String>,
) -> String {
    let candidate = raw_source.unwrap_or_else(|| "browser".into());
    match internal_token() {
        None => candidate,
        Some(expected) => {
            if let Some(provided) = headers.get("x-internal-token") {
                if constant_time_eq(provided.as_bytes(), expected.as_bytes()) {
                    return if candidate.is_empty() {
                        "internal".into()
                    } else {
                        candidate
                    };
                }
            }
            // Reject spoofed X-Lab-Source when internal token is enforced.
            "browser".into()
        }
    }
}

pub(crate) fn is_internal_verified(r: &Request) -> bool {
    match internal_token() {
        Some(expected) => r
            .headers
            .get("x-internal-token")
            .is_some_and(|provided| constant_time_eq(provided.as_bytes(), expected.as_bytes())),
        None => r.source != "browser" && !r.source.is_empty(),
    }
}

pub(crate) fn extract_session_token(headers: &BTreeMap<String, String>) -> Option<String> {
    let cookie = headers.get("cookie")?;
    for part in cookie.split(';') {
        let trimmed = part.trim();
        if let Some((name, val)) = trimmed.split_once('=') {
            if name.trim() == SESSION_COOKIE && !val.trim().is_empty() {
                return Some(val.trim().to_string());
            }
        }
    }
    None
}

pub(crate) fn current_session(r: &Request) -> Option<Session> {
    let token = extract_session_token(&r.headers)?;
    let ops = current_operators();
    verify_signed_session(&token, &ops)
}

/// Returns the verified operator identity (e.g. "operator01 (operator)") from the
/// signed session cookie, or from the internal-only `X-Actor-Label` header forwarded
/// by the integration gateway / WCS. Untrusted browser headers are never trusted.
pub(crate) fn actor_label(r: &Request) -> Option<String> {
    if let Some(sess) = current_session(r) {
        return Some(format!("{} ({})", sess.username, sess.role));
    }
    if is_internal_verified(r) {
        if let Some(raw) = r.headers.get("x-actor-label") {
            let trimmed = raw.trim();
            if !trimmed.is_empty() && trimmed.len() <= 120 {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

pub(crate) fn require_role(r: &Request, min_role: &str) -> Result<Option<Session>, Response> {
    if !auth_enabled() || is_internal_verified(r) {
        return Ok(None);
    }
    let Some(session) = current_session(r) else {
        return Err(error(401, "請先登入操作員帳號後再執行此操作"));
    };
    if role_rank(&session.role) < role_rank(min_role) {
        return Err(error(
            403,
            &format!(
                "權限不足：此操作需要 {min_role} 以上權限（目前帳號角色為 {}）",
                session.role
            ),
        ));
    }
    Ok(Some(session))
}

pub(crate) fn check_request(r: &Request) -> Option<Response> {
    if r.method != "POST" || !auth_enabled() || is_internal_verified(r) {
        return None;
    }
    // Auth endpoints and customer v1 API (which uses its own API key / HMAC auth) are handled separately.
    if r.path.starts_with("/api/auth/") || r.path.starts_with("/api/v1/") {
        return None;
    }
    let required_cap = if matches!(
        r.path.as_str(),
        "/api/equipment/sources"
            | "/api/equipment/sim/signals"
            | "/api/equipment/sim/batch-material"
    ) {
        "ecs_manage"
    } else if matches!(
        r.path.as_str(),
        "/api/maps/activate"
            | "/api/maps/versions"
            | "/api/maps/versions/rename"
            | "/api/maps/versions/delete"
            | "/api/maps/stations"
            | "/api/maps/sim-spawns"
            | "/api/charging/policy"
            | "/api/attention/policy"
            | "/api/policy"
            | "/api/fleet/config"
            | "/api/dispatch"
    ) {
        "fleet_manage"
    } else if matches!(
        r.path.as_str(),
        "/api/attention/claim" | "/api/attention/test-webhook"
    ) || r.path.ends_with("/recover")
        || r.path.ends_with("/continue")
    {
        "wcs_manage"
    } else {
        "dispatch"
    };
    require_capability(r, required_cap).err()
}

#[derive(Deserialize)]
struct LoginBody {
    username: String,
    password: String,
}

#[derive(Deserialize)]
struct HashBody {
    salt: String,
    password: String,
}

#[derive(Deserialize)]
struct OperatorManageBody {
    action: String,
    #[serde(default)]
    username: String,
    #[serde(default)]
    role: String,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    enabled: Option<bool>,
}

fn default_bootstrap_operators() -> Vec<OperatorRecord> {
    let make = |u: &str, r: &str, pw: &str| {
        let salt = format!("agv-{u}-{}", uuid::Uuid::new_v4().simple());
        OperatorRecord {
            username: u.into(),
            role: r.into(),
            password_hash: hash_password(&salt, pw),
            salt,
            enabled: true,
        }
    };
    vec![
        make("admin", "admin", "admin1234"),
        make("fleet01", "fleet_eng", "eng1234"),
        make("equip01", "equipment_eng", "plc1234"),
        make("supervisor01", "supervisor", "sup1234"),
        make("operator01", "operator", "op1234"),
        make("viewer01", "viewer", "view1234"),
    ]
}

fn sanitize_operators(ops: &[OperatorRecord]) -> Vec<serde_json::Value> {
    ops.iter()
        .map(|o| {
            json!({
                "username": o.username,
                "role": o.role,
                "enabled": o.enabled,
            })
        })
        .collect()
}

pub(crate) fn handle(r: &Request) -> Option<Response> {
    match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/api/auth/me") => {
            let operator = current_session(r);
            Some(ok(json!({
                "auth_enabled": auth_enabled(),
                "internal_token_enabled": internal_token().is_some(),
                "operator": operator,
            })))
        }
        ("POST", "/api/auth/login") => {
            let ops = current_operators();
            if !ops.iter().any(|o| o.enabled) {
                return Some(error(
                    400,
                    "目前未啟用操作員登入驗證（尚未設定 data/operators.json）",
                ));
            }
            let body: LoginBody = match parse(r) {
                Ok(v) => v,
                Err(e) => return Some(e),
            };
            let found = ops.iter().find(|op| {
                op.enabled
                    && op.username == body.username.trim()
                    && verify_password(&op.salt, &body.password, &op.password_hash)
            });
            let Some(op) = found else {
                return Some(error(401, "帳號或密碼錯誤"));
            };
            let created_at = now();
            let expires_at = created_at + SESSION_TTL_MS;
            let session = Session {
                username: op.username.clone(),
                role: op.role.clone(),
                created_at,
                expires_at,
            };
            let token = sign_session(&session, &ops);
            let cookie = format!(
                "Set-Cookie: {SESSION_COOKIE}={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age={}",
                SESSION_TTL_MS / 1000
            );
            Some(ok(json!({ "ok": true, "operator": session })).with_header(cookie))
        }
        ("POST", "/api/auth/logout") => {
            let clear = format!(
                "Set-Cookie: {SESSION_COOKIE}=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0"
            );
            Some(ok(json!({ "ok": true })).with_header(clear))
        }
        ("GET", "/api/auth/operators") => {
            if auth_enabled() {
                if let Err(resp) = require_role(r, "admin") {
                    return Some(resp);
                }
            }
            let ops = current_operators();
            Some(ok(json!({
                "auth_enabled": ops.iter().any(|o| o.enabled),
                "operators": sanitize_operators(&ops),
            })))
        }
        ("POST", "/api/auth/operators") => {
            let body: OperatorManageBody = match parse(r) {
                Ok(v) => v,
                Err(e) => return Some(e),
            };
            match body.action.as_str() {
                "bootstrap" => {
                    if auth_enabled() {
                        return Some(error(409, "權限保護已啟用，請以管理員帳號登入後管理。"));
                    }
                    let defaults = default_bootstrap_operators();
                    if let Err(e) = save_operators(&defaults) {
                        return Some(error(500, &format!("建立預設帳號失敗：{e}")));
                    }
                    let created_at = now();
                    let session = Session {
                        username: "admin".into(),
                        role: "admin".into(),
                        created_at,
                        expires_at: created_at + SESSION_TTL_MS,
                    };
                    let token = sign_session(&session, &defaults);
                    let cookie = format!(
                        "Set-Cookie: {SESSION_COOKIE}={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age={}",
                        SESSION_TTL_MS / 1000
                    );
                    Some(
                        ok(json!({
                            "ok": true,
                            "auth_enabled": true,
                            "operator": session,
                            "operators": sanitize_operators(&defaults),
                        }))
                        .with_header(cookie),
                    )
                }
                "upsert" => {
                    if let Err(resp) = require_role(r, "admin") {
                        return Some(resp);
                    }
                    let uname = body.username.trim().to_string();
                    if uname.is_empty()
                        || uname.len() > 40
                        || !uname
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                    {
                        return Some(error(400, "帳號僅限 1~40 字元之英數、底線或連字號"));
                    }
                    if role_rank(&body.role) == 0 {
                        return Some(error(400, "角色僅支援 viewer / operator / supervisor / equipment_eng / fleet_eng / admin"));
                    }
                    let mut ops = current_operators();
                    let admin_count = ops.iter().filter(|o| o.role == "admin" && o.enabled).count();
                    if let Some(existing) = ops.iter_mut().find(|o| o.username == uname) {
                        let new_enabled = body.enabled.unwrap_or(existing.enabled);
                        let removing_admin = existing.role == "admin"
                            && existing.enabled
                            && (body.role != "admin" || !new_enabled);
                        if removing_admin && admin_count <= 1 {
                            return Some(error(409, "系統至少須保留一位啟用中的管理員（admin）"));
                        }
                        existing.role = body.role.clone();
                        existing.enabled = new_enabled;
                        if let Some(pw) = body.password.as_deref().filter(|p| !p.is_empty()) {
                            if pw.len() < 4 {
                                return Some(error(400, "密碼長度至少需要 4 字元"));
                            }
                            let salt = format!("agv-{uname}-{}", uuid::Uuid::new_v4().simple());
                            existing.password_hash = hash_password(&salt, pw);
                            existing.salt = salt;
                        }
                    } else {
                        let Some(pw) = body.password.as_deref().filter(|p| p.len() >= 4) else {
                            return Some(error(400, "新增帳號必須設定至少 4 字元的密碼"));
                        };
                        let salt = format!("agv-{uname}-{}", uuid::Uuid::new_v4().simple());
                        ops.push(OperatorRecord {
                            username: uname,
                            role: body.role.clone(),
                            password_hash: hash_password(&salt, pw),
                            salt,
                            enabled: body.enabled.unwrap_or(true),
                        });
                    }
                    if let Err(e) = save_operators(&ops) {
                        return Some(error(500, &format!("儲存帳號設定失敗：{e}")));
                    }
                    Some(ok(json!({
                        "ok": true,
                        "auth_enabled": ops.iter().any(|o| o.enabled),
                        "operators": sanitize_operators(&ops),
                    })))
                }
                "delete" => {
                    let session = match require_role(r, "admin") {
                        Ok(s) => s,
                        Err(resp) => return Some(resp),
                    };
                    let uname = body.username.trim();
                    if session.as_ref().is_some_and(|s| s.username == uname) {
                        return Some(error(409, "無法刪除目前登入中的管理員帳號"));
                    }
                    let mut ops = current_operators();
                    let Some(target) = ops.iter().find(|o| o.username == uname).cloned() else {
                        return Some(error(404, "找不到指定帳號"));
                    };
                    if target.role == "admin"
                        && target.enabled
                        && ops.iter().filter(|o| o.role == "admin" && o.enabled).count() <= 1
                    {
                        return Some(error(409, "系統至少須保留一位啟用中的管理員（admin）"));
                    }
                    ops.retain(|o| o.username != uname);
                    if let Err(e) = save_operators(&ops) {
                        return Some(error(500, &format!("刪除帳號失敗：{e}")));
                    }
                    Some(ok(json!({
                        "ok": true,
                        "auth_enabled": ops.iter().any(|o| o.enabled),
                        "operators": sanitize_operators(&ops),
                    })))
                }
                "disable_all" => {
                    if let Err(resp) = require_role(r, "admin") {
                        return Some(resp);
                    }
                    let path = operators_file_path();
                    if path.exists() {
                        if let Err(e) = fs::remove_file(&path) {
                            return Some(error(500, &format!("無法停用權限檔案：{e}")));
                        }
                    }
                    {
                        let mut guard = cache().lock().unwrap();
                        guard.modified = None;
                        guard.operators.clear();
                    }
                    let clear = format!(
                        "Set-Cookie: {SESSION_COOKIE}=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0"
                    );
                    Some(
                        ok(json!({ "ok": true, "auth_enabled": false, "operators": [] }))
                            .with_header(clear),
                    )
                }
                _ => Some(error(400, "不支援的帳號管理動作")),
            }
        }
        ("POST", "/api/auth/hash") => {
            if let Err(resp) = require_role(r, "admin") {
                return Some(resp);
            }
            let body: HashBody = match parse(r) {
                Ok(v) => v,
                Err(e) => return Some(e),
            };
            if body.salt.trim().is_empty() || body.password.is_empty() {
                return Some(error(400, "salt 與 password 不可為空"));
            }
            Some(ok(json!({
                "salt": body.salt.trim(),
                "password_hash": hash_password(body.salt.trim(), &body.password),
            })))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_token_and_password_hash_work() {
        let digest = hash_password("site-a-salt", "Secr3t!Pass");
        assert_eq!(digest.len(), 64);
        assert!(verify_password("site-a-salt", "Secr3t!Pass", &digest));
        assert!(verify_password(
            "site-a-salt",
            "Secr3t!Pass",
            &digest.to_uppercase()
        ));
        assert!(!verify_password("site-a-salt", "wrong", &digest));
        assert!(!verify_password("other-salt", "Secr3t!Pass", &digest));
        assert!(constant_time_eq(b"token-1234567890", b"token-1234567890"));
        assert!(!constant_time_eq(b"token-1234567890", b"token-1234567891"));
        assert!(!constant_time_eq(b"short", b"longer"));
    }

    #[test]
    fn session_cookie_parse_and_role_hierarchy() {
        let mut headers = BTreeMap::new();
        headers.insert(
            "cookie".into(),
            "theme=light; agv_session=abc-123-def; other=1".into(),
        );
        assert_eq!(
            extract_session_token(&headers).as_deref(),
            Some("abc-123-def")
        );
        assert!(role_rank("admin") > role_rank("operator"));
        assert!(role_rank("operator") > role_rank("viewer"));
        assert_eq!(role_rank("guest"), 0);
    }

    #[test]
    fn unconfigured_auth_allows_local_sim() {
        let prev = std::env::var("RCS_OPERATORS_FILE").ok();
        let nonexistent = std::env::temp_dir().join(format!(
            "agv-no-operators-{}.json",
            uuid::Uuid::new_v4()
        ));
        std::env::set_var("RCS_OPERATORS_FILE", &nonexistent);
        let req = Request {
            method: "POST".into(),
            path: "/api/tasks".into(),
            body: vec![],
            source: "browser".into(),
            query: String::new(),
            headers: BTreeMap::new(),
        };
        let enabled = auth_enabled();
        let ok_res = require_role(&req, "admin").is_ok();
        match prev {
            Some(v) => std::env::set_var("RCS_OPERATORS_FILE", v),
            None => std::env::remove_var("RCS_OPERATORS_FILE"),
        }
        assert!(!enabled);
        assert!(ok_res);
    }

    #[test]
    fn signed_session_verifies_across_services_and_rejects_tampering() {
        let ops = default_bootstrap_operators();
        let created = now();
        let sess = Session {
            username: "operator01".into(),
            role: "operator".into(),
            created_at: created,
            expires_at: created + 60_000,
        };
        let token = sign_session(&sess, &ops);
        let parsed = verify_signed_session(&token, &ops).expect("valid token");
        assert_eq!(parsed.username, "operator01");
        assert_eq!(parsed.role, "operator");
        // Tampered role must fail HMAC verification.
        let tampered = token.replace(".operator.", ".admin.");
        assert!(verify_signed_session(&tampered, &ops).is_none());
        // Disabled user must be rejected even with a valid signature.
        let mut disabled_ops = ops.clone();
        disabled_ops.iter_mut().find(|o| o.username == "operator01").unwrap().enabled = false;
        assert!(verify_signed_session(&token, &disabled_ops).is_none());
    }

    #[test]
    fn six_role_capabilities_enforce_parallel_engineering_boundaries() {
        // supervisor: can dispatch & wcs_manage, cannot ecs_manage or fleet_manage
        assert!(has_capability("supervisor", "dispatch"));
        assert!(has_capability("supervisor", "wcs_manage"));
        assert!(!has_capability("supervisor", "ecs_manage"));
        assert!(!has_capability("supervisor", "fleet_manage"));
        assert!(!has_capability("supervisor", "auth_admin"));
        // equipment_eng: can ecs_manage, cannot fleet_manage or wcs_manage or auth_admin
        assert!(has_capability("equipment_eng", "ecs_manage"));
        assert!(!has_capability("equipment_eng", "fleet_manage"));
        assert!(!has_capability("equipment_eng", "wcs_manage"));
        assert!(!has_capability("equipment_eng", "auth_admin"));
        // fleet_eng: can dispatch, wcs_manage, fleet_manage, cannot ecs_manage or auth_admin
        assert!(has_capability("fleet_eng", "dispatch"));
        assert!(has_capability("fleet_eng", "wcs_manage"));
        assert!(has_capability("fleet_eng", "fleet_manage"));
        assert!(!has_capability("fleet_eng", "ecs_manage"));
        assert!(!has_capability("fleet_eng", "auth_admin"));
        // admin: all capabilities
        for cap in ["view", "dispatch", "wcs_manage", "ecs_manage", "fleet_manage", "auth_admin"] {
            assert!(has_capability("admin", cap));
        }
    }
}
