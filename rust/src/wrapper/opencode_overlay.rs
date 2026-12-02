//! Construct the temporary permission document without touching the filesystem.
use serde_json::{Value, json};
use std::io;

pub fn permissions(
    original: Option<&[u8]>,
    permission: &str,
    deny: &[String],
) -> io::Result<Vec<u8>> {
    let mut doc = match original {
        Some(bytes) => serde_json::from_slice::<Value>(bytes).map_err(io::Error::other)?,
        None => json!({}),
    };
    if doc.is_null() {
        doc = json!({});
    }
    let object = doc.as_object_mut().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "opencode.json must be an object",
        )
    })?;
    let perms = object.entry("permission").or_insert(json!({}));
    if !perms.is_object() {
        *perms = json!({});
    }
    perms["*"] = permission.into();
    if !deny.is_empty() {
        if !perms.get("bash").is_some_and(Value::is_object) {
            perms["bash"] = json!({});
        }
        perms["bash"]["*"] = permission.into();
        for pattern in deny {
            perms["bash"][pattern] = "deny".into();
        }
    }
    serde_json::to_vec_pretty(&doc).map_err(io::Error::other)
}
