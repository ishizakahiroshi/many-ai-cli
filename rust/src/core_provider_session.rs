//! Provider session identity and ACP negotiation. Callers own filesystem access,
//! account binding and process lifetime.
use serde_json::Value;

pub fn uuid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(i, b)| {
            if [8, 13, 18, 23].contains(&i) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}
/// Longest folder name Claude Code uses before it cuts the name and adds a hash.
const CLAUDE_NAME_MAX: usize = 200;
/// The folder name Claude Code (read from 2.1.332) gives a working directory:
/// every UTF-16 unit that is not an ASCII letter or digit becomes `-`. A longer
/// name is cut at `CLAUDE_NAME_MAX` and a hash of the whole path follows.
pub fn claude_project_name(cwd: &str) -> String {
    let mut name: String = cwd
        .encode_utf16()
        .map(|unit| match u8::try_from(unit) {
            Ok(byte) if byte.is_ascii_alphanumeric() => char::from(byte),
            _ => '-',
        })
        .collect();
    if name.len() > CLAUDE_NAME_MAX {
        let hash = cwd.encode_utf16().fold(0i32, |hash, unit| {
            hash.wrapping_mul(31).wrapping_add(i32::from(unit))
        });
        let mut rest = hash.unsigned_abs();
        let mut digits = Vec::new();
        loop {
            digits.extend(char::from_digit(rest % 36, 36));
            rest /= 36;
            if rest == 0 {
                break;
            }
        }
        name.truncate(CLAUDE_NAME_MAX);
        name.push('-');
        name.extend(digits.iter().rev());
    }
    name
}
/// An AI CLI's own conversation id in the shape the Hub keeps on a session's
/// row and may later hand back to that CLI as an argument: letters, digits,
/// `-` and `_`, starting with a letter or digit, at most 128 bytes. A path or
/// an option is never such an id.
pub fn conversation_id_shape(id: &str) -> bool {
    id.len() <= 128
        && id.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
/// The conversation id a transcript file is named after, read from the name
/// alone (the file is not opened): a stem that is a UUID (`<uuid>.jsonl`), or
/// a stem that ends in `-<uuid>` (`rollout-<time>-<uuid>.jsonl`). The same
/// rule for every provider; a name without one gives `None`.
pub fn conversation_id_in_file_name(path: &std::path::Path) -> Option<String> {
    let stem = path.file_stem()?.to_str()?;
    if uuid(stem) {
        return Some(stem.to_owned());
    }
    let start = stem.len().checked_sub(37)? + 1;
    let tail = stem.get(start..)?;
    (stem.as_bytes()[start - 1] == b'-' && uuid(tail)).then(|| tail.to_owned())
}
pub fn codex_user_thread(parent: &str, source: &str) -> bool {
    parent.is_empty() && matches!(source, "" | "user")
}
pub fn valid_id_shape(id: &str) -> bool {
    id.as_bytes()
        .first()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"._-".contains(&c))
}
pub fn validate_subscription_id(id: &str) -> Result<(), String> {
    if id.is_empty() {
        return Err("subscription id is required".into());
    }
    if id.len() > 64 {
        return Err("subscription id is longer than 64 characters".into());
    }
    if !valid_id_shape(id) {
        return Err(format!(
            "subscription id {id:?} may only contain lowercase letters, digits, dot, underscore and hyphen, and must start with a letter or digit"
        ));
    }
    if id.contains("..") {
        return Err(format!(
            "subscription id {id:?} must not contain a \"..\" sequence"
        ));
    }
    if id == "auto" {
        return Err("subscription id \"auto\" is reserved for automatic selection".into());
    }
    Ok(())
}
pub fn claude_session_flag_present(args: &[String]) -> bool {
    args.iter().any(|arg| {
        matches!(
            arg.as_str(),
            "--session-id" | "--resume" | "-r" | "--continue" | "--fork-session"
        ) || arg.starts_with("--session-id=")
            || arg.starts_with("--resume=")
    })
}

