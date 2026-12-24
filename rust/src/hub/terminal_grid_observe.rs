//! Temporary observation sink for terminal grid size. Debug builds only.
//! Accepts sizes and per-row occupied columns. Rejects any other field.

use super::http::{Request, Response, require_method};
use crate::config::{Resource, RuntimePaths};
use serde_json::{Map, Value};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
};

pub const PATH: &str = "/api/debug/terminal-grid-observe";
const LOG_NAME: &str = "terminal-grid-observe.ndjson";
const MAX_BODY: usize = 16 * 1024;
const MAX_FILE: u64 = 1024 * 1024;

pub fn methods(path: &str) -> Option<&'static [&'static str]> {
    (path == PATH).then_some(&["POST"][..])
}

pub fn handle(request: &Request, paths: &RuntimePaths) -> Response {
    if let Err(response) = require_method(request, &["POST"]) {
        return response;
    }
    if request.body.len() > MAX_BODY {
        return Response::error(413, "too_large", "observation body is too large");
    }
    let value: Value = match serde_json::from_slice(&request.body) {
        Ok(value) => value,
        Err(_) => return Response::error(400, "bad_request", "invalid json"),
    };
    let Some(record) = sanitize(&value) else {
        return Response::error(400, "bad_request", "observation fields rejected");
    };
    let dir = paths.resource(Resource::Logs);
    if let Err(error) = append_record(&dir, &record) {
        let _ = error;
        return Response::error(500, "write_failed", "observation log was not written");
    }
    Response::json(200, &serde_json::json!({"ok": true}))
}

fn sanitize(value: &Value) -> Option<Value> {
    let object = value.as_object()?;
    let mut out = Map::new();
    for (key, item) in object {
        let kept = match key.as_str() {
            "at" | "channel" | "provider" | "lastSent" | "outcome" | "reason" => {
                Value::String(safe_text(item, key)?)
            }
            "sessionId" | "cols" | "rows" | "prevCols" | "prevRows" | "elemW" | "elemH"
            | "ptyCols" | "ptyRows" => Value::from(safe_int(item)?),
            "cellW" | "cellH" => Value::from(safe_float(item)?),
            "forceVisualFit" | "suppressed" | "applied" => Value::Bool(item.as_bool()?),
            "occupied" => Value::Array(safe_occupied(item)?),
            _ => return None,
        };
        out.insert(key.clone(), kept);
    }
    let channel = out.get("channel")?.as_str()?;
    if !matches!(
        channel,
        "geo.fit" | "geo.send" | "geo.apply" | "geo.scroll" | "geo.sample"
    ) {
        return None;
    }
    let session_id = out.get("sessionId")?.as_i64()?;
    let cols = out.get("cols")?.as_i64()?;
    let rows = out.get("rows")?.as_i64()?;
    if session_id <= 0 || cols <= 0 || rows <= 0 || cols > 500 || rows > 200 {
        return None;
    }
    if let Some(occupied) = out.get("occupied").and_then(Value::as_array)
        && occupied.len() != rows as usize
    {
        return None;
    }
    Some(Value::Object(out))
}

fn safe_text(item: &Value, key: &str) -> Option<String> {
    let text = item.as_str()?;
    let max = if key == "at" { 40 } else { 64 };
    if text.len() > max {
        return None;
    }
    let ok = text.bytes().all(|byte| {
        byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':' | b'+' | b'x')
    });
    ok.then(|| text.to_string())
}

fn safe_int(item: &Value) -> Option<i64> {
    let number = item.as_i64().or_else(|| item.as_f64().map(|n| n as i64))?;
    (-1..=100_000).contains(&number).then_some(number)
}

fn safe_float(item: &Value) -> Option<f64> {
    let number = item.as_f64()?;
    (number.is_finite() && (-1.0..=1000.0).contains(&number)).then_some(number)
}

fn safe_occupied(item: &Value) -> Option<Vec<Value>> {
    let rows = item.as_array()?;
    if rows.len() > 200 {
        return None;
    }
    let mut out = Vec::with_capacity(rows.len());
    for cell in rows {
        let column = cell.as_i64()?;
        if !(-1..=500).contains(&column) {
            return None;
        }
        out.push(Value::from(column));
    }
    Some(out)
}

fn append_record(dir: &Path, record: &Value) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let path = dir.join(LOG_NAME);
    if path.is_file() && fs::metadata(&path)?.len() >= MAX_FILE {
        return Ok(());
    }
    let mut line = serde_json::to_vec(record).map_err(std::io::Error::other)?;
    line.push(b'\n');
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(&line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_sizes_and_rejects_terminal_text() {
        let ok = serde_json::json!({
            "at": "2026-12-25T00:00:00.000Z",
            "channel": "geo.fit",
            "sessionId": 12,
            "provider": "example",
            "cols": 114,
            "rows": 32,
            "elemW": 812,
            "elemH": 549,
            "cellW": 7.0,
            "cellH": 17.0,
            "lastSent": "114x32",
            "occupied": vec![10; 32]
        });
        assert!(sanitize(&ok).is_some());
        let mut bad = ok.clone();
        bad["text"] = Value::String("screen body".into());
        assert!(sanitize(&bad).is_none());
    }
}
