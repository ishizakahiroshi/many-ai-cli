//! Edit records read back from the transcripts Claude Code and Codex already
//! write. Nothing here installs a hook or asks the Hub; it only reads files.
//!
//! Neither format is a published contract, so every reader accepts only the
//! shapes it knows. A record that looks like an edit but has another shape is
//! counted as unreadable, and when its path can be told, every hunk in that
//! file is left unknown instead of being guessed.
//!
//! - Claude Code: a `toolUseResult` object with a top-level `filePath` and a
//!   `structuredPatch` (Edit, MultiEdit, Write over an existing file) or
//!   `type: "create"` with `content` (Write of a new file). `originalFile` is
//!   never used. A NotebookEdit result (`notebook_path`) is a known shape whose
//!   JSON cells cannot be matched line by line, so its path is unreadable too.
//!   Transcripts below `<session>/subagents/` belong to that session and carry
//!   the agent id as the child mark.
//! - Codex: `event_msg` / `item_completed` whose item is a `FileChange` with
//!   status `completed`; `changes` maps each path to `add` (content), `update`
//!   (unified diff, optional `move_path`) or `delete`. Other statuses are
//!   failed applications and are not recorded. The older `custom_tool_call`
//!   named `apply_patch` counts only once its output reports success. Patches
//!   embedded in a command run (`exec`, shell) are never parsed.
//!
//! Reading budget: this follows `session_observations::subagents` — the same
//! path check and artifact opener ([`artifacts::check_path`],
//! [`artifacts::read_head`], [`artifacts::read_tail`]) and byte caps in the
//! spirit of its `ReadBudget`. The caps are larger, because an edit can be
//! anywhere in a transcript, not only in its tail: a transcript above
//! [`Limits::file_bytes`] is read from its tail only and counted as partly
//! read, and one record above [`Limits::record_bytes`] is not parsed.
use crate::application::session_observations::subagents as artifacts;
use crate::config::RuntimePaths;
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// The provider ids whose transcripts these readers understand.
pub const CLAUDE: &str = "claude";
pub const CODEX: &str = "codex";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Claude,
    Codex,
}
impl Format {
    pub fn provider(self) -> &'static str {
        match self {
            Format::Claude => CLAUDE,
            Format::Codex => CODEX,
        }
    }
}

/// One directory of transcripts: a Claude Code `projects` folder or a Codex
/// `sessions` folder, with the label of the home it belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub format: Format,
    pub root: PathBuf,
    pub home: String,
}

#[derive(Clone, Debug)]
pub struct Limits {
    /// Bytes read from one transcript; a larger one is read from its tail.
    pub file_bytes: u64,
    /// Bytes read over all transcripts of one run.
    pub total_bytes: u64,
    /// One record (line) above this is not parsed.
    pub record_bytes: usize,
    /// Transcripts looked at in one run.
    pub max_files: usize,
    /// Transcripts not written within this long are skipped (the providers'
    /// own default clean-up period).
    pub retention: Duration,
    /// A session whose transcript was written within this long is shown as
    /// recently active.
    pub recent: Duration,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            file_bytes: 64 * 1024 * 1024,
            total_bytes: 16 * 1024 * 1024 * 1024,
            record_bytes: 4 * 1024 * 1024,
            max_files: 50_000,
            retention: Duration::from_secs(60 * 24 * 60 * 60),
            recent: Duration::from_secs(15 * 60),
        }
    }
}

