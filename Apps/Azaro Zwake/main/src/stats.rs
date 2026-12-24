// The Metrics page's numbers: every room's metrics.jsonl as small rows, the page adds them up for the period picked
use crate::state::MainState;
use azaro_zwake::{desk, metrics};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

/// One row for each day, room and model. Cost is what the CLI reports at API prices, not a bill
pub fn gather(s: &MainState) -> Value {
    let mut seen = Vec::new();
    let mut rows: BTreeMap<(String, String, String), [f64; 7]> = BTreeMap::new();
    for room in &s.desk.rooms {
        // two rooms on one folder share one file
        if seen.contains(&room.path) {
            continue;
        }
        seen.push(room.path.clone());
        for fact in metrics::read(&Path::new(&room.path).join(".zwake")) {
            let day = fact["day"].as_str().unwrap_or("?").to_string();
            let (model, add) = match fact["t"].as_str() {
                Some("turn") => {
                    let usage = &fact["usage"];
                    let n = |key: &str| usage[key].as_f64().unwrap_or(0.0);
                    let tokens = n("input") + n("output") + n("cache_write") + n("cache_read");
                    let model = fact["model"].as_str().or(fact["provider"].as_str()).unwrap_or("not noted");
                    let uncounted = if usage.is_null() { 1.0 } else { 0.0 };
                    (model.to_string(), [1.0, tokens, n("cost"), fact["secs"].as_f64().unwrap_or(0.0), 0.0, 0.0, uncounted])
                }
                Some("job") => {
                    let passed = fact["passed"] == true;
                    (String::new(), [0.0, 0.0, 0.0, 0.0, f64::from(u8::from(passed)), f64::from(u8::from(!passed)), 0.0])
                }
                _ => continue,
            };
            let row = rows.entry((day, room.name.clone(), model)).or_default();
            row.iter_mut().zip(add).for_each(|(sum, n)| *sum += n);
        }
    }
    let rows: Vec<Value> = rows.into_iter().map(|((day, room, model), n)| json!([day, room, model, n[0], n[1], n[2], n[3], n[4], n[5], n[6]])).collect();
    json!({"today": desk::today_ymd(), "rows": rows})
}

/// The page as shown, wrapped so it opens by itself in a browser
pub fn export(data_dir: &Path, body: &str) -> Result<std::path::PathBuf, String> {
    const STYLE: &str = "body{background:#000;color:#ebebeb;font:15px/1.5 'Segoe UI',system-ui,sans-serif;max-width:900px;margin:40px auto;padding:0 20px}\
        .tiles{display:grid;grid-template-columns:repeat(auto-fit,minmax(150px,1fr));gap:2px}.tile{background:#0e0e0e;padding:14px}.tile b{display:block;font-size:28px}\
        .tile span,h2 small{color:#a5a5a5}.row{display:grid;grid-template-columns:200px 1fr 90px;gap:12px;align-items:center;margin:6px 0}\
        .row span{overflow:hidden;text-overflow:ellipsis;white-space:nowrap}.row i{display:block;height:10px;background:#fff601;border-radius:0 4px 4px 0}.row em{font-style:normal;text-align:right}";
    let folder = data_dir.join("metrics");
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let file = folder.join(format!("zwake-metrics-{}.html", desk::today_ymd()));
    let page = format!("<!doctype html><meta charset=\"utf-8\"><title>Zwake metrics</title><style>{STYLE}</style><h1>Zwake metrics</h1>{body}");
    std::fs::write(&file, page).map_err(|e| e.to_string())?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn rooms_add_up_once_and_the_export_is_one_file() {
        let root = std::env::temp_dir().join(format!("zwake-stats-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let room = root.join("room");
        std::fs::create_dir_all(room.join(".zwake")).unwrap();
        let turn = r#"{"t":"turn","day":"2026-12-23","model":"claude-haiku","secs":5,"usage":{"input":1,"output":2,"cache_read":3,"cache_write":4,"cost":0.5}}"#;
        std::fs::write(room.join(".zwake/metrics.jsonl"), format!("{turn}\n{turn}\n{{\"t\":\"job\",\"day\":\"2026-12-23\",\"passed\":true}}\n")).unwrap();
        let mut s = MainState::with_paths(root.join("data"), root.join("ws"), None, true, Arc::new(|| {}));
        for name in ["one", "two"] {
            s.add(crate::state::List::Room, name, "", "", &room.display().to_string());
        }
        let rows = gather(&s)["rows"].clone();
        assert_eq!(rows.as_array().unwrap().len(), 2, "one job row, one model row, the shared folder once: {rows}");
        assert_eq!(rows[1], json!(["2026-12-23", "one", "claude-haiku", 2.0, 20.0, 1.0, 10.0, 0.0, 0.0, 0.0]));
        let file = export(&root, "<p>hi</p>").unwrap();
        assert!(std::fs::read_to_string(file).unwrap().ends_with("<p>hi</p>"));
        let _ = std::fs::remove_dir_all(root);
    }
}
