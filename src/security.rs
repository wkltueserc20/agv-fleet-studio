use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::{Mutex, OnceLock},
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

#[derive(Clone, Deserialize)]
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
struct SecurityConfig {
    internal_token: Option<String>,
    operators: Vec<OperatorRecord>,
}

static CONFIG: OnceLock<SecurityConfig> = OnceLock::new();
static SESSIONS: OnceLock<Mutex<BTreeMap<String, Session>>> = OnceLock::new();

fn sessions() -> &'static Mutex<BTreeMap<String, Session>> {
    SESSIONS.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn config() -> &'static SecurityConfig {
    CONFIG.get_or_init(SecurityConfig::default)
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

    let operators = load_operators()?;
    let _ = CONFIG.set(SecurityConfig {
        internal_token,
        operators,
    });
    Ok(())
}

fn operators_path() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("RCS_OPERATORS_FILE") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }
    let dir = std::env::var("RCS_DATA_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("data"));
    let default_path = dir.join("operators.json");
    default_path.exists().then_some(default_path)
}

fn load_operators() -> Result<Vec<OperatorRecord>, String> {
    let Some(path) = operators_path() else {
        return Ok(vec![]);
    };
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("無法讀取操作員權限設定檔 {}：{e}", path.display()))?;
    let records: Vec<OperatorRecord> = serde_json::from_str(&raw)
        .map_err(|e| format!("操作員權限設定檔 {} 格式錯誤：{e}", path.display()))?;
    for record in &records {
        if record.username.trim().is_empty() {
            return Err("operators.json 包含空白 username".into());
        }
        if role_rank(&record.role) == 0 {
            return Err(format!(
                "operators.json 角色 {} 無效（僅支援 admin / operator / viewer）",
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
    Ok(records)
}

pub(crate) fn internal_token() -> Option<&'static str> {
    config().internal_token.as_deref()
}

pub(crate) fn auth_enabled() -> bool {
    !config().operators.is_empty()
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
        "admin" => 3,
        "operator" => 2,
        "viewer" => 1,
        _ => 0,
    }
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
    let now_ms = now();
    let mut store = sessions().lock().unwrap();
    let session = store.get(&token)?.clone();
    if session.expires_at <= now_ms {
        store.remove(&token);
        return None;
    }
    Some(session)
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
    let min_role = match r.path.as_str() {
        "/api/maps/activate"
        | "/api/maps/versions"
        | "/api/maps/versions/rename"
        | "/api/maps/versions/delete"
        | "/api/maps/stations"
        | "/api/maps/sim-spawns"
        | "/api/charging/policy"
        | "/api/attention/policy"
        | "/api/policy" => "admin",
        _ => "operator",
    };
    require_role(r, min_role).err()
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
            if !auth_enabled() {
                return Some(error(
                    400,
                    "目前未啟用操作員登入驗證（尚未設定 data/operators.json）",
                ));
            }
            let body: LoginBody = match parse(r) {
                Ok(v) => v,
                Err(e) => return Some(e),
            };
            let found = config().operators.iter().find(|op| {
                op.enabled
                    && op.username == body.username.trim()
                    && verify_password(&op.salt, &body.password, &op.password_hash)
            });
            let Some(op) = found else {
                return Some(error(401, "帳號或密碼錯誤"));
            };
            let created_at = now();
            let expires_at = created_at + SESSION_TTL_MS;
            let token = uuid::Uuid::new_v4().to_string();
            let session = Session {
                username: op.username.clone(),
                role: op.role.clone(),
                created_at,
                expires_at,
            };
            {
                let mut store = sessions().lock().unwrap();
                store.retain(|_, s| s.expires_at > created_at);
                store.insert(token.clone(), session.clone());
            }
            let cookie = format!(
                "Set-Cookie: {SESSION_COOKIE}={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age={}",
                SESSION_TTL_MS / 1000
            );
            Some(ok(json!({ "ok": true, "operator": session })).with_header(cookie))
        }
        ("POST", "/api/auth/logout") => {
            if let Some(token) = extract_session_token(&r.headers) {
                sessions().lock().unwrap().remove(&token);
            }
            let clear = format!(
                "Set-Cookie: {SESSION_COOKIE}=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0"
            );
            Some(ok(json!({ "ok": true })).with_header(clear))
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
        let req = Request {
            method: "POST".into(),
            path: "/api/tasks".into(),
            body: vec![],
            source: "browser".into(),
            query: String::new(),
            headers: BTreeMap::new(),
        };
        assert!(!auth_enabled());
        assert!(require_role(&req, "admin").is_ok());
    }
}
