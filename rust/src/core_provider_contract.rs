//! Shared built-in catalog and definition overlay rules. The consuming crate
//! supplies embedded_manifest! for its own checked-in asset directory.
use serde::Deserialize;
use serde_json::Value;

macro_rules! catalog {
    ($($id:literal),+ $(,)?) => {
        pub const BUILTIN_PROVIDER_IDS: &[&str] = &[$($id),+];
        const MANIFESTS: &[&[u8]] = &[$(embedded_manifest!($id)),+];
    };
}
catalog!(
    "claude",
    "codex",
    "copilot",
    "cursor-agent",
    "opencode",
    "grok",
    "command-code"
);

/// Decode only the versioned built-ins here. User definitions retain the
/// consumer's open wire schema and the accepted/distribution/legacy/user order.
pub fn embedded<T>(
    mut decode: impl FnMut(&[u8]) -> serde_json::Result<T>,
) -> serde_json::Result<Vec<T>> {
    #[derive(Deserialize)]
    struct Header<'a> {
        id: &'a str,
        schema_version: u32,
    }
    BUILTIN_PROVIDER_IDS
        .iter()
        .zip(MANIFESTS)
        .map(|(id, bytes)| {
            let header: Header<'_> = serde_json::from_slice(bytes)?;
            if header.id != *id || header.schema_version != 1 {
                return Err(serde::de::Error::custom(
                    "built-in manifest identity or version mismatch",
                ));
            }
            decode(bytes)
        })
        .collect()
}

/// Merge already-decoded provider definition objects. Arrays, explicit nulls,
/// false values and the entire source record replace the earlier value.
pub fn merge_definition(base: Value, overlay: Value) -> Value {
    match (base, overlay) {
        (Value::Object(mut base), Value::Object(overlay)) => {
            for (key, value) in overlay {
                let replace = key == "source";
                let slot = base.entry(key).or_insert(Value::Null);
                *slot = if replace {
                    value
                } else {
                    merge_definition(slot.take(), value)
                };
            }
            Value::Object(base)
        }
        (_, value) => value,
    }
}