/// Who wrote an edit: the provider's own session id, and the agent id when a
/// sub-agent of that session wrote it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct Writer {
    pub provider: String,
    pub session: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct SessionInfo {
    pub home: String,
    /// The session that started this one, when the transcript says so.
    pub parent: Option<String>,
    pub cwd: Option<String>,
    pub last_write: Option<SystemTime>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditRecord {
    pub writer: Writer,
    /// The path as the transcript wrote it.
    pub path: String,
    pub added: Vec<String>,
    pub removed: Vec<String>,
    /// The record's own timestamp (RFC 3339), empty when it has none.
    pub at: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ReadStats {
    pub transcripts: usize,
    pub bytes: u64,
    /// Transcripts read from their tail only.
    pub partly_read: usize,
    /// Transcripts that could not be opened or read.
    pub unopened: usize,
    pub skipped_old: usize,
    /// Transcripts left unread because a run budget was used up.
    pub skipped_budget: usize,
    /// Records that looked like an edit in a shape these readers do not know.
    pub unreadable: usize,
    /// Codex file changes that did not apply.
    pub failed_changes: usize,
    pub edit_records: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Records {
    pub edits: Vec<EditRecord>,
    /// Paths named by unreadable records.
    pub unreadable_paths: BTreeSet<String>,
    /// Keyed by (provider, session id).
    pub sessions: BTreeMap<(String, String), SessionInfo>,
    pub stats: ReadStats,
}

/// Read every transcript below `sources`, within `limits`.
pub fn read_all(
    paths: &RuntimePaths,
    sources: &[Source],
    limits: &Limits,
    now: SystemTime,
) -> Records {
    let mut records = Records::default();
    let mut walk = Walk {
        paths,
        limits,
        now,
        files: Vec::new(),
        skipped_old: 0,
    };
    for source in sources {
        walk.dir(source, &source.root, 0);
    }
    records.stats.skipped_old = walk.skipped_old;
    let mut seen = BTreeSet::new();
    for (source, path, size, modified) in walk.files {
        if !seen.insert(path.clone()) {
            continue;
        }
        if records.stats.transcripts >= limits.max_files {
            records.stats.skipped_budget += 1;
            continue;
        }
        let want = size.min(limits.file_bytes);
        if records.stats.bytes.saturating_add(want) > limits.total_bytes {
            records.stats.skipped_budget += 1;
            continue;
        }
        read_file(paths, &source, &path, size, modified, limits, &mut records);
    }
    records
}

/// Finds the transcripts to read. Ones older than the retention period are
/// left out here, so many old transcripts cannot use up the file budget
/// before the recent ones are reached.
struct Walk<'a> {
    paths: &'a RuntimePaths,
    limits: &'a Limits,
    now: SystemTime,
    files: Vec<(Source, PathBuf, u64, Option<SystemTime>)>,
    skipped_old: usize,
}
impl Walk<'_> {
    fn dir(&mut self, source: &Source, dir: &Path, depth: usize) {
        if depth > 4 || self.files.len() >= self.limits.max_files.saturating_mul(2) {
            return;
        }
        let Ok(entries) = artifacts::entries(self.paths, dir) else {
            return;
        };
        for entry in entries {
            let path = dir.join(&entry.name);
            if entry.is_dir {
                self.dir(source, &path, depth + 1);
            } else if entry.name.ends_with(".jsonl")
                && let Ok(meta) = artifacts::artifact_metadata(self.paths, &path)
            {
                let modified = meta.modified().ok();
                let age = modified
                    .and_then(|m| self.now.duration_since(m).ok())
                    .unwrap_or_default();
                if age > self.limits.retention {
                    self.skipped_old += 1;
                } else {
                    self.files
                        .push((source.clone(), path, meta.len(), modified));
                }
            }
        }
    }
}

/// Read one transcript into `records`.
pub fn read_file(
    paths: &RuntimePaths,
    source: &Source,
    path: &Path,
    size: u64,
    modified: Option<SystemTime>,
    limits: &Limits,
    records: &mut Records,
) {
    let bytes = if artifacts::check_path(paths, path).is_err() {
        None
    } else if size > limits.file_bytes {
        artifacts::read_tail(paths, path, limits.file_bytes)
            .ok()
            .map(|mut bytes| {
                // The first line is cut; drop it.
                let cut = bytes.iter().position(|b| *b == b'\n').map_or(0, |i| i + 1);
                bytes.drain(..cut);
                records.stats.partly_read += 1;
                bytes
            })
    } else {
        artifacts::read_head(paths, path, limits.file_bytes).ok()
    };
    let Some(bytes) = bytes else {
        records.stats.unopened += 1;
        return;
    };
    records.stats.transcripts += 1;
    records.stats.bytes += bytes.len() as u64;
    let lines = bytes.split(|b| *b == b'\n').filter(|line| !line.is_empty());
    let found = match source.format {
        Format::Claude => claude::read(source, path, lines, limits, records),
        Format::Codex => codex::read(source, path, lines, limits, records),
    };
    if let Some(key) = found {
        let info = records.sessions.entry(key).or_default();
        info.home = source.home.clone();
        if modified > info.last_write {
            info.last_write = modified;
        }
    }
}

/// The JSON string value of the first `"<field>":"..."` after `anchor`,
/// looked for only near it. Used on records too large to parse, to still learn
/// which path they named.
fn string_near(line: &[u8], anchor: &[u8], field: &str, window: usize) -> Option<String> {
    let field = field.as_bytes();
    let start = find(line, anchor)? + anchor.len();
    let end = line.len().min(start + window);
    let mut key = Vec::with_capacity(field.len() + 4);
    key.push(b'"');
    key.extend_from_slice(field);
    key.extend_from_slice(b"\":\"");
    let at = start + find(&line[start..end], &key)? + key.len() - 1;
    json_string_at(line, at)
}

/// The JSON string that begins with the quote at `at`.
fn json_string_at(line: &[u8], at: usize) -> Option<String> {
    let mut index = at + 1;
    while index < line.len() {
        match line[index] {
            b'\\' => index += 2,
            b'"' => return serde_json::from_slice(&line[at..=index]).ok(),
            _ => index += 1,
        }
    }
    None
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    find(haystack, needle).is_some()
}

/// `+` / `-` lines of a unified diff body (hunk headers and context dropped).
fn diff_lines<'a>(lines: impl Iterator<Item = &'a str>) -> (Vec<String>, Vec<String>) {
    let mut added = Vec::new();
    let mut removed = Vec::new();
    for line in lines {
        if line.starts_with("+++ ") || line.starts_with("--- ") {
            continue;
        }
        if let Some(rest) = line.strip_prefix('+') {
            added.push(rest.trim_end_matches('\r').to_owned());
        } else if let Some(rest) = line.strip_prefix('-') {
            removed.push(rest.trim_end_matches('\r').to_owned());
        }
    }
    (added, removed)
}

