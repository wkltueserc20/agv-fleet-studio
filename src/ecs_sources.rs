use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::PathBuf,
    sync::{OnceLock, RwLock},
};

fn default_source_type() -> String {
    "SIM".into()
}
fn default_unit_id() -> u8 {
    1
}
fn default_poll_ms() -> u64 {
    1000
}
fn default_true() -> bool {
    true
}
fn default_direction() -> String {
    "DI".into()
}
fn default_role() -> String {
    "MONITOR".into()
}
fn default_data_type() -> String {
    "BOOL".into()
}
fn default_scale() -> f64 {
    1.0
}
fn default_word_order() -> String {
    "CDAB".into()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct EcsSignalDef {
    pub key: String,
    pub label: String,
    #[serde(default = "default_direction")]
    pub direction: String, // "DI" | "DO" | "AI" | "AO"
    #[serde(default = "default_data_type")]
    pub data_type: String, // "BOOL" | "UINT16" | "INT16" | "UINT32" | "INT32" | "FLOAT32"
    #[serde(default)]
    pub address: String,
    #[serde(default = "default_role")]
    pub role: String, // "PICK_INTERLOCK" | "DROP_INTERLOCK" | "BOTH_INTERLOCK" | "FAULT" | "MONITOR" | "HANDSHAKE_OUT"
    #[serde(default)]
    pub inverted: bool,
    #[serde(default = "default_scale")]
    pub scale: f64,
    #[serde(default)]
    pub decimals: u8,
    #[serde(default)]
    pub unit: String,
    #[serde(default = "default_word_order")]
    pub word_order: String, // "CDAB" | "ABCD" | "BADC" | "DCBA"
    #[serde(default)]
    pub compare_op: String, // "" | "<=" | ">=" | "==" | "!=" | "<" | ">"
    #[serde(default)]
    pub threshold: Option<f64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct EcsPointMapping {
    #[serde(default)]
    pub material_ready: String,
    #[serde(default)]
    pub can_receive: String,
    #[serde(default)]
    pub fault: String,
    #[serde(default)]
    pub auto_mode: String,
    #[serde(default)]
    pub safety_ok: String,
    #[serde(default)]
    pub transfer_cmd: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct EcsSourceConfig {
    pub station_id: String,
    #[serde(default = "default_source_type")]
    pub source_type: String,
    #[serde(default)]
    pub preset: String,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default = "default_unit_id")]
    pub unit_id: u8,
    #[serde(default = "default_poll_ms")]
    pub poll_ms: u64,
    #[serde(default)]
    pub signals: Vec<EcsSignalDef>,
    #[serde(default)]
    pub points: EcsPointMapping,
    #[serde(default)]
    pub note: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct EcsSignalTemplate {
    pub name: String,
    #[serde(default)]
    pub signals: Vec<EcsSignalDef>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct EcsSourcesFile {
    #[serde(default)]
    pub sources: Vec<EcsSourceConfig>,
    #[serde(default)]
    pub templates: Vec<EcsSignalTemplate>,
}

static SOURCES_CACHE: OnceLock<RwLock<EcsSourcesFile>> = OnceLock::new();

pub fn config_path() -> PathBuf {
    std::env::var_os("RCS_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("data"))
        .join("ecs-sources.json")
}

fn load_from_disk() -> EcsSourcesFile {
    let path = config_path();
    if let Ok(raw) = fs::read(&path) {
        let stripped = raw.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&raw);
        if let Ok(parsed) = serde_json::from_slice::<EcsSourcesFile>(stripped) {
            return parsed;
        }
    }
    EcsSourcesFile::default()
}

fn cache() -> &'static RwLock<EcsSourcesFile> {
    SOURCES_CACHE.get_or_init(|| RwLock::new(load_from_disk()))
}

pub fn all_sources() -> Vec<EcsSourceConfig> {
    cache().read().unwrap().sources.clone()
}

pub fn all_templates() -> Vec<EcsSignalTemplate> {
    cache().read().unwrap().templates.clone()
}

pub fn find_source(station_id: &str) -> Option<EcsSourceConfig> {
    cache()
        .read()
        .unwrap()
        .sources
        .iter()
        .find(|s| s.station_id == station_id)
        .cloned()
}

fn persist(file: &EcsSourcesFile) -> Result<(), String> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("無法建立設定目錄：{e}"))?;
    }
    let tmp = path.with_extension("tmp");
    let bytes = serde_json::to_vec_pretty(file)
        .map_err(|e| format!("序列化 ECS 訊號來源設定失敗：{e}"))?;
    fs::write(&tmp, &bytes).map_err(|e| format!("寫入暫存檔失敗：{e}"))?;
    if path.exists() {
        let _ = fs::remove_file(&path);
    }
    fs::rename(&tmp, &path).map_err(|e| format!("更新 ecs-sources.json 失敗：{e}"))?;
    Ok(())
}

