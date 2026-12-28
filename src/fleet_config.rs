use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    net::{IpAddr, SocketAddr, ToSocketAddrs},
    path::PathBuf,
    sync::{OnceLock, RwLock},
};

const RESERVED_PORTS: [u16; 4] = [8210, 8211, 8215, 8216];
const COLOR_PALETTE: [&str; 8] = [
    "#266549", "#326b95", "#865a1e", "#7c3aed",
    "#0f766e", "#be123c", "#1d4ed8", "#b45309",
];

fn default_mode() -> String {
    "SIM".into()
}
fn default_host() -> String {
    "127.0.0.1".into()
}
fn default_color() -> String {
    "#266549".into()
}
fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct FleetVehicleConfig {
    pub vehicle_id: String,
    #[serde(default = "default_mode")]
    pub mode: String,
    #[serde(default = "default_host")]
    pub host: String,
    pub port: u16,
    #[serde(default = "default_color")]
    pub color: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FleetConfigFile {
    pub vehicles: Vec<FleetVehicleConfig>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SaveFleetResult {
    pub vehicles: Vec<FleetVehicleConfig>,
    pub requires_restart: bool,
    pub config_file: String,
    pub message: String,
}

static FLEET_CACHE: OnceLock<RwLock<FleetConfigFile>> = OnceLock::new();

pub fn default_config() -> FleetConfigFile {
    FleetConfigFile {
        vehicles: vec![
            FleetVehicleConfig {
                vehicle_id: "CT-SIM-01".into(),
                mode: "SIM".into(),
                host: "127.0.0.1".into(),
                port: 8212,
                color: "#266549".into(),
                enabled: true,
            },
            FleetVehicleConfig {
                vehicle_id: "CT-SIM-02".into(),
                mode: "SIM".into(),
                host: "127.0.0.1".into(),
                port: 8213,
                color: "#326b95".into(),
                enabled: true,
            },
            FleetVehicleConfig {
                vehicle_id: "CT-SIM-03".into(),
                mode: "SIM".into(),
                host: "127.0.0.1".into(),
                port: 8214,
                color: "#865a1e".into(),
                enabled: true,
            },
        ],
    }
}

pub fn config_path() -> PathBuf {
    std::env::var_os("RCS_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("data"))
        .join("fleet.json")
}

fn load_from_disk() -> FleetConfigFile {
    let path = config_path();
    if let Ok(raw) = fs::read(&path) {
        let stripped = raw.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&raw);
        if let Ok(parsed) = serde_json::from_slice::<FleetConfigFile>(stripped) {
            if !parsed.vehicles.is_empty() {
                return parsed;
            }
        }
    }
    default_config()
}

pub fn ensure_config_file() {
    let path = config_path();
    if !path.exists() {
        let def = default_config();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(&def) {
            let _ = fs::write(&path, bytes);
        }
    }
}

fn cache() -> &'static RwLock<FleetConfigFile> {
    FLEET_CACHE.get_or_init(|| RwLock::new(load_from_disk()))
}

pub fn all_vehicles() -> Vec<FleetVehicleConfig> {
    cache().read().unwrap().vehicles.clone()
}

pub fn active_vehicles() -> Vec<FleetVehicleConfig> {
    cache()
        .read()
        .unwrap()
        .vehicles
        .iter()
        .filter(|v| v.enabled)
        .cloned()
        .collect()
}

pub fn find_vehicle(id: &str) -> Option<FleetVehicleConfig> {
    cache()
        .read()
        .unwrap()
        .vehicles
        .iter()
        .find(|v| v.vehicle_id == id)
        .cloned()
}

pub fn vehicle_port(id: &str) -> Option<u16> {
    find_vehicle(id).map(|v| v.port)
}

pub fn vehicle_connect_addr(id: &str) -> Option<SocketAddr> {
    let v = find_vehicle(id)?;
    let host = v.host.trim();
    if host.is_empty() || host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost") {
        return Some(crate::deployment::connect(v.port));
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Some(SocketAddr::new(ip, v.port));
    }
    format!("{host}:{}", v.port)
        .to_socket_addrs()
        .ok()
        .and_then(|mut it| it.next())
}

fn is_valid_hex_color(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 7 && b[0] == b'#' && b[1..].iter().all(|c| c.is_ascii_hexdigit())
}

fn is_local_host(host: &str) -> bool {
    host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost") || host == "::1"
}

fn sim_signature(vehicles: &[FleetVehicleConfig]) -> Vec<(String, u16)> {
    let mut sig: Vec<(String, u16)> = vehicles
        .iter()
        .filter(|v| v.enabled && v.mode == "SIM")
        .map(|v| (v.vehicle_id.clone(), v.port))
        .collect();
    sig.sort();
    sig
}

