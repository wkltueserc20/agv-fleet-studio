use super::*;

pub(super) const MIN_BATTERY: u8 = 20;
pub(super) type Block = (&'static str, &'static str);

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum ControlMode {
    #[default]
    Auto,
    Manual,
    Maintenance,
}

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum SafetyState {
    #[default]
    Normal,
    ProtectiveStop,
    EmergencyStop,
}

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum CargoState {
    #[default]
    Empty,
    Loaded,
    Unknown,
}

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Readiness {
    control_mode: ControlMode,
    safety_state: SafetyState,
    cargo_state: CargoState,
}

impl Readiness {
    pub(super) fn condition(self, allow_loaded: bool) -> Option<Block> {
        match self.safety_state {
            SafetyState::EmergencyStop => return Some(("EMERGENCY_STOP", "車端急停")),
            SafetyState::ProtectiveStop => return Some(("PROTECTIVE_STOP", "車端保護停止")),
            SafetyState::Normal => {}
        }
        match self.control_mode {
            ControlMode::Manual => return Some(("MANUAL_MODE", "車端處於手動模式")),
            ControlMode::Maintenance => return Some(("MAINTENANCE_MODE", "車端處於維修模式")),
            ControlMode::Auto => {}
        }
        match self.cargo_state {
            CargoState::Unknown => Some(("CARGO_UNKNOWN", "載貨狀態待確認")),
            CargoState::Loaded if !allow_loaded => {
                Some(("CARGO_LOADED", "車上有貨，等待核對原作業"))
            }
            _ => None,
        }
    }
}

pub(super) fn condition(car: &Value, allow_loaded: bool) -> Option<Block> {
    let Some(value) = car.get("readiness") else {
        return None;
    };
    match serde_json::from_value::<Readiness>(value.clone()) {
        Ok(fields) => fields.condition(allow_loaded),
        Err(_) => Some(("READINESS_UNKNOWN", "車端派車條件資料缺漏或無效")),
    }
}

pub(super) fn low_battery(car: &Value, minimum: u8) -> Option<Block> {
    match car["battery"].as_u64() {
        Some(battery) if battery > 100 => Some(("BATTERY_UNKNOWN", "電量回報無效")),
        Some(battery) if battery < u64::from(minimum) => {
            Some(("LOW_BATTERY", "電量低於強制回充門檻"))
        }
        None if car.get("readiness").is_some() || car.get("battery").is_some() => {
            Some(("BATTERY_UNKNOWN", "電量回報缺漏或無效"))
        }
        _ => None,
    }
}

pub(super) fn vehicle_block(vehicle: &Vehicle, allow_loaded: bool, minimum: u8) -> Option<Block> {
    vehicle.readiness.condition(allow_loaded).or_else(|| {
        (vehicle.energy.drivable_distance()==0.0 || vehicle.energy.whole_percent() < minimum)
            .then_some(("LOW_BATTERY", "電量不足以接受移動指令"))
    })
}

pub(super) fn simulate(vehicle: &Shared<Vehicle>, request: &Request) -> Response {
    let fields: Readiness = match parse(request) {
        Ok(fields) => fields,
        Err(response) => return response,
    };
    let mut vehicle = vehicle.lock().unwrap();
    if vehicle.active.is_some()
        || vehicle.execution_fault.is_some()
        || !vehicle.pending.is_empty()
        || vehicle.road_edge.is_some()
    {
        return error(409, "請等車輛停妥、清除故障且回報送完再修改模擬狀態");
    }
    let path = path();
    let attempt = (|| -> std::io::Result<()> {
        fs::create_dir_all(path.parent().unwrap())?;
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(&fields)?)?;
        fs::rename(tmp, path)
    })();
    if let Err(e) = attempt {
        return error(503, &format!("模擬車況保存失敗：{e}"));
    }
    vehicle.readiness = fields;
    ok(vehicle_json(&vehicle))
}

fn path() -> PathBuf {
    db_path().with_file_name(format!("readiness-{}.json", vehicle_id()))
}

pub(super) fn load() -> Result<Readiness, String> {
    let path = path();
    match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Readiness::default()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}