pub fn validate_numeric_value(station_id: &str, key: &str, raw: f64) -> Result<(), String> {
    if !raw.is_finite() {
        return Err(format!("數值訊號 {station_id}.{key} 必須為有效數字。"));
    }
    let Some(cfg) = find_source(station_id) else {
        return Ok(());
    };
    let Some(sig) = cfg.signals.iter().find(|s| s.key == key) else {
        return Ok(());
    };
    validate_raw_for_type(key, &sig.data_type, raw)
}

pub fn validate_raw_for_type(key: &str, data_type: &str, raw: f64) -> Result<(), String> {
    if !raw.is_finite() {
        return Err(format!("訊號「{key}」數值不可為 NaN 或無窮大。"));
    }
    match data_type {
        "UINT16" => {
            if raw < 0.0 || raw > 65535.0 || raw.fract() != 0.0 {
                return Err(format!("訊號「{key}」（UINT16）必須為 0～65535 的整數。"));
            }
        }
        "INT16" => {
            if raw < -32768.0 || raw > 32767.0 || raw.fract() != 0.0 {
                return Err(format!("訊號「{key}」（INT16）必須為 -32768～32767 的整數。"));
            }
        }
        "UINT32" => {
            if raw < 0.0 || raw > 4294967295.0 || raw.fract() != 0.0 {
                return Err(format!("訊號「{key}」（UINT32）必須為 0～4294967295 的整數。"));
            }
        }
        "INT32" => {
            if raw < -2147483648.0 || raw > 2147483647.0 || raw.fract() != 0.0 {
                return Err(format!("訊號「{key}」（INT32）必須為 -2147483648～2147483647 的整數。"));
            }
        }
        _ => {}
    }
    Ok(())
}

fn validate_signals_slice(signals: &mut [EcsSignalDef]) -> Result<(), String> {
    let mut seen_keys = HashSet::new();
    for sig in signals.iter_mut() {
        sig.key = sig.key.trim().to_owned();
        if sig.key.is_empty()
            || sig.key.len() > 40
            || !sig
                .key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err(format!(
                "訊號代號「{}」格式不合法（限 1～40 字元英數、_ 或 -）。",
                sig.key
            ));
        }
        if !seen_keys.insert(sig.key.to_ascii_lowercase()) {
            return Err(format!("訊號代號「{}」重複。", sig.key));
        }
        sig.label = sig.label.trim().chars().take(40).collect();
        if sig.label.is_empty() {
            sig.label = sig.key.clone();
        }
        sig.direction = sig.direction.trim().to_ascii_uppercase();
        if !matches!(sig.direction.as_str(), "DI" | "DO" | "AI" | "AO") {
            return Err(format!("訊號「{}」的方向必須是 DI、DO、AI 或 AO。", sig.key));
        }
        sig.data_type = sig.data_type.trim().to_ascii_uppercase();
        if !matches!(
            sig.data_type.as_str(),
            "BOOL" | "UINT16" | "INT16" | "UINT32" | "INT32" | "FLOAT32"
        ) {
            return Err(format!(
                "訊號「{}」的資料型態「{}」不合法（限 BOOL / UINT16 / INT16 / UINT32 / INT32 / FLOAT32）。",
                sig.key, sig.data_type
            ));
        }
        sig.address = sig.address.trim().chars().take(60).collect();
        sig.role = sig.role.trim().to_ascii_uppercase();
        if !matches!(
            sig.role.as_str(),
            "PICK_INTERLOCK"
                | "DROP_INTERLOCK"
                | "BOTH_INTERLOCK"
                | "FAULT"
                | "MONITOR"
                | "HANDSHAKE_OUT"
        ) {
            return Err(format!("訊號「{}」的交接角色「{}」不合法。", sig.key, sig.role));
        }
        if !sig.scale.is_finite() || sig.scale == 0.0 {
            sig.scale = 1.0;
        }
        if sig.decimals > 6 {
            sig.decimals = 6;
        }
        sig.unit = sig.unit.trim().chars().take(16).collect();
        sig.word_order = sig.word_order.trim().to_ascii_uppercase();
        if !matches!(sig.word_order.as_str(), "CDAB" | "ABCD" | "BADC" | "DCBA") {
            sig.word_order = "CDAB".into();
        }
        sig.compare_op = sig.compare_op.trim().to_owned();
        if !matches!(sig.compare_op.as_str(), "" | "<=" | ">=" | "==" | "!=" | "<" | ">") {
            return Err(format!("訊號「{}」的比較運算子「{}」不合法。", sig.key, sig.compare_op));
        }
        if let Some(th) = sig.threshold {
            if !th.is_finite() {
                return Err(format!("訊號「{}」的門檻值必須為有效數字。", sig.key));
            }
        }
    }
    Ok(())
}

