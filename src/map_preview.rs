use super::*;

const SOURCE_FILES: [(&str, &str); 3] = [
    ("routing", "EBD_20261127_A.json"),
    ("map", "EBD_20261127_A.agvmap"),
    ("layout", "EBD_20261127.agvlayout"),
];

fn preview_files() -> Response {
    use std::io::Read;
    const MAX_BYTES: u64 = 5 * 1024 * 1024;
    let database = db_path();
    let directory = database.with_file_name("maps").join("import-preview");
    let mut result = serde_json::Map::new();
    for (key, name) in SOURCE_FILES {
        let Ok(file) = std::fs::File::open(directory.join(name)) else {
            return error(404, "尚未安裝本機 EBD 地圖範例，可手動匯入。");
        };
        let mut bytes = Vec::new();
        if file.take(MAX_BYTES + 1).read_to_end(&mut bytes).is_err()
            || bytes.len() as u64 > MAX_BYTES
        {
            return error(500, "無法讀取本機地圖範例，或檔案超過 5 MB。");
        }
        let Ok(data) = serde_json::from_slice::<Value>(
            bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes),
        ) else {
            return error(500, "本機地圖範例不是有效的 JSON。");
        };
        let data = match key {
            "routing" => data,
            "map" => json!({
                "version": data["version"],
                "tags": data["tags"],
                "vmap": {
                    "scan": data["vmap"]["scan"],
                    "reflectors": data["vmap"]["reflectors"],
                    "scan_total": data["vmap"]["scan_total"],
                    "extent": data["vmap"]["extent"]
                }
            }),
            _ => json!({
                "version": data["version"],
                "equipment": data["equipment"],
                "texts": data["texts"],
                "background": {"tags": data["background"]["tags"]}
            }),
        };
        result.insert(key.into(), data);
    }
    ok(Value::Object(result))
}

fn page() -> Response {
    Response {
        code: 200,
        content_type: "text/html; charset=utf-8",
        extra_headers: vec![],
        body: include_str!("../web/map-management.html")
            .replace("<!-- APP-THEME -->", APP_THEME)
            .replace(
                "<!-- MAP-STYLE -->",
                include_str!("../web/map-management.css"),
            )
            .replace("<!-- APP-SHELL -->", &app_shell("rcs"))
            .replace("<!-- MAP-TITLE -->", "地圖管理")
            .replace(
                "<!-- MAP-INTRO -->",
                "匯入預覽、比較切換地圖版本、設定站點 Tag 對照與 3D 模型方位，並試算最短路徑。",
            )
            .replace(
                "<!-- MAP-ACTION -->",
                r#"<button type="button" id="load-ebd">載入 EBD 範例</button>"#,
            )
            .replace("<!-- MAP-ATTRIBUTES -->", "")
            .replace(
                "<!-- MAP-SCRIPT -->",
                &format!(
                    "{}\n{}",
                    SHARED_3D_CATALOG_SCRIPT,
                    include_str!("../web/map-management.js")
                ),
            )
            .into_bytes(),
    }
}

pub(super) fn get(path: &str) -> Option<Response> {
    match path {
        "/api/maps/ebd-preview" => Some(preview_files()),
        "/map-management" => Some(page()),
        _ => None,
    }
}