fn content_lines(content: &str) -> Vec<String> {
    content
        .lines()
        .map(|line| line.trim_end_matches('\r').to_owned())
        .collect()
}

fn mark_unreadable(records: &mut Records, path: Option<String>) {
    records.stats.unreadable += 1;
    if let Some(path) = path.filter(|p| !p.is_empty()) {
        records.unreadable_paths.insert(path);
    }
}

mod claude {
    use super::*;

    /// The session and agent a Claude Code transcript belongs to, from its
    /// place: `<project>/<session>.jsonl` or
    /// `<project>/<session>/subagents/agent-<id>.jsonl`.
    fn identity(path: &Path) -> (String, Option<String>) {
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let parent = path.parent();
        if parent
            .and_then(Path::file_name)
            .is_some_and(|name| name == "subagents")
            && let Some(session) = parent
                .and_then(Path::parent)
                .and_then(Path::file_name)
                .map(|s| s.to_string_lossy().into_owned())
        {
            let agent = stem.strip_prefix("agent-").unwrap_or(&stem).to_owned();
            return (session, Some(agent));
        }
        (stem, None)
    }

    pub(super) fn read<'a>(
        source: &Source,
        path: &Path,
        lines: impl Iterator<Item = &'a [u8]>,
        limits: &Limits,
        records: &mut Records,
    ) -> Option<(String, String)> {
        let (session, agent) = identity(path);
        if session.is_empty() {
            return None;
        }
        let provider = source.format.provider().to_owned();
        let writer = Writer {
            provider: provider.clone(),
            session: session.clone(),
            agent,
        };
        let mut cwd: Option<String> = None;
        for line in lines {
            let edit = contains(line, b"\"toolUseResult\"");
            if line.len() > limits.record_bytes {
                if edit
                    && (contains(line, b"\"structuredPatch\"")
                        || contains(line, b"\"notebook_path\""))
                {
                    let path = string_near(line, b"\"toolUseResult\"", "filePath", 4096)
                        .or_else(|| string_near(line, b"\"toolUseResult\"", "notebook_path", 4096));
                    mark_unreadable(records, path);
                }
                continue;
            }
            let wants_cwd = cwd.is_none() && contains(line, b"\"cwd\"");
            if !edit && !wants_cwd {
                continue;
            }
            let value: Value = match serde_json::from_slice(line) {
                Ok(value) => value,
                Err(_) => {
                    if edit {
                        mark_unreadable(records, None);
                    }
                    continue;
                }
            };
            if cwd.is_none()
                && let Some(found) = value.get("cwd").and_then(Value::as_str)
            {
                cwd = Some(found.to_owned());
            }
            if edit {
                edit_record(&value, &writer, records);
            }
        }
        let key = (provider, session);
        let info = records.sessions.entry(key.clone()).or_default();
        if info.cwd.is_none() && writer.agent.is_none() {
            info.cwd = cwd;
        }
        Some(key)
    }

    fn edit_record(value: &Value, writer: &Writer, records: &mut Records) {
        let Some(result) = value.get("toolUseResult").and_then(Value::as_object) else {
            // A failed tool call keeps a string here.
            return;
        };
        if let Some(notebook) = result.get("notebook_path") {
            mark_unreadable(records, notebook.as_str().map(str::to_owned));
            return;
        }
        let Some(path) = result.get("filePath") else {
            return;
        };
        let Some(path) = path.as_str().map(str::to_owned) else {
            mark_unreadable(records, None);
            return;
        };
        let at = value
            .get("timestamp")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let patch = result.get("structuredPatch").and_then(Value::as_array);
        let kind = result.get("type").and_then(Value::as_str);
        let (added, removed) = match (kind, patch) {
            (Some("create"), Some(patch)) if patch.is_empty() => {
                match result.get("content").and_then(Value::as_str) {
                    Some(content) => (content_lines(content), Vec::new()),
                    None => return mark_unreadable(records, Some(path)),
                }
            }
            (None | Some("update") | Some("create"), Some(patch)) => {
                let mut body = Vec::new();
                for hunk in patch {
                    let Some(lines) = hunk.get("lines").and_then(Value::as_array) else {
                        return mark_unreadable(records, Some(path));
                    };
                    for line in lines {
                        let Some(line) = line.as_str() else {
                            return mark_unreadable(records, Some(path));
                        };
                        body.push(line);
                    }
                }
                diff_lines(body.into_iter())
            }
            _ => return mark_unreadable(records, Some(path)),
        };
        records.stats.edit_records += 1;
        records.edits.push(EditRecord {
            writer: writer.clone(),
            path,
            added,
            removed,
            at,
        });
    }
}