pub fn validate_and_normalize(cfg: &mut EcsSourceConfig) -> Result<(), String> {
    cfg.station_id = cfg.station_id.trim().to_owned();
    if cfg.station_id.is_empty() || cfg.station_id.len() > 64 {
        return Err("站點代號不可為空且長度須小於 64 字元。".into());
    }
    cfg.source_type = cfg.source_type.trim().to_ascii_uppercase();
    if !matches!(
        cfg.source_type.as_str(),
        "SIM" | "HTTP_API" | "MODBUS_TCP" | "TCP_SOCKET" | "OPC_UA"
    ) {
        return Err(format!(
            "不支援的訊號來源類型「{}」（限 SIM / HTTP_API / MODBUS_TCP / TCP_SOCKET / OPC_UA）。",
            cfg.source_type
        ));
    }
    cfg.preset = cfg.preset.trim().chars().take(40).collect();
    cfg.host = cfg.host.trim().to_owned();
    cfg.note = cfg.note.trim().chars().take(120).collect();
    if cfg.source_type == "SIM" {
        cfg.host.clear();
        cfg.port = 0;
    } else if matches!(cfg.source_type.as_str(), "MODBUS_TCP" | "TCP_SOCKET" | "OPC_UA") {
        if cfg.host.is_empty()
            || cfg.host.contains("://")
            || cfg.host.contains('/')
            || cfg.host.contains(' ')
            || !cfg
                .host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-_:".contains(&b))
        {
            return Err(format!(
                "{} 來源必須填寫合法主機 IP 或主機名稱。",
                cfg.source_type
            ));
        }
        if cfg.port == 0 {
            return Err(format!("{} 來源必須填寫 1～65535 的通訊埠。", cfg.source_type));
        }
    } else if cfg.source_type == "HTTP_API" && !cfg.host.is_empty() && cfg.host.contains(' ') {
        return Err("HTTP_API 來源位址不可包含空白字元。".into());
    }
    if cfg.poll_ms < 200 {
        cfg.poll_ms = 200;
    } else if cfg.poll_ms > 60_000 {
        cfg.poll_ms = 60_000;
    }

    validate_signals_slice(&mut cfg.signals)?;
    Ok(())
}

fn eval_cmp(val: f64, op: &str, threshold: f64) -> bool {
    const EPS: f64 = 1e-6;
    match op {
        "<=" => val <= threshold + EPS,
        ">=" => val >= threshold - EPS,
        "==" => (val - threshold).abs() <= EPS,
        "!=" => (val - threshold).abs() > EPS,
        "<" => val < threshold - EPS,
        ">" => val > threshold + EPS,
        _ => true,
    }
}

fn fmt_num(val: f64, decimals: u8, unit: &str) -> String {
    let p = decimals as usize;
    if unit.is_empty() {
        format!("{val:.p$}")
    } else {
        format!("{val:.p$} {unit}")
    }
}

