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
//!   Transcripts anywhere below `<session>/subagents/` (workflow agents sit
//!   deeper, in `subagents/workflows/<run>/`) belong to that session and carry
//!   the agent id as the child mark. Every Edit, Write, MultiEdit and
//!   NotebookEdit call is followed to its result: a call that did not fail and
//!   has no `toolUseResult` object in that transcript (workflow agents keep
//!   only the call and a text result) is unreadable, under the path its input
//!   names.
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
    /// Folders not looked into because they sit deeper than any known
    /// transcript layout.
    pub skipped_deep: usize,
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
        skipped_deep: 0,
    };
    for source in sources {
        walk.dir(source, &source.root, 0);
    }
    records.stats.skipped_old = walk.skipped_old;
    records.stats.skipped_deep = walk.skipped_deep;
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
    skipped_deep: usize,
}
/// Folder levels below a source root that are looked into. The deepest known
/// layout is a Claude Code workflow agent:
/// `<project>/<session>/subagents/workflows/<run>/agent-<id>.jsonl` (folder
/// level 5). Deeper folders are counted, not read.
const MAX_DEPTH: usize = 6;
impl Walk<'_> {
    fn dir(&mut self, source: &Source, dir: &Path, depth: usize) {
        if depth > MAX_DEPTH {
            self.skipped_deep += 1;
            return;
        }
        if self.files.len() >= self.limits.max_files.saturating_mul(2) {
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
/// With `file_headers`, `--- ` / `+++ ` lines before the first `@@` are the
/// file names and are skipped; after it (and always without the flag) they
/// are body lines, such as a removed `-- comment`.
fn diff_lines<'a>(
    lines: impl Iterator<Item = &'a str>,
    file_headers: bool,
) -> (Vec<String>, Vec<String>) {
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut in_header = file_headers;
    for line in lines {
        if in_header {
            if line.starts_with("@@") {
                in_header = false;
                continue;
            }
            if line.starts_with("+++ ") || line.starts_with("--- ") {
                continue;
            }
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

    /// The tools whose calls change a file, as they appear quoted in a line.
    const EDIT_TOOLS: [&str; 4] = ["Edit", "Write", "MultiEdit", "NotebookEdit"];
    const EDIT_TOOL_HINTS: [&[u8]; 4] = [
        b"\"Edit\"",
        b"\"Write\"",
        b"\"MultiEdit\"",
        b"\"NotebookEdit\"",
    ];

    /// The session and agent a Claude Code transcript belongs to, from its
    /// place below the source root: `<project>/<session>.jsonl`, or any
    /// transcript below `<project>/<session>/subagents/` — `agent-<id>.jsonl`
    /// directly there, or in `workflows/<run>/` for a workflow's agents.
    fn identity(root: &Path, path: &Path) -> (String, Option<String>) {
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let parts: Vec<String> = path
            .strip_prefix(root)
            .map(|rel| {
                rel.components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        if parts.len() >= 4 && parts[2] == "subagents" && !parts[1].is_empty() {
            let agent = stem.strip_prefix("agent-").unwrap_or(&stem).to_owned();
            return (parts[1].clone(), Some(agent));
        }
        (stem, None)
    }

    /// Edit calls of one transcript, followed to their results.
    #[derive(Default)]
    struct Calls {
        /// Call id to the path the call's input names.
        open: HashMap<String, Option<String>>,
        /// Calls whose result was read (as an edit record or as unreadable)
        /// or failed.
        closed: BTreeSet<String>,
    }

    /// The `tool_use_id` a line names first, read without parsing the line.
    fn result_id(line: &[u8]) -> Option<String> {
        const KEY: &[u8] = b"\"tool_use_id\":\"";
        let at = find(line, KEY)? + KEY.len() - 1;
        json_string_at(line, at)
    }

    fn blocks(value: &Value) -> &[Value] {
        value
            .get("message")
            .and_then(|m| m.get("content"))
            .and_then(Value::as_array)
            .map_or(&[], Vec::as_slice)
    }

    pub(super) fn read<'a>(
        source: &Source,
        path: &Path,
        lines: impl Iterator<Item = &'a [u8]>,
        limits: &Limits,
        records: &mut Records,
    ) -> Option<(String, String)> {
        let (session, agent) = identity(&source.root, path);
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
        let mut calls = Calls::default();
        for line in lines {
            let edit = contains(line, b"\"toolUseResult\"");
            let call = contains(line, b"\"tool_use\"")
                && EDIT_TOOL_HINTS.iter().any(|hint| contains(line, hint));
            let result = if calls.open.is_empty() {
                None
            } else {
                result_id(line).filter(|id| calls.open.contains_key(id))
            };
            if line.len() > limits.record_bytes {
                if edit
                    && (contains(line, b"\"structuredPatch\"")
                        || contains(line, b"\"notebook_path\""))
                {
                    let path = string_near(line, b"\"toolUseResult\"", "filePath", 4096)
                        .or_else(|| string_near(line, b"\"toolUseResult\"", "notebook_path", 4096));
                    mark_unreadable(records, path);
                    if let Some(id) = result {
                        calls.closed.insert(id);
                    }
                } else if call {
                    // A call too large to parse (a large Write): counted here,
                    // with its path when it can be found, and not followed.
                    let path = string_near(line, b"\"input\"", "file_path", 4096)
                        .or_else(|| string_near(line, b"\"input\"", "notebook_path", 4096));
                    mark_unreadable(records, path);
                }
                // A followed result too large to parse stays open and is
                // counted, with its call's path, at the end.
                continue;
            }
            let wants_cwd = cwd.is_none() && contains(line, b"\"cwd\"");
            if !edit && !wants_cwd && !call && result.is_none() {
                continue;
            }
            let value: Value = match serde_json::from_slice(line) {
                Ok(value) => value,
                Err(_) => {
                    // A followed result is counted at the end, with its path.
                    if (edit || call) && result.is_none() {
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
            if call {
                open_calls(&value, &mut calls, records);
            }
            let outcome = blocks(&value).iter().find_map(|block| {
                (block.get("type").and_then(Value::as_str) == Some("tool_result")).then(|| {
                    (
                        block
                            .get("tool_use_id")
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                        block.get("is_error").and_then(Value::as_bool) == Some(true),
                    )
                })
            });
            let handled = edit && edit_record(&value, &writer, records);
            if let Some((Some(id), failed)) = outcome
                && (handled || failed)
            {
                calls.closed.insert(id);
            }
        }
        // An edit call that did not fail and whose result has no readable
        // edit record here: the file changed, but not in a shape that can be
        // matched.
        for (id, path) in calls.open {
            if !calls.closed.contains(&id) {
                mark_unreadable(records, path);
            }
        }
        let key = (provider, session);
        let info = records.sessions.entry(key.clone()).or_default();
        if info.cwd.is_none() && writer.agent.is_none() {
            info.cwd = cwd;
        }
        Some(key)
    }

    /// Start following the edit calls of an assistant line.
    fn open_calls(value: &Value, calls: &mut Calls, records: &mut Records) {
        for block in blocks(value) {
            if block.get("type").and_then(Value::as_str) != Some("tool_use") {
                continue;
            }
            let Some(name) = block.get("name").and_then(Value::as_str) else {
                continue;
            };
            if !EDIT_TOOLS.contains(&name) {
                continue;
            }
            let input = block.get("input");
            let path = ["file_path", "notebook_path"].iter().find_map(|key| {
                input
                    .and_then(|i| i.get(*key))
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            });
            match block.get("id").and_then(Value::as_str) {
                Some(id) => {
                    calls.open.entry(id.to_owned()).or_insert(path);
                }
                // A call that cannot be followed to its result.
                None => mark_unreadable(records, path),
            }
        }
    }

    /// Read one `toolUseResult`. Returns whether it was an edit result: kept
    /// as a record or counted as unreadable. A failed call (a string here)
    /// and other tools' results return `false`.
    fn edit_record(value: &Value, writer: &Writer, records: &mut Records) -> bool {
        let Some(result) = value.get("toolUseResult").and_then(Value::as_object) else {
            return false;
        };
        if let Some(notebook) = result.get("notebook_path") {
            mark_unreadable(records, notebook.as_str().map(str::to_owned));
            return true;
        }
        let Some(path) = result.get("filePath").and_then(Value::as_str) else {
            if result.contains_key("structuredPatch") || result.contains_key("filePath") {
                // An edit result whose path is missing or not a string.
                mark_unreadable(records, None);
                return true;
            }
            return false;
        };
        let path = path.to_owned();
        let at = value
            .get("timestamp")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let patch = result.get("structuredPatch").and_then(Value::as_array);
        let kind = result.get("type").and_then(Value::as_str);
        let unreadable = |records: &mut Records, path: String| {
            mark_unreadable(records, Some(path));
            true
        };
        let (added, removed) = match (kind, patch) {
            (Some("create"), Some(patch)) if patch.is_empty() => {
                match result.get("content").and_then(Value::as_str) {
                    Some(content) => (content_lines(content), Vec::new()),
                    None => return unreadable(records, path),
                }
            }
            (None | Some("update") | Some("create"), Some(patch)) => {
                let mut body = Vec::new();
                for hunk in patch {
                    let Some(lines) = hunk.get("lines").and_then(Value::as_array) else {
                        return unreadable(records, path);
                    };
                    for line in lines {
                        let Some(line) = line.as_str() else {
                            return unreadable(records, path);
                        };
                        body.push(line);
                    }
                }
                // structuredPatch holds hunk bodies only, without file names.
                diff_lines(body.into_iter(), false)
            }
            _ => return unreadable(records, path),
        };
        records.stats.edit_records += 1;
        records.edits.push(EditRecord {
            writer: writer.clone(),
            path,
            added,
            removed,
            at,
        });
        true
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
                _ => {
                    // A file change item under a record kind this reader does
                    // not know (a mention in text is not an item).
                    if file_change && holds_file_change_item(&value, 0) {
                        mark_unreadable(records, None);
                    }
                }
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

    /// Whether `value` holds an object whose `type` names a file change
    /// (`FileChange`, `fileChange`, `file_change`, or a variant of them).
    fn holds_file_change_item(value: &Value, depth: usize) -> bool {
        if depth > 16 {
            return false;
        }
        match value {
            Value::Object(map) => {
                map.get("type").and_then(Value::as_str).is_some_and(|kind| {
                    kind.to_ascii_lowercase()
                        .replace('_', "")
                        .contains("filechange")
                }) || map.values().any(|v| holds_file_change_item(v, depth + 1))
            }
            Value::Array(items) => items.iter().any(|v| holds_file_change_item(v, depth + 1)),
            _ => false,
        }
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
                        let (added, removed) = diff_lines(diff.lines(), true);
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