mod codex {
    use super::*;

    /// One file of a patch: its path, added lines and removed lines.
    pub(crate) type PatchFile = (String, Vec<String>, Vec<String>);

    /// A pending old-style `apply_patch` call, waiting for its output.
    struct Pending {
        changes: Vec<PatchFile>,
        at: String,
    }

    pub(super) fn read<'a>(
        source: &Source,
        path: &Path,
        lines: impl Iterator<Item = &'a [u8]>,
        limits: &Limits,
        records: &mut Records,
    ) -> Option<(String, String)> {
        let provider = source.format.provider().to_owned();
        let mut session: Option<String> = None;
        let mut parent: Option<String> = None;
        let mut cwd: Option<String> = None;
        let mut pending: HashMap<String, Pending> = HashMap::new();
        let mut found: Vec<EditRecord> = Vec::new();
        for line in lines {
            let file_change = contains(line, b"FileChange")
                || contains(line, b"fileChange")
                || contains(line, b"file_change");
            let old_patch = contains(line, b"\"custom_tool_call")
                && (contains(line, b"apply_patch")
                    || (!pending.is_empty() && contains(line, b"\"custom_tool_call_output\"")));
            let meta = session.is_none() && contains(line, b"\"session_meta\"");
            if line.len() > limits.record_bytes {
                if file_change && contains(line, b"\"item_completed\"") {
                    // The first path the change names, when it can be found.
                    let path = find(line, b"\"changes\":{\"")
                        .and_then(|at| json_string_at(line, at + b"\"changes\":{".len()));
                    mark_unreadable(records, path);
                } else if old_patch {
                    mark_unreadable(records, None);
                }
                continue;
            }
            if !(file_change || old_patch || meta) {
                continue;
            }
            let Ok(value) = serde_json::from_slice::<Value>(line) else {
                if file_change || old_patch {
                    mark_unreadable(records, None);
                }
                continue;
            };
            let payload = value.get("payload").unwrap_or(&Value::Null);
            let at = value
                .get("timestamp")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            match (
                value.get("type").and_then(Value::as_str),
                payload.get("type").and_then(Value::as_str),
            ) {
                (Some("session_meta"), _) => {
                    session = payload.get("id").and_then(Value::as_str).map(str::to_owned);
                    cwd = payload
                        .get("cwd")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    if let Some(origin) = payload.get("source").filter(|s| s.is_object()) {
                        parent = find_string(origin, "parent_thread_id");
                    }
                }
                (Some("event_msg"), Some("item_completed")) => {
                    item_completed(payload.get("item"), &at, records, &mut found);
                }
                (Some("response_item"), Some("custom_tool_call"))
                    if payload.get("name").and_then(Value::as_str) == Some("apply_patch") =>
                {
                    let call = payload.get("call_id").and_then(Value::as_str);
                    let input = payload.get("input").and_then(Value::as_str);
                    match (call, input.and_then(parse_apply_patch)) {
                        (Some(call), Some(changes)) => {
                            pending.insert(call.to_owned(), Pending { changes, at });
                        }
                        _ => mark_unreadable(records, None),
                    }
                }
                (Some("response_item"), Some("custom_tool_call_output")) => {
                    let Some(call) = payload.get("call_id").and_then(Value::as_str) else {
                        continue;
                    };
                    let Some(call) = pending.remove(call) else {
                        continue;
                    };
                    match patch_succeeded(payload.get("output")) {
                        Some(true) => {
                            for (path, added, removed) in call.changes {
                                found.push(EditRecord {
                                    writer: Writer {
                                        provider: provider.clone(),
                                        session: String::new(),
                                        agent: None,
                                    },
                                    path,
                                    added,
                                    removed,
                                    at: call.at.clone(),
                                });
                            }
                        }
                        Some(false) => records.stats.failed_changes += 1,
                        None => {
                            let paths = call.changes.into_iter().map(|(p, _, _)| p);
                            for path in paths {
                                mark_unreadable(records, Some(path));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        let session = session.or_else(|| {
            // rollout-<time>-<uuid>.jsonl
            let stem = path.file_stem()?.to_string_lossy().into_owned();
            (stem.len() >= 36).then(|| stem[stem.len() - 36..].to_owned())
        })?;
        for mut record in found {
            record.writer.provider = provider.clone();
            record.writer.session = session.clone();
            if !Path::new(&record.path).has_root() {
                // Old patches may name a path relative to the session folder.
                match &cwd {
                    Some(cwd) => {
                        record.path = Path::new(cwd)
                            .join(&record.path)
                            .to_string_lossy()
                            .into_owned()
                    }
                    None => {
                        mark_unreadable(records, None);
                        continue;
                    }
                }
            }
            records.stats.edit_records += 1;
            records.edits.push(record);
        }
        let key = (provider, session);
        let info = records.sessions.entry(key.clone()).or_default();
        if info.cwd.is_none() {
            info.cwd = cwd;
        }
        if info.parent.is_none() {
            info.parent = parent;
        }
        Some(key)
    }

    fn find_string(value: &Value, key: &str) -> Option<String> {
        match value {
            Value::Object(map) => map.iter().find_map(|(k, v)| {
                if k == key {
                    v.as_str().map(str::to_owned)
                } else {
                    find_string(v, key)
                }
            }),
            Value::Array(items) => items.iter().find_map(|v| find_string(v, key)),
            _ => None,
        }
    }

    fn item_completed(
        item: Option<&Value>,
        at: &str,
        records: &mut Records,
        found: &mut Vec<EditRecord>,
    ) {
        let Some(item) = item.and_then(Value::as_object) else {
            return mark_unreadable(records, None);
        };
        let kind = item.get("type").and_then(Value::as_str).unwrap_or_default();
        if kind != "FileChange" {
            let lowered = kind.to_ascii_lowercase().replace('_', "");
            if lowered.contains("filechange") || kind.is_empty() {
                // An edit item in a shape this reader does not know.
                mark_unreadable(records, None);
            }
            return;
        }
        let Some(changes) = item.get("changes").and_then(Value::as_object) else {
            return mark_unreadable(records, None);
        };
        if item.get("status").and_then(Value::as_str) != Some("completed") {
            records.stats.failed_changes += 1;
            return;
        }
        for (path, change) in changes {
            let kind = change.get("type").and_then(Value::as_str);
            let text = |key: &str| change.get(key).and_then(Value::as_str);
            let (target, added, removed) = match kind {
                Some("add") => match text("content") {
                    Some(content) => (path.clone(), content_lines(content), Vec::new()),
                    None => {
                        mark_unreadable(records, Some(path.clone()));
                        continue;
                    }
                },
                Some("update") => match text("unified_diff") {
                    Some(diff) => {
                        let (added, removed) = diff_lines(diff.lines());
                        let target = text("move_path").unwrap_or(path).to_owned();
                        (target, added, removed)
                    }
                    None => {
                        mark_unreadable(records, Some(path.clone()));
                        continue;
                    }
                },
                Some("delete") => (
                    path.clone(),
                    Vec::new(),
                    text("content").map(content_lines).unwrap_or_default(),
                ),
                _ => {
                    mark_unreadable(records, Some(path.clone()));
                    continue;
                }
            };
            found.push(EditRecord {
                writer: Writer {
                    provider: String::new(),
                    session: String::new(),
                    agent: None,
                },
                path: target,
                added,
                removed,
                at: at.to_owned(),
            });
        }
    }

    /// `Some(true)` when an old `apply_patch` output reports success,
    /// `Some(false)` when it reports failure, `None` for an unknown shape.
    fn patch_succeeded(output: Option<&Value>) -> Option<bool> {
        let text = output?.as_str()?;
        if let Ok(Value::Object(object)) = serde_json::from_str::<Value>(text) {
            let code = object
                .get("metadata")
                .and_then(|m| m.get("exit_code"))
                .and_then(Value::as_i64)?;
            return Some(code == 0);
        }
        if text.starts_with("Success") {
            Some(true)
        } else if text.starts_with("Error") || text.starts_with("Failed") {
            Some(false)
        } else {
            None
        }
    }

    /// The files of an `apply_patch` body (`*** Begin Patch` … `*** End
    /// Patch`) with their added and removed lines. `None` for another shape.
    pub(crate) fn parse_apply_patch(input: &str) -> Option<Vec<PatchFile>> {
        let mut lines = input.lines().map(|l| l.trim_end_matches('\r'));
        if lines.next()?.trim() != "*** Begin Patch" {
            return None;
        }
        let mut changes: Vec<PatchFile> = Vec::new();
        let mut adding = false;
        let mut ended = false;
        for line in lines {
            if line.trim() == "*** End Patch" {
                ended = true;
                break;
            }
            if let Some(path) = line.strip_prefix("*** Add File: ") {
                changes.push((path.trim().to_owned(), Vec::new(), Vec::new()));
                adding = true;
            } else if let Some(path) = line.strip_prefix("*** Update File: ") {
                changes.push((path.trim().to_owned(), Vec::new(), Vec::new()));
                adding = false;
            } else if let Some(path) = line.strip_prefix("*** Delete File: ") {
                changes.push((path.trim().to_owned(), Vec::new(), Vec::new()));
                adding = false;
            } else if let Some(path) = line.strip_prefix("*** Move to: ") {
                changes.last_mut()?.0 = path.trim().to_owned();
            } else if line.starts_with("@@") || line == "*** End of File" {
            } else if let Some(rest) = line.strip_prefix('+') {
                changes.last_mut()?.1.push(rest.to_owned());
            } else if let Some(rest) = line.strip_prefix('-') {
                if adding {
                    return None;
                }
                changes.last_mut()?.2.push(rest.to_owned());
            } else if line.starts_with(' ') || line.is_empty() {
                if adding {
                    return None;
                }
            } else {
                return None;
            }
        }
        (ended && !changes.is_empty()).then_some(changes)
    }
}

#[cfg(test)]
pub(super) use codex::parse_apply_patch;
