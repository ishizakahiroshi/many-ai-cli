//! Metadata-only file selection from the canonical registered identity.
use crate::{
    application::session_observations::subagents::{
        artifact_metadata, directory_metadata, entries, open_artifact,
    },
    config::RuntimePaths,
    proto::{
        core::TranscriptSessionIdentity,
        time::{Timestamp, parse_rfc3339, utc},
        unicode::{simple_fold_key, simple_lower},
        wire::{self, Field, Schema},
    },
};
use chrono::{Datelike, Local};
use serde::{Deserialize, Serialize};
use std::{
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
    time::Duration,
};
#[derive(Clone, Default, Serialize)]
pub struct Location {
    pub available: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub path: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
}
impl Location {
    pub(super) fn found(path: PathBuf, label: &str) -> Self {
        Self {
            available: true,
            path: path.to_string_lossy().into_owned(),
            label: label.into(),
            ..Default::default()
        }
    }
    fn missing(reason: &str) -> Self {
        Self {
            reason: reason.into(),
            ..Default::default()
        }
    }
    pub(super) fn missing_owned(reason: String) -> Self {
        Self {
            reason,
            ..Default::default()
        }
    }
}
pub(super) fn existing_file(paths: &RuntimePaths, path: &Path) -> bool {
    artifact_metadata(paths, path).is_ok_and(|v| !v.is_dir())
}
pub(super) fn existing_dir(paths: &RuntimePaths, path: &Path) -> bool {
    directory_metadata(paths, path).is_ok_and(|v| v.is_dir())
}
pub(super) fn home(value: &str, home: &str, suffix: &str) -> Option<PathBuf> {
    if !super::trim_space(value).is_empty() {
        Some(super::trim_space(value).into())
    } else if !super::trim_space(home).is_empty() {
        Some(Path::new(home).join(suffix))
    } else {
        None
    }
}
pub(super) fn same_path(a: &str, b: &str) -> bool {
    let clean = |v: &str| {
        crate::files::scope::clean(Path::new(
            &v.replace('/', if cfg!(windows) { "\\" } else { "/" }),
        ))
        .to_string_lossy()
        .into_owned()
    };
    simple_fold_key(&clean(a)) == simple_fold_key(&clean(b))
}
pub(super) fn distance(a: Timestamp, b: Timestamp) -> Option<Duration> {
    a.duration_since(b).or_else(|_| b.duration_since(a)).ok()
}
pub(super) fn read_metadata(paths: &RuntimePaths, path: &Path) -> io::Result<Vec<u8>> {
    // Whole-file metadata has no body persistence. Refuse oversized opaque
    // metadata instead of allocating unbounded data from a provider artifact.
    let mut bytes = Vec::new();
    open_artifact(paths, path)?
        .take(8 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 8 * 1024 * 1024 {
        return Err(io::Error::other("provider metadata too large"));
    }
    Ok(bytes)
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Meta {
    #[serde(rename = "type")]
    kind: String,
    cwd: String,
    timestamp: String,
    #[serde(rename = "sessionId")]
    _session_id: String,
    #[serde(rename = "id")]
    _id: String,
    #[serde(rename = "createdAtMs")]
    created_ms: i64,
    payload: Payload,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Payload {
    cwd: String,
    timestamp: String,
    thread_source: String,
    parent_thread_id: String,
}
macro_rules! fields {($($name:literal=>$kind:literal),*)=>{&[$(Field{name:$name,kind:$kind}),*]};}
const SCHEMAS: &[Schema] = &[
    Schema {
        name: "HistoryClaudeMeta",
        fields: fields!("sessionId"=>"string","cwd"=>"string","timestamp"=>"string"),
    },
    Schema {
        name: "HistoryCodexMeta",
        fields: fields!("type"=>"string","payload"=>"HistoryCodexPayload"),
    },
    Schema {
        name: "HistoryCodexPayload",
        fields: fields!("cwd"=>"string","timestamp"=>"string","thread_source"=>"string","parent_thread_id"=>"string"),
    },
    Schema {
        name: "HistoryCommandMeta",
        fields: fields!("type"=>"string","id"=>"string","cwd"=>"string","timestamp"=>"string"),
    },
    Schema {
        name: "HistoryCursorMeta",
        fields: fields!("cwd"=>"string","createdAtMs"=>"int"),
    },
];
fn decode_meta(bytes: &[u8], kind: &str) -> Option<Meta> {
    wire::decode_go_json_members(bytes).ok()?;
    wire::decode_http_schema(bytes, kind, SCHEMAS).ok()
}
fn metadata_lines(paths: &RuntimePaths, path: &Path, count: usize, kind: &str) -> Option<Meta> {
    let mut reader = BufReader::with_capacity(64 * 1024, open_artifact(paths, path).ok()?);
    let mut line = vec![];
    for _ in 0..count {
        line.clear();
        let n = reader
            .by_ref()
            .take(4 * 1024 * 1024 + 1)
            .read_until(b'\n', &mut line)
            .ok()?;
        if n == 0
            || line.len() > 4 * 1024 * 1024
            || (line.len() == 4 * 1024 * 1024 && line.last() != Some(&b'\n'))
        {
            return None;
        }
        let Some(meta) = decode_meta(&line, kind) else {
            continue;
        };
        if kind == "HistoryCodexMeta" {
            return (meta.kind == "session_meta").then_some(meta);
        }
        if kind == "HistoryCommandMeta" {
            return Some(meta);
        }
        if !meta.cwd.is_empty() && !meta.timestamp.is_empty() {
            return Some(meta);
        }
    }
    None
}
pub(super) fn uuid(value: &str) -> bool {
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
pub(crate) fn claude_project_name(cwd: &str) -> String {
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
/// The path a link leads to, written the way a process sees its working
/// directory (without the Windows `\\?\` prefix).
fn real_path(path: &Path) -> Option<String> {
    if !path.is_absolute() {
        return None;
    }
    let real = std::fs::canonicalize(path)
        .ok()?
        .into_os_string()
        .into_string()
        .ok()?;
    if !cfg!(windows) {
        return Some(real);
    }
    Some(if let Some(share) = real.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{share}")
    } else {
        real.strip_prefix(r"\\?\").unwrap_or(&real).to_owned()
    })
}
/// The spellings of a Claude session's working directory. When it was opened
/// through a link (a junction or symlink), Claude Code records the real path, so
/// that one comes first; the registered one is always last.
fn claude_cwds(cwd: &str) -> Vec<String> {
    let registered = crate::files::scope::clean(Path::new(cwd))
        .to_string_lossy()
        .into_owned();
    let real = real_path(Path::new(&registered)).filter(|real| !same_path(real, &registered));
    real.into_iter().chain([registered]).collect()
}
/// Every folder this session's conversations can be in, in `claude_cwds` order.
pub(super) fn claude_dirs(root: &Path, cwd: &str) -> Vec<PathBuf> {
    let projects = root.join("projects");
    let mut dirs: Vec<_> = claude_cwds(cwd)
        .iter()
        .map(|cwd| projects.join(claude_project_name(cwd)))
        .collect();
    dirs.dedup();
    dirs
}
/// The one folder to watch: the first of `claude_dirs` that exists, otherwise
/// the registered one.
pub(crate) fn claude_project_dir(paths: &RuntimePaths, root: &Path, cwd: &str) -> Option<PathBuf> {
    let mut dirs = claude_dirs(root, cwd);
    match dirs.iter().position(|dir| existing_dir(paths, dir)) {
        Some(found) => Some(dirs.swap_remove(found)),
        None => dirs.pop(),
    }
}
/// Admission of the `transcript_path` Claude hands to its statusLine.
/// Yields the conversation id only for `<claude dir>/projects/<cwd name>/<UUID>.jsonl`
/// of this very identity, so a forged path cannot point `exact` at another directory.
/// The file itself is not opened or required to exist.
pub fn claude_conversation_id(identity: &TranscriptSessionIdentity, raw: &str) -> Option<String> {
    if identity.provider != "claude" || identity.cwd.is_empty() {
        return None;
    }
    let root = home(&identity.claude_dir, &identity.home_dir, ".claude")?;
    let path = crate::files::scope::clean(Path::new(raw.trim()));
    if !path.is_absolute()
        || !path
            .extension()
            .and_then(|v| v.to_str())
            .is_some_and(|v| v.eq_ignore_ascii_case("jsonl"))
    {
        return None;
    }
    let id = path.file_stem()?.to_str()?;
    let parent = path.parent()?.to_string_lossy();
    if !uuid(id)
        || !claude_dirs(&root, &identity.cwd)
            .iter()
            .any(|dir| same_path(&parent, &dir.to_string_lossy()))
    {
        return None;
    }
    Some(id.to_owned())
}
/// A working directory as a folder name: lower case letters and digits, every
/// other run replaced by one `-`; `root` when nothing is left.
pub(super) fn slug_alnum(cwd: &str) -> String {
    let mut slug = String::new();
    for c in simple_lower(super::trim_space(cwd)).chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        "root".into()
    } else {
        slug.into()
    }
}
pub(super) fn trim_cwd(cwd: &str) -> Option<&str> {
    (!cwd.is_empty()).then_some(cwd)
}
#[cfg(test)]
pub(super) fn command_dir(home: &str, cwd: &str) -> PathBuf {
    Path::new(home)
        .join(".commandcode/projects")
        .join(slug_alnum(cwd))
}
fn exact(paths: &RuntimePaths, dir: &Path, id: &str) -> Option<PathBuf> {
    if !uuid(id) {
        return None;
    }
    let path = dir.join(format!("{id}.jsonl"));
    existing_file(paths, &path).then_some(path)
}
fn nearest(
    paths: &RuntimePaths,
    dirs: &[PathBuf],
    identity: &TranscriptSessionIdentity,
    kind: &str,
) -> Option<PathBuf> {
    let started = parse_rfc3339(&identity.started_at).ok()?;
    let cwds = if kind == "HistoryClaudeMeta" {
        claude_cwds(&identity.cwd)
    } else {
        vec![identity.cwd.clone()]
    };
    let mut best: Option<(PathBuf, Duration)> = None;
    let mut second = None;
    for dir in dirs {
        for entry in entries(paths, dir).unwrap_or_default() {
            if entry.is_dir || !entry.name.ends_with(".jsonl") {
                continue;
            }
            let path = dir.join(entry.name);
            let Some(meta) = metadata_lines(
                paths,
                &path,
                if kind == "HistoryClaudeMeta" { 8 } else { 1 },
                kind,
            ) else {
                continue;
            };
            let (cwd, stamp) = if kind == "HistoryCodexMeta" {
                if !meta.payload.parent_thread_id.is_empty()
                    || !matches!(meta.payload.thread_source.as_str(), "" | "user")
                {
                    continue;
                }
                (meta.payload.cwd, meta.payload.timestamp)
            } else {
                if kind == "HistoryCommandMeta" && meta.kind != "session" {
                    continue;
                }
                (meta.cwd, meta.timestamp)
            };
            if !cwds.iter().any(|own| same_path(&cwd, own)) {
                continue;
            }
            let Ok(stamp) = parse_rfc3339(&stamp) else {
                continue;
            };
            // A new Codex rollout may appear only after the first input. Never
            // bind an older conversation while waiting for this one to appear.
            let delta = if kind == "HistoryCodexMeta" {
                stamp.duration_since(started).ok()
            } else {
                distance(stamp, started)
            };
            let Some(delta) = delta else {
                continue;
            };
            if delta > Duration::from_secs(600) {
                continue;
            }
            if best.as_ref().is_none_or(|(_, d)| delta < *d) {
                if let Some((_, delta)) = &best {
                    second = Some(*delta);
                }
                best = Some((path, delta));
            } else if second.is_none_or(|d| delta < d) {
                second = Some(delta);
            }
        }
    }
    let (path, best) = best?;
    if second.is_some_and(|second| {
        if kind == "HistoryClaudeMeta" {
            second == best
        } else {
            second.saturating_sub(best) < Duration::from_secs(1)
        }
    }) {
        None
    } else {
        Some(path)
    }
}
pub fn structured_path(
    paths: &RuntimePaths,
    identity: &TranscriptSessionIdentity,
) -> Option<PathBuf> {
    if identity.cwd.is_empty() {
        return None;
    }
    if let Some(t) = super::declared::declaration(&identity.provider) {
        return super::declared::find(paths, identity, &t);
    }
    match identity.provider.as_str() {
        "claude" => {
            let root = home(&identity.claude_dir, &identity.home_dir, ".claude")?;
            let dirs = claude_dirs(&root, &identity.cwd);
            if !identity.agent_session_id.is_empty() {
                dirs.iter()
                    .find_map(|dir| exact(paths, dir, &identity.agent_session_id))
            } else {
                nearest(paths, &dirs, identity, "HistoryClaudeMeta")
            }
        }
        "codex" => {
            let root = home(&identity.codex_home, &identity.home_dir, ".codex")?;
            if !identity.native_log_path.is_empty()
                && existing_file(paths, Path::new(&identity.native_log_path))
            {
                return Some(identity.native_log_path.clone().into());
            }
            let date = utc(parse_rfc3339(&identity.started_at).ok()?)
                .ok()?
                .with_timezone(&Local)
                .date_naive();
            let dirs = [-1, 0, 1]
                .into_iter()
                .map(|offset| {
                    let day = date + chrono::Duration::days(offset);
                    root.join("sessions").join(format!(
                        "{:04}/{:02}/{:02}",
                        day.year(),
                        day.month(),
                        day.day()
                    ))
                })
                .collect::<Vec<_>>();
            nearest(paths, &dirs, identity, "HistoryCodexMeta")
        }
        _ => None,
    }
}
pub fn location(paths: &RuntimePaths, identity: &TranscriptSessionIdentity) -> Location {
    let missing = Location::missing;
    if let Some(t) = super::declared::declaration(&identity.provider) {
        return super::declared::location(paths, identity, &t);
    }
    match identity.provider.as_str() {
        "claude" => {
            let Some(root) = home(&identity.claude_dir, &identity.home_dir, ".claude") else {
                return missing("Claude project directory is unavailable");
            };
            if identity.cwd.is_empty() {
                return missing("Claude project directory is unavailable");
            }
            let dirs = claude_dirs(&root, &identity.cwd);
            if !identity.agent_session_id.is_empty() {
                return dirs
                    .iter()
                    .find_map(|dir| exact(paths, dir, &identity.agent_session_id))
                    .map(|v| Location::found(v, "Claude Code transcript"))
                    .unwrap_or_else(|| missing("Claude Code transcript file not found yet"));
            }
            dirs.into_iter()
                .find(|dir| existing_dir(paths, dir))
                .map(|dir| Location::found(dir, "Claude Code project transcripts"))
                .unwrap_or_else(|| missing("Claude Code transcript directory not found yet"))
        }
        "codex" => {
            if identity.cwd.is_empty()
                || home(&identity.codex_home, &identity.home_dir, ".codex").is_none()
            {
                return missing("Codex home directory is unavailable");
            }
            structured_path(paths, identity)
                .map(|v| Location::found(v, "Codex rollout transcript"))
                .unwrap_or_else(|| {
                    missing("Codex rollout log is available after the first completed turn")
                })
        }
        "grok" => {
            if home(&identity.grok_home, &identity.home_dir, ".grok").is_none()
                || identity.cwd.is_empty()
            {
                return missing("Grok session directory is unavailable");
            }
            if parse_rfc3339(&identity.started_at).is_err() {
                return missing("Grok session start time is unavailable");
            }
            super::grok::resolve_grok(paths, identity)
                .map(|v| Location::found(v, "Grok Build chat history"))
                .unwrap_or_else(|| missing("Grok Build chat history not found yet"))
        }
        "copilot" | "cursor-agent" => {
            let provider = if identity.provider == "copilot" {
                "Copilot"
            } else {
                "Cursor Agent"
            };
            if identity.home_dir.is_empty() || identity.cwd.is_empty() {
                return missing(&format!("{provider} session directory is unavailable"));
            }
            let Ok(started) = parse_rfc3339(&identity.started_at) else {
                return missing(&format!("{provider} session start time is unavailable"));
            };
            let root = Path::new(&identity.home_dir).join(if identity.provider == "copilot" {
                ".copilot/session-state"
            } else {
                ".cursor/chats"
            });
            let mut dirs = Vec::new();
            for entry in entries(paths, &root)
                .unwrap_or_default()
                .into_iter()
                .filter(|v| v.is_dir)
            {
                let dir = root.join(entry.name);
                if identity.provider == "copilot" {
                    dirs.push(dir);
                } else {
                    for entry in entries(paths, &dir)
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|v| v.is_dir)
                    {
                        dirs.push(dir.join(entry.name));
                    }
                }
            }
            let mut best: Option<(PathBuf, Duration)> = None;
            for dir in dirs {
                let meta = if identity.provider == "copilot" {
                    let Ok(bytes) = read_metadata(paths, &dir.join("workspace.yaml")) else {
                        continue;
                    };
                    #[derive(Default, Deserialize)]
                    #[serde(default)]
                    struct Workspace {
                        cwd: String,
                        created_at: String,
                    }
                    const SCHEMA: &[crate::config::YamlSchema] = &[crate::config::YamlSchema {
                        name: "HistoryCopilotWorkspace",
                        fields: &[
                            crate::config::YamlField {
                                name: "cwd",
                                kind: "string",
                            },
                            crate::config::YamlField {
                                name: "created_at",
                                kind: "string",
                            },
                        ],
                    }];
                    let Ok(raw) = std::str::from_utf8(&bytes) else {
                        continue;
                    };
                    let Ok(decoded) =
                        crate::config::decode_yaml_schema(raw, "HistoryCopilotWorkspace", SCHEMA)
                    else {
                        continue;
                    };
                    let value: Workspace = if decoded.is_null() {
                        Workspace::default()
                    } else {
                        let Ok(value) = serde_json::from_value(decoded) else {
                            continue;
                        };
                        value
                    };
                    let Ok(stamp) = parse_rfc3339(&value.created_at) else {
                        continue;
                    };
                    (value.cwd, stamp)
                } else {
                    let Ok(bytes) = read_metadata(paths, &dir.join("meta.json")) else {
                        continue;
                    };
                    let Some(value) = decode_meta(&bytes, "HistoryCursorMeta") else {
                        continue;
                    };
                    let sec = value.created_ms.div_euclid(1000);
                    let Ok(stamp) = Timestamp::from_unix(
                        sec,
                        (value.created_ms.rem_euclid(1000) * 1_000_000) as u32,
                    ) else {
                        continue;
                    };
                    (value.cwd, stamp)
                };
                if !same_path(&meta.0, &identity.cwd) {
                    continue;
                }
                let Some(delta) = distance(meta.1, started) else {
                    continue;
                };
                if delta <= Duration::from_secs(600)
                    && best.as_ref().is_none_or(|(_, d)| delta <= *d)
                {
                    best = Some((dir, delta));
                }
            }
            if let Some((path, _)) = best {
                Location::found(
                    path,
                    if identity.provider == "copilot" {
                        "GitHub Copilot CLI session state"
                    } else {
                        "Cursor Agent CLI chat"
                    },
                )
            } else {
                missing(if identity.provider == "copilot" {
                    "Copilot session state not found yet"
                } else {
                    "Cursor Agent chat history not found yet"
                })
            }
        }
        _ => missing("This provider's native transcript location is not supported yet"),
    }
}
/// The hand-written lookups the declaration replaced, kept as an oracle so the
/// tests can show that the declared lookup gives the same answers.
#[cfg(test)]
pub(super) mod legacy {
    use super::*;
    pub fn command_structured_path(
        paths: &RuntimePaths,
        identity: &TranscriptSessionIdentity,
    ) -> Option<PathBuf> {
        if identity.cwd.is_empty() || super::super::trim_space(&identity.home_dir).is_empty() {
            return None;
        }
        let dir = command_dir(&identity.home_dir, &identity.cwd);
        exact(paths, &dir, &identity.agent_session_id)
            .or_else(|| nearest(paths, &[dir], identity, "HistoryCommandMeta"))
    }
    pub fn command_location(
        paths: &RuntimePaths,
        identity: &TranscriptSessionIdentity,
    ) -> Location {
        if identity.home_dir.is_empty() || identity.cwd.is_empty() {
            return Location::missing("Command Code project directory is unavailable");
        }
        if let Some(path) = command_structured_path(paths, identity) {
            return Location::found(path, "Command Code session transcript");
        }
        let dir = command_dir(&identity.home_dir, &identity.cwd);
        if existing_dir(paths, &dir) {
            Location::found(dir, "Command Code project transcripts")
        } else {
            Location::missing("Command Code transcript not found yet")
        }
    }
    pub fn opencode_location(
        paths: &RuntimePaths,
        identity: &TranscriptSessionIdentity,
    ) -> Location {
        if identity.home_dir.is_empty() {
            return Location::missing("opencode home directory is unavailable");
        }
        let path = Path::new(&identity.home_dir).join(".local/share/opencode/opencode.db");
        if existing_file(paths, &path) {
            Location::found(
                path,
                "opencode session store (shared across all sessions, not scoped to this one)",
            )
        } else {
            Location::missing("opencode session store not found")
        }
    }
}