/// Evaluates custom DI/AI signal interlocks (both BOOL and PLC numeric types) before allowing `PICK` or `DROP`.
pub fn evaluate_interlocks(
    station_id: &str,
    action: &str,
    material_ready: bool,
    can_receive: bool,
    core_fault: bool,
    custom_signals: &BTreeMap<String, bool>,
    numeric_signals: &BTreeMap<String, f64>,
) -> Result<(), String> {
    let Some(cfg) = find_source(station_id) else {
        return Ok(());
    };
    evaluate_signals_list(
        station_id,
        action,
        &cfg.signals,
        material_ready,
        can_receive,
        core_fault,
        custom_signals,
        numeric_signals,
    )
}

pub fn evaluate_signals_list(
    station_id: &str,
    action: &str,
    signals: &[EcsSignalDef],
    material_ready: bool,
    can_receive: bool,
    core_fault: bool,
    custom_signals: &BTreeMap<String, bool>,
    numeric_signals: &BTreeMap<String, f64>,
) -> Result<(), String> {
    for sig in signals {
        if !matches!(sig.direction.as_str(), "DI" | "AI") {
            continue;
        }
        if sig.data_type == "BOOL" {
            let raw = match sig.key.as_str() {
                "material_ready" => material_ready,
                "can_receive" => can_receive,
                "fault" => core_fault,
                other => custom_signals.get(other).copied().unwrap_or(false),
            };
            let eff = if sig.inverted { !raw } else { raw };
            match sig.role.as_str() {
                "FAULT" if eff => {
                    return Err(format!(
                        "機台 {station_id} 異常互鎖觸發：{}（{}）",
                        sig.label, sig.key
                    ));
                }
                "PICK_INTERLOCK" if action == "PICK" && !eff => {
                    return Err(format!(
                        "等待 {station_id} 取料條件「{}」（{}）就緒",
                        sig.label, sig.key
                    ));
                }
                "DROP_INTERLOCK" if action == "DROP" && !eff => {
                    return Err(format!(
                        "等待 {station_id} 放料條件「{}」（{}）就緒",
                        sig.label, sig.key
                    ));
                }
                "BOTH_INTERLOCK" if matches!(action, "PICK" | "DROP") && !eff => {
                    return Err(format!(
                        "等待 {station_id} 交接條件「{}」（{}）就緒",
                        sig.label, sig.key
                    ));
                }
                _ => {}
            }
            continue;
        }

        // Numeric PLC signal (UINT16 / INT16 / UINT32 / INT32 / FLOAT32)
        if sig.compare_op.is_empty() || sig.threshold.is_none() {
            continue;
        }
        let threshold = sig.threshold.unwrap();
        let Some(&raw_num) = numeric_signals.get(&sig.key) else {
            let needs_check = (sig.role == "PICK_INTERLOCK" && action == "PICK")
                || (sig.role == "DROP_INTERLOCK" && action == "DROP")
                || (sig.role == "BOTH_INTERLOCK" && matches!(action, "PICK" | "DROP"));
            if needs_check {
                return Err(format!(
                    "等待 {station_id}「{}」（{}）數值回報（需 {} {}）",
                    sig.label,
                    sig.key,
                    sig.compare_op,
                    fmt_num(threshold, sig.decimals, &sig.unit)
                ));
            }
            continue;
        };
        let scaled = raw_num * sig.scale;
        let matched = eval_cmp(scaled, &sig.compare_op, threshold);
        let cur_txt = fmt_num(scaled, sig.decimals, &sig.unit);
        let req_txt = fmt_num(threshold, sig.decimals, &sig.unit);
        match sig.role.as_str() {
            "FAULT" if matched => {
                return Err(format!(
                    "機台 {station_id} 數值異常觸發：「{}」（目前 {cur_txt}，觸發條件 {} {req_txt}）",
                    sig.label, sig.compare_op
                ));
            }
            "PICK_INTERLOCK" if action == "PICK" && !matched => {
                return Err(format!(
                    "等待 {station_id} 取料條件「{}」符合（目前 {cur_txt}，需 {} {req_txt}）",
                    sig.label, sig.compare_op
                ));
            }
            "DROP_INTERLOCK" if action == "DROP" && !matched => {
                return Err(format!(
                    "等待 {station_id} 放料條件「{}」符合（目前 {cur_txt}，需 {} {req_txt}）",
                    sig.label, sig.compare_op
                ));
            }
            "BOTH_INTERLOCK" if matches!(action, "PICK" | "DROP") && !matched => {
                return Err(format!(
                    "等待 {station_id} 交接條件「{}」符合（目前 {cur_txt}，需 {} {req_txt}）",
                    sig.label, sig.compare_op
                ));
            }
            _ => {}
        }
    }
    Ok(())
}