pub fn validate_and_normalize(mut cfg: FleetConfigFile) -> Result<FleetConfigFile, String> {
    if cfg.vehicles.is_empty() {
        return Err("車隊清單至少需要保留 1 台車輛。".into());
    }
    let mut seen_ids = HashSet::new();
    let mut seen_endpoints = HashSet::new();
    let mut enabled_count = 0usize;

    for (idx, v) in cfg.vehicles.iter_mut().enumerate() {
        v.vehicle_id = v.vehicle_id.trim().to_owned();
        if v.vehicle_id.len() < 2
            || v.vehicle_id.len() > 32
            || !v
                .vehicle_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(format!(
                "車號「{}」格式不合法（限 2～32 字元英數、- 或 _）。",
                v.vehicle_id
            ));
        }
        let id_key = v.vehicle_id.to_ascii_uppercase();
        if !seen_ids.insert(id_key) {
            return Err(format!("車號「{}」重複，每台車必須使用唯一車號。", v.vehicle_id));
        }

        v.mode = v.mode.trim().to_ascii_uppercase();
        if v.mode != "SIM" && v.mode != "REAL" {
            return Err(format!("車輛「{}」的模式必須是 SIM 或 REAL。", v.vehicle_id));
        }

        v.host = v.host.trim().to_owned();
        if v.host.is_empty() {
            if v.mode == "SIM" {
                v.host = "127.0.0.1".into();
            } else {
                return Err(format!("實體車「{}」必須填寫主機 IP。", v.vehicle_id));
            }
        }
        if v.host.contains("://")
            || v.host.contains('/')
            || v.host.contains(' ')
            || !v
                .host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-_:".contains(&b))
        {
            return Err(format!("車輛「{}」的主機 IP「{}」格式不合法。", v.vehicle_id, v.host));
        }
        if v.port == 0 {
            return Err(format!("車輛「{}」的通訊埠必須介於 1～65535。", v.vehicle_id));
        }
        if is_local_host(&v.host) && RESERVED_PORTS.contains(&v.port) {
            return Err(format!(
                "車輛「{}」的本機埠號 {} 與系統服務衝突（保留埠：8210、8211、8215、8216）。",
                v.vehicle_id, v.port
            ));
        }
        let ep_key = (v.host.to_ascii_lowercase(), v.port);
        if !seen_endpoints.insert(ep_key) {
            return Err(format!(
                "車輛「{}」的連線位址 {}:{} 與其他車輛重複。",
                v.vehicle_id, v.host, v.port
            ));
        }

        v.color = v.color.trim().to_owned();
        if !is_valid_hex_color(&v.color) {
            v.color = COLOR_PALETTE[idx % COLOR_PALETTE.len()].into();
        }
        if v.enabled {
            enabled_count += 1;
        }
    }

    if enabled_count == 0 {
        return Err("車隊至少需要啟用 1 台車輛。".into());
    }
    Ok(cfg)
}

pub fn save_config(cfg: FleetConfigFile) -> Result<SaveFleetResult, String> {
    let normalized = validate_and_normalize(cfg)?;
    let path = config_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("無法建立設定目錄：{e}"))?;
    }
    let tmp = path.with_extension("tmp");
    let bytes = serde_json::to_vec_pretty(&normalized)
        .map_err(|e| format!("序列化車隊設定失敗：{e}"))?;
    fs::write(&tmp, &bytes).map_err(|e| format!("寫入暫存設定檔失敗：{e}"))?;
    if path.exists() {
        let _ = fs::remove_file(&path);
    }
    fs::rename(&tmp, &path).map_err(|e| format!("更新 fleet.json 失敗：{e}"))?;

    let requires_restart = {
        let mut guard = cache().write().unwrap();
        let changed_sim = sim_signature(&guard.vehicles) != sim_signature(&normalized.vehicles);
        *guard = normalized.clone();
        changed_sim
    };

    let message = if requires_restart {
        "已儲存至 data/fleet.json。因變更了本機模擬車清單或埠號，請執行一次「停止.cmd → 啟動.cmd」以套用模擬進程。"
    } else {
        "已儲存至 data/fleet.json，並已立即熱更新生效。"
    };

    Ok(SaveFleetResult {
        vehicles: normalized.vehicles,
        requires_restart,
        config_file: path.display().to_string(),
        message: message.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_duplicate_ids_and_reserved_ports_and_allows_shared_real_ports() {
        let mut cfg = default_config();
        cfg.vehicles.push(FleetVehicleConfig {
            vehicle_id: "AGV-REAL-01".into(),
            mode: "REAL".into(),
            host: "192.168.10.101".into(),
            port: 8212,
            color: "#0f766e".into(),
            enabled: true,
        });
        cfg.vehicles.push(FleetVehicleConfig {
            vehicle_id: "AGV-REAL-02".into(),
            mode: "REAL".into(),
            host: "192.168.10.102".into(),
            port: 8212,
            color: "#1d4ed8".into(),
            enabled: true,
        });
        let ok = validate_and_normalize(cfg).expect("real AGVs on distinct IPs may share port 8212");
        assert_eq!(ok.vehicles.len(), 5);

        let mut bad_port = default_config();
        bad_port.vehicles[0].port = 8211;
        assert!(validate_and_normalize(bad_port).is_err());

        let mut dup_id = default_config();
        dup_id.vehicles[1].vehicle_id = "CT-SIM-01".into();
        assert!(validate_and_normalize(dup_id).is_err());
    }
}