pub mod acp {
    use super::Value;
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct AgentCapabilities {
        pub load_session: bool,
        pub list_sessions: bool,
        pub resume_session: bool,
        pub close_session: bool,
        pub image: bool,
        pub audio: bool,
        pub embedded_context: bool,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct AuthMethod {
        pub id: String,
        pub name: String,
        /// `agent` when the entry has no `type`, otherwise the given type
        /// (for example `terminal`).
        pub kind: String,
    }

    #[derive(Clone, Debug, PartialEq)]
    pub struct InitializeResult {
        pub protocol_version: u64,
        pub capabilities: AgentCapabilities,
        pub auth_methods: Vec<AuthMethod>,
        pub agent_name: Option<String>,
        pub agent_version: Option<String>,
        /// The untouched `result`, for callers that need a field not parsed here.
        pub raw: Value,
    }

    /// The only ACP protocol version this client speaks.
    pub const PROTOCOL_VERSION: u64 = 1;

    /// Parses an `initialize` result. Capability flags count only when present
    /// and not `false`/`null`.
    pub fn parse_initialize(raw: Value) -> Result<InitializeResult, String> {
        let version = raw
            .get("protocolVersion")
            .and_then(Value::as_u64)
            .ok_or_else(|| "initialize result has no protocolVersion".to_owned())?;
        if version != PROTOCOL_VERSION {
            return Err(format!(
                "the agent speaks protocol version {version}; this client speaks {PROTOCOL_VERSION}"
            ));
        }
        let present = |value: Option<&Value>| match value {
            None | Some(Value::Null) | Some(Value::Bool(false)) => false,
            Some(_) => true,
        };
        let caps = raw.get("agentCapabilities").unwrap_or(&Value::Null);
        let session = caps.get("sessionCapabilities");
        let prompt = caps.get("promptCapabilities");
        let capabilities = AgentCapabilities {
            load_session: present(caps.get("loadSession")),
            list_sessions: present(session.and_then(|s| s.get("list"))),
            resume_session: present(session.and_then(|s| s.get("resume"))),
            close_session: present(session.and_then(|s| s.get("close"))),
            image: present(prompt.and_then(|p| p.get("image"))),
            audio: present(prompt.and_then(|p| p.get("audio"))),
            embedded_context: present(prompt.and_then(|p| p.get("embeddedContext"))),
        };
        let auth_methods = raw
            .get("authMethods")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(|method| {
                        Some(AuthMethod {
                            id: method.get("id")?.as_str()?.to_owned(),
                            name: method
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_owned(),
                            kind: method
                                .get("type")
                                .and_then(Value::as_str)
                                .unwrap_or("agent")
                                .to_owned(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let info = raw.get("agentInfo");
        Ok(InitializeResult {
            protocol_version: version,
            capabilities,
            auth_methods,
            agent_name: info
                .and_then(|i| i.get("name"))
                .and_then(Value::as_str)
                .map(str::to_owned),
            agent_version: info
                .and_then(|i| i.get("version"))
                .and_then(Value::as_str)
                .map(str::to_owned),
            raw,
        })
    }
}

pub fn grok_uuid_millis(id: &str) -> Option<u64> {
    let value = id.replace('-', "");
    if value.len() != 32 || value.as_bytes()[12] != b'7' {
        return None;
    }
    u64::from_str_radix(value.get(..12)?, 16).ok()
}
pub fn grok_path_unescape(raw: &str) -> Option<String> {
    let mut bytes = Vec::new();
    let mut source = raw.bytes();
    while let Some(byte) = source.next() {
        if byte == b'%' {
            let h = char::from(source.next()?).to_digit(16)?;
            let l = char::from(source.next()?).to_digit(16)?;
            bytes.push((h * 16 + l) as u8);
        } else {
            bytes.push(byte);
        }
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    const ID: &str = "0f0e0d0c-0b0a-4908-8706-050403020100";
    #[test]
    fn a_conversation_id_is_read_from_the_file_name_only_in_the_two_known_shapes() {
        let id = |name: &str| conversation_id_in_file_name(&Path::new("synthetic").join(name));
        assert_eq!(id(&format!("{ID}.jsonl")).as_deref(), Some(ID));
        assert_eq!(
            id(&format!("rollout-2026-01-02T03-04-05-{ID}.jsonl")).as_deref(),
            Some(ID)
        );
        for name in [
            "transcript.jsonl".to_owned(),
            "synthetic-session.jsonl".to_owned(),
            format!("rollout{ID}.jsonl"),
            format!("{ID}-suffix.jsonl"),
            format!("x{ID}.jsonl"),
            ID[1..].to_owned() + ".jsonl",
            String::new(),
        ] {
            assert_eq!(id(&name), None, "{name}");
        }
    }
    #[test]
    fn only_an_argument_safe_conversation_id_is_kept() {
        for good in [ID, "sess_a", "A1-b2"] {
            assert!(conversation_id_shape(good), "{good}");
        }
        let long = "a".repeat(129);
        for bad in [
            "",
            "-rf",
            "_x",
            "../x",
            "a b",
            "a/b",
            r"a\b",
            "--resume",
            long.as_str(),
        ] {
            assert!(!conversation_id_shape(bad), "{bad}");
        }
    }
}