pub fn upsert_source(mut cfg: EcsSourceConfig) -> Result<Vec<EcsSourceConfig>, String> {
    validate_and_normalize(&mut cfg)?;
    let mut guard = cache().write().unwrap();
    let mut next = guard.clone();
    if cfg.source_type == "SIM" && cfg.note.is_empty() && cfg.signals.is_empty() && cfg.preset.is_empty() {
        next.sources.retain(|s| s.station_id != cfg.station_id);
    } else if let Some(slot) = next
        .sources
        .iter_mut()
        .find(|s| s.station_id == cfg.station_id)
    {
        *slot = cfg;
    } else {
        next.sources.push(cfg);
    }
    persist(&next)?;
    *guard = next.clone();
    Ok(next.sources)
}

pub fn remove_source(station_id: &str) -> Result<Vec<EcsSourceConfig>, String> {
    let sid = station_id.trim();
    let mut guard = cache().write().unwrap();
    let mut next = guard.clone();
    next.sources.retain(|s| s.station_id != sid);
    persist(&next)?;
    *guard = next.clone();
    Ok(next.sources)
}

pub fn upsert_template(mut tpl: EcsSignalTemplate) -> Result<Vec<EcsSignalTemplate>, String> {
    tpl.name = tpl.name.trim().chars().take(40).collect();
    if tpl.name.is_empty() {
        return Err("模板名稱不可為空。".into());
    }
    if tpl.signals.is_empty() {
        return Err("模板至少需要包含 1 個訊號點位。".into());
    }
    validate_signals_slice(&mut tpl.signals)?;
    let mut guard = cache().write().unwrap();
    let mut next = guard.clone();
    if let Some(slot) = next.templates.iter_mut().find(|t| t.name == tpl.name) {
        *slot = tpl;
    } else {
        next.templates.push(tpl);
    }
    persist(&next)?;
    *guard = next.clone();
    Ok(next.templates)
}

pub fn remove_template(name: &str) -> Result<Vec<EcsSignalTemplate>, String> {
    let key = name.trim();
    let mut guard = cache().write().unwrap();
    let mut next = guard.clone();
    next.templates.retain(|t| t.name != key);
    persist(&next)?;
    *guard = next.clone();
    Ok(next.templates)
}

