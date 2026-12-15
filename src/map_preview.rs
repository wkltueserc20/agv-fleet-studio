use super::*;

fn find_sample_file(directory: &std::path::Path, ext: &str) -> Option<std::path::PathBuf> {
    let mut matches: Vec<std::path::PathBuf> = std::fs::read_dir(directory)
        .ok()?
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s.eq_ignore_ascii_case(ext))
        })
        .collect();
    matches.sort();
    matches.into_iter().next()
}

fn preview_files() -> Response {
    use std::io::Read;
    const MAX_BYTES: u64 = 5 * 1024 * 1024;
    let database = db_path();
    let directory = database.with_file_name("maps").join("import-preview");
    let mut result = serde_json::Map::new();
    let specs = [("routing", "json"), ("map", "agvmap"), ("layout", "agvlayout")];
    let mut sample_name = String::from("範例地圖");
    for (key, ext) in specs {
        let Some(path) = find_sample_file(&directory, ext) else {
            return error(404, "尚未放置本機地圖範例檔（.json / .agvmap / .agvlayout），可手動匯入。");
        };
        if key == "routing" {
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                sample_name = format!("{stem} 範例");
            }
        }
        let Ok(file) = std::fs::File::open(&path) else {
            return error(404, "尚未放置本機地圖範例檔，可手動匯入。");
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
    result.insert("sample_name".into(), json!(sample_name));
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
                r#"<button type="button" id="load-sample">載入範例圖資</button>"#,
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
        "/api/maps/sample-preview" | "/api/maps/ebd-preview" => Some(preview_files()),
        "/map-management" => Some(page()),
        _ => None,
    }
}