pub fn batch_apply_signals(
    station_ids: &[String],
    preset_name: &str,
    mut signals: Vec<EcsSignalDef>,
) -> Result<Vec<EcsSourceConfig>, String> {
    if station_ids.is_empty() {
        return Err("請至少勾選 1 個目標站點。".into());
    }
    if signals.is_empty() {
        return Err("套用的訊號點位清單不可為空。".into());
    }
    validate_signals_slice(&mut signals)?;
    let preset_clean: String = preset_name.trim().chars().take(40).collect();
    let mut guard = cache().write().unwrap();
    let mut next = guard.clone();
    for raw_sid in station_ids {
        let sid = raw_sid.trim();
        if sid.is_empty() || sid.len() > 64 {
            continue;
        }
        if let Some(slot) = next.sources.iter_mut().find(|s| s.station_id == sid) {
            slot.signals = signals.clone();
            if !preset_clean.is_empty() {
                slot.preset = preset_clean.clone();
            }
        } else {
            next.sources.push(EcsSourceConfig {
                station_id: sid.to_owned(),
                source_type: "SIM".into(),
                preset: preset_clean.clone(),
                host: String::new(),
                port: 0,
                unit_id: 1,
                poll_ms: 1000,
                signals: signals.clone(),
                points: EcsPointMapping::default(),
                note: String::new(),
                enabled: true,
            });
        }
    }
    persist(&next)?;
    *guard = next.clone();
    Ok(next.sources)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_sig(key: &str, label: &str, dir: &str, dt: &str, role: &str) -> EcsSignalDef {
        EcsSignalDef {
            key: key.into(),
            label: label.into(),
            direction: dir.into(),
            data_type: dt.into(),
            address: "reg:100".into(),
            role: role.into(),
            inverted: false,
            scale: 1.0,
            decimals: 0,
            unit: String::new(),
            word_order: "CDAB".into(),
            compare_op: String::new(),
            threshold: None,
        }
    }

    #[test]
    fn validates_modbus_http_and_sim_sources() {
        let mut modbus = EcsSourceConfig {
            station_id: "TAG_11".into(),
            source_type: "MODBUS_TCP".into(),
            preset: "OVEN".into(),
            host: "192.168.10.201".into(),
            port: 502,
            unit_id: 1,
            poll_ms: 500,
            signals: vec![
                mk_sig("door_open", "爐門全開", "DI", "BOOL", "BOTH_INTERLOCK"),
                mk_sig("open_door_cmd", "開門指令", "DO", "BOOL", "HANDSHAKE_OUT"),
            ],
            points: EcsPointMapping::default(),
            note: "1F Oven PLC".into(),
            enabled: true,
        };
        assert!(validate_and_normalize(&mut modbus).is_ok());

        let mut bad_modbus = modbus.clone();
        bad_modbus.host = "".into();
        assert!(validate_and_normalize(&mut bad_modbus).is_err());

        let mut dup_sig = modbus.clone();
        dup_sig.signals.push(dup_sig.signals[0].clone());
        assert!(validate_and_normalize(&mut dup_sig).is_err());
    }

    #[test]
    fn interlock_evaluation_blocks_missing_custom_signal_and_allows_when_ready() {
        let signals = vec![
            mk_sig("door_open", "爐門全開", "DI", "BOOL", "BOTH_INTERLOCK"),
            mk_sig("estop", "機台急停", "DI", "BOOL", "FAULT"),
        ];
        let mut custom = BTreeMap::new();
        let nums = BTreeMap::new();
        let err = evaluate_signals_list("TAG_11", "PICK", &signals, true, true, false, &custom, &nums)
            .unwrap_err();
        assert!(err.contains("爐門全開"));

        custom.insert("door_open".into(), true);
        assert!(evaluate_signals_list("TAG_11", "PICK", &signals, true, true, false, &custom, &nums).is_ok());

        custom.insert("estop".into(), true);
        let ferr = evaluate_signals_list("TAG_11", "PICK", &signals, true, true, false, &custom, &nums)
            .unwrap_err();
        assert!(ferr.contains("機台急停"));
    }

    #[test]
    fn numeric_plc_types_scale_and_range_validation_work() {
        assert!(validate_raw_for_type("floor", "UINT16", 2.0).is_ok());
        assert!(validate_raw_for_type("floor", "UINT16", -1.0).is_err());
        assert!(validate_raw_for_type("floor", "UINT16", 70000.0).is_err());
        assert!(validate_raw_for_type("temp", "INT16", -150.0).is_ok());
        assert!(validate_raw_for_type("pressure", "FLOAT32", 0.625).is_ok());

        let mut temp_sig = mk_sig("oven_temp", "烤箱溫度", "AI", "INT16", "BOTH_INTERLOCK");
        temp_sig.scale = 0.1;
        temp_sig.decimals = 1;
        temp_sig.unit = "°C".into();
        temp_sig.compare_op = "<=".into();
        temp_sig.threshold = Some(50.0);

        let custom = BTreeMap::new();
        let mut nums = BTreeMap::new();
        // Raw 625 * 0.1 = 62.5 °C -> exceeds <= 50.0 °C
        nums.insert("oven_temp".into(), 625.0);
        let err = evaluate_signals_list("TAG_11", "PICK", &[temp_sig.clone()], true, true, false, &custom, &nums)
            .unwrap_err();
        assert!(err.contains("62.5 °C") && err.contains("50.0 °C"));

        // Raw 450 * 0.1 = 45.0 °C -> passes <= 50.0 °C
        nums.insert("oven_temp".into(), 450.0);
        assert!(evaluate_signals_list("TAG_11", "PICK", &[temp_sig], true, true, false, &custom, &nums).is_ok());
    }
}
