//! Conversation records of AI CLIs that name no conversation to the Hub
//! (`launch.resume_source`): which conversations a folder has, which of them a
//! stopped session may have held, and what was said in one.
//!
//! Read-only and masked. SQLite stores are opened read-only and only ids,
//! folders, times, titles and the text of prompts and answers are selected.
//! Several possible conversations are never narrowed to one by guessing: the
//! caller asks the person.
use super::{
    AgentHistory, declared, digest,
    discovery::{self, existing_file, same_path},
    grok, opencode_store,
};
use crate::{
    application::session_observations::subagents::{entries, open_artifact},
    approval::transcript::parser::AgentChatMessage,
    config::RuntimePaths,
    proto::{
        core::TranscriptSessionIdentity,
        time::{Timestamp, format_rfc3339, parse_rfc3339},
    },
};
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// How much of a line-per-message record is read: all of it up to this, else
/// its start and its end.
const READ_MAX: u64 = 8 * 1024 * 1024;
const HEAD_PART: u64 = 1024 * 1024;
const TITLE_CHARS: usize = 120;
/// The most candidates named to the person, newest first.
const MAX_CANDIDATES: usize = 20;

/// The record layouts `launch.resume_source` can name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResumeSource {
    AntigravitySummaries,
    OpencodeSqlite,
    GrokSessions,
    CopilotStore,
    CursorChats,
}

impl ResumeSource {
    pub const NAMES: [(&'static str, Self); 5] = [
        ("antigravity_summaries", Self::AntigravitySummaries),
        ("opencode_sqlite", Self::OpencodeSqlite),
        ("grok_sessions", Self::GrokSessions),
        ("copilot_store", Self::CopilotStore),
        ("cursor_chats", Self::CursorChats),
    ];
    pub fn parse(name: &str) -> Option<Self> {
        Self::NAMES
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, source)| *source)
    }
    /// The layout `provider` declares, if any.
    pub fn of(provider: &str) -> Option<Self> {
        crate::profile::declared::with_declared(provider, |d| {
            d.launch
                .as_ref()
                .and_then(|l| Self::parse(&l.resume_source))
        })
        .flatten()
    }
}

/// One conversation the person can be asked about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Candidate {
    pub conversation_id: String,
    pub title: String,
    pub started_at: String,
}

/// The conversations a session may have held.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Located {
    /// Newest first.
    pub candidates: Vec<Candidate>,
    /// Set only when nothing else could be meant: one conversation was started
    /// or used while the session ran, and no other one spans that time.
    pub only: Option<String>,
    /// Conversations started or used while the session ran.
    pub used: Vec<String>,
    /// Another session of the same AI CLI ran in the folder meanwhile.
    pub rivalled: bool,
    /// Conversations that began after the window opened.
    pub began: Vec<String>,
}

/// What one listing has read so far, so that rows of one folder do not read
/// its store again. Not kept between requests.
#[derive(Default)]
pub struct LocateCache {
    folders: HashMap<(ResumeSource, String, String, String), Arc<Conversations>>,
    requests: HashMap<(ResumeSource, String, String), Option<String>>,
}

/// One conversation of a folder, as its store lists it. Times are Unix
/// milliseconds; `stamps` are moments it is known to have been used.
#[derive(Default)]
struct Conversation {
    title: String,
    stamps: Vec<i64>,
}
type Conversations = BTreeMap<String, Conversation>;

fn millis(value: &str) -> Option<i64> {
    let value = value.trim().replacen(' ', "T", 1);
    let at = parse_rfc3339(&value).ok()?;
    Some(
        at.unix_seconds()
            .saturating_mul(1000)
            .saturating_add(i64::from(at.subsec_nanos() / 1_000_000)),
    )
}

fn rfc3339(ms: i64) -> String {
    Timestamp::from_unix(
        ms.div_euclid(1000),
        (ms.rem_euclid(1000) * 1_000_000) as u32,
    )
    .ok()
    .and_then(|t| format_rfc3339(t).ok())
    .unwrap_or_default()
}

fn modified(path: &Path) -> Option<i64> {
    let at = std::fs::metadata(path).ok()?.modified().ok()?;
    i64::try_from(at.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis()).ok()
}

fn readable(paths: &RuntimePaths, path: &Path) -> bool {
    (!paths.is_trial() || paths.relative_to_selected_root(path).is_ok()) && path.is_file()
}

fn open_db(paths: &RuntimePaths, path: &Path) -> Option<Connection> {
    if !readable(paths, path) {
        return None;
    }
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    connection.busy_timeout(Duration::from_millis(200)).ok()?;
    connection.execute_batch("PRAGMA query_only=ON").ok()?;
    Some(connection)
}

fn under_home(identity: &TranscriptSessionIdentity, rest: &str) -> Option<PathBuf> {
    let home = super::trim_space(&identity.home_dir);
    (!home.is_empty()).then(|| rest.split('/').fold(PathBuf::from(home), |p, s| p.join(s)))
}

/// The bytes of a line-per-message record (see [`READ_MAX`]).
fn bounded(paths: &RuntimePaths, path: &Path) -> Option<Vec<u8>> {
    let mut file = open_artifact(paths, path).ok()?;
    let size = file.metadata().ok()?.len();
    let mut bytes = Vec::new();
    if size <= READ_MAX {
        (&mut file).take(READ_MAX).read_to_end(&mut bytes).ok()?;
    } else {
        (&mut file).take(HEAD_PART).read_to_end(&mut bytes).ok()?;
        bytes.push(b'\n');
        file.seek(SeekFrom::Start(size - (READ_MAX - HEAD_PART)))
            .ok()?;
        (&mut file)
            .take(READ_MAX - HEAD_PART)
            .read_to_end(&mut bytes)
            .ok()?;
    }
    Some(bytes)
}

fn lines(paths: &RuntimePaths, path: &Path) -> Option<Vec<Value>> {
    Some(
        bounded(paths, path)?
            .split(|b| *b == b'\n')
            .filter_map(|line| serde_json::from_slice(line).ok())
            .collect(),
    )
}

/// What stands between `<tag>` and `</tag>`, else the whole text.
fn inside<'a>(text: &'a str, tag: &str) -> &'a str {
    let open = format!("<{tag}>");
    let Some(start) = text.find(&open) else {
        return text;
    };
    let rest = &text[start + open.len()..];
    &rest[..rest.find(&format!("</{tag}>")).unwrap_or(rest.len())]
}

fn message(role: &str, text: &str, ts: String, n: usize) -> Option<AgentChatMessage> {
    let text = declared::cap(&crate::storage::mask_secrets(text.trim()));
    (!text.is_empty()).then(|| AgentChatMessage {
        role: role.into(),
        kind: "text".into(),
        text,
        ts,
        message_id: format!("m{n}"),
        ..Default::default()
    })
}

// ---- Antigravity -----------------------------------------------------------

fn antigravity_root(identity: &TranscriptSessionIdentity) -> Option<PathBuf> {
    under_home(identity, ".gemini/antigravity-cli")
}

fn antigravity_transcript(root: &Path, id: &str) -> PathBuf {
    root.join("brain")
        .join(id)
        .join(".system_generated")
        .join("logs")
        .join("transcript.jsonl")
}

/// The local folder a `file:` URI names.
fn file_uri_path(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("file://")?;
    let mut bytes = Vec::with_capacity(rest.len());
    let raw = rest.as_bytes();
    let mut at = 0;
    while at < raw.len() {
        let hex = (raw[at] == b'%')
            .then(|| rest.get(at + 1..at + 3))
            .flatten()
            .and_then(|v| u8::from_str_radix(v, 16).ok());
        if let Some(byte) = hex {
            bytes.push(byte);
            at += 3;
        } else {
            bytes.push(raw[at]);
            at += 1;
        }
    }
    let path = String::from_utf8(bytes).ok()?;
    // `/C:/work` names `C:/work`.
    Some(match path.as_bytes() {
        [b'/', drive, b':', ..] if drive.is_ascii_alphabetic() => path[1..].to_owned(),
        _ => path,
    })
}

fn antigravity_conversations(
    paths: &RuntimePaths,
    identity: &TranscriptSessionIdentity,
) -> Option<Conversations> {
    let root = antigravity_root(identity)?;
    let mut out = Conversations::new();
    // What a person typed, with its conversation (the first input of a new
    // conversation carries none).
    for line in lines(paths, &root.join("history.jsonl")).unwrap_or_default() {
        let (Some(id), Some(folder), Some(at)) = (
            line["conversationId"].as_str(),
            line["workspace"].as_str(),
            line["timestamp"].as_i64(),
        ) else {
            continue;
        };
        if declared::safe_id(id) && same_path(folder, &identity.cwd) {
            out.entry(id.to_owned()).or_default().stamps.push(at);
        }
    }
    // Every conversation with its folders; subagents' own are not the person's.
    if let Some(db) = open_db(paths, &root.join("conversation_summaries.db")) {
        let mut statement = db
            .prepare(
                "SELECT conversation_id, COALESCE(title,''), COALESCE(workspace_uris,''), \
                 COALESCE(last_user_input_time,''), COALESCE(last_modified_time,'') \
                 FROM conversation_summaries \
                 WHERE COALESCE(parent_conversation_id,'')='' AND COALESCE(nesting_depth,0)=0",
            )
            .ok()?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                ))
            })
            .ok()?;
        for (id, title, folders, typed, changed) in rows.flatten() {
            let here = serde_json::from_str::<Vec<String>>(&folders)
                .unwrap_or_default()
                .iter()
                .filter_map(|uri| file_uri_path(uri))
                .any(|folder| same_path(&folder, &identity.cwd));
            if !declared::safe_id(&id) || !(here || out.contains_key(&id)) {
                continue;
            }
            let entry = out.entry(id).or_default();
            entry.title = title;
            entry
                .stamps
                .extend([typed, changed].iter().filter_map(|v| millis(v)));
        }
    }
    // When each one began: the first line of its transcript.
    for (id, conversation) in &mut out {
        let path = antigravity_transcript(&root, id);
        let Some(file) = existing_file(paths, &path)
            .then(|| open_artifact(paths, &path).ok())
            .flatten()
        else {
            continue;
        };
        let mut line = Vec::new();
        if BufReader::new(file.take(HEAD_PART))
            .read_until(b'\n', &mut line)
            .is_err()
        {
            continue;
        }
        if let Some(began) = serde_json::from_slice::<Value>(&line)
            .ok()
            .and_then(|v| v["created_at"].as_str().and_then(millis))
        {
            conversation.stamps.push(began);
        }
    }
    Some(out)
}

fn antigravity_messages(
    paths: &RuntimePaths,
    identity: &TranscriptSessionIdentity,
) -> Option<Vec<AgentChatMessage>> {
    let path = antigravity_transcript(&antigravity_root(identity)?, &identity.agent_session_id);
    let mut out = Vec::new();
    for (n, line) in lines(paths, &path)?.iter().enumerate() {
        let (role, text) = match (line["type"].as_str(), line["source"].as_str()) {
            (Some("USER_INPUT"), Some("USER_EXPLICIT")) => (
                "user",
                inside(line["content"].as_str().unwrap_or_default(), "USER_REQUEST"),
            ),
            (Some("PLANNER_RESPONSE"), Some("MODEL")) => {
                ("assistant", line["content"].as_str().unwrap_or_default())
            }
            _ => continue,
        };
        let ts = line["created_at"].as_str().unwrap_or_default().to_owned();
        out.extend(message(role, text, ts, n));
    }
    Some(out)
}

// ---- OpenCode --------------------------------------------------------------

fn opencode_db(paths: &RuntimePaths, identity: &TranscriptSessionIdentity) -> Option<PathBuf> {
    let t = declared::declaration(&identity.provider)?;
    declared::shared_file(paths, identity, &t)
}

fn opencode_conversations(
    paths: &RuntimePaths,
    identity: &TranscriptSessionIdentity,
) -> Option<Conversations> {
    let db = open_db(paths, &opencode_db(paths, identity)?)?;
    // Version 2 stops writing the old table once it has migrated.
    let mut statement = ["session_v2", "session"].iter().find_map(|table| {
        db.prepare(&format!(
            "SELECT id, directory, COALESCE(title,''), time_created, time_updated \
             FROM {table} WHERE parent_id IS NULL"
        ))
        .ok()
    })?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, Option<i64>>(4)?,
            ))
        })
        .ok()?;
    let mut out = Conversations::new();
    for (id, folder, title, created, updated) in rows.flatten() {
        if declared::safe_id(&id) && folder.is_some_and(|f| same_path(&f, &identity.cwd)) {
            out.insert(
                id,
                Conversation {
                    title,
                    stamps: std::iter::once(created).chain(updated).collect(),
                },
            );
        }
    }
    Some(out)
}

// ---- Grok Build ------------------------------------------------------------

/// The folder Grok keeps this working directory's sessions in.
fn grok_folder(paths: &RuntimePaths, identity: &TranscriptSessionIdentity) -> Option<PathBuf> {
    let sessions =
        discovery::home(&identity.grok_home, &identity.home_dir, ".grok")?.join("sessions");
    entries(paths, &sessions)
        .ok()?
        .into_iter()
        .filter(|e| e.is_dir)
        .find_map(|e| {
            let decoded = crate::core_provider_session::grok_path_unescape(&e.name)?;
            same_path(&decoded, &identity.cwd).then(|| sessions.join(e.name))
        })
}

fn grok_record(folder: &Path, id: &str) -> PathBuf {
    folder.join(id).join("chat_history.jsonl")
}

fn grok_conversations(
    paths: &RuntimePaths,
    identity: &TranscriptSessionIdentity,
) -> Option<Conversations> {
    let folder = grok_folder(paths, identity)?;
    let mut out = Conversations::new();
    for entry in entries(paths, &folder)
        .ok()?
        .into_iter()
        .filter(|e| e.is_dir)
    {
        let record = grok_record(&folder, &entry.name);
        if !declared::safe_id(&entry.name) || !existing_file(paths, &record) {
            continue;
        }
        let stamps = grok::uuid_time(&entry.name)
            .and_then(|t| format_rfc3339(t).ok())
            .and_then(|t| millis(&t))
            .into_iter()
            .chain(modified(&record))
            .collect();
        out.insert(
            entry.name,
            Conversation {
                title: String::new(),
                stamps,
            },
        );
    }
    Some(out)
}

fn grok_messages(
    paths: &RuntimePaths,
    identity: &TranscriptSessionIdentity,
) -> Option<Vec<AgentChatMessage>> {
    let record = grok_record(&grok_folder(paths, identity)?, &identity.agent_session_id);
    if !existing_file(paths, &record) {
        return None;
    }
    let mut out = Vec::new();
    for line in bounded(paths, &record)?.split(|b| *b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if let Some(m) = grok::message(line) {
            let n = out.len();
            out.extend(message(&m.role, &m.text, String::new(), n));
        }
    }
    Some(out)
}

// ---- GitHub Copilot CLI ----------------------------------------------------

fn copilot_db(paths: &RuntimePaths, identity: &TranscriptSessionIdentity) -> Option<Connection> {
    open_db(paths, &under_home(identity, ".copilot/session-store.db")?)
}

fn copilot_conversations(
    paths: &RuntimePaths,
    identity: &TranscriptSessionIdentity,
) -> Option<Conversations> {
    let db = copilot_db(paths, identity)?;
    let mut statement = db
        .prepare(
            "SELECT s.id, COALESCE(s.cwd,''), COALESCE(s.summary,''), COALESCE(s.created_at,''), \
             COALESCE(s.updated_at,''), COALESCE(t.timestamp,'') \
             FROM sessions s LEFT JOIN turns t ON t.session_id = s.id",
        )
        .ok()?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                [
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                ],
            ))
        })
        .ok()?;
    let mut out = Conversations::new();
    for (id, folder, title, times) in rows.flatten() {
        if declared::safe_id(&id) && same_path(&folder, &identity.cwd) {
            let entry = out.entry(id).or_default();
            entry.title = title;
            entry.stamps.extend(times.iter().filter_map(|v| millis(v)));
        }
    }
    Some(out)
}

fn copilot_messages(
    paths: &RuntimePaths,
    identity: &TranscriptSessionIdentity,
) -> Option<Vec<AgentChatMessage>> {
    let db = copilot_db(paths, identity)?;
    let mut statement = db
        .prepare(
            "SELECT COALESCE(user_message,''), COALESCE(assistant_response,''), \
             COALESCE(timestamp,'') FROM turns WHERE session_id = ?1 \
             ORDER BY turn_index DESC LIMIT 1000",
        )
        .ok()?;
    let mut turns: Vec<_> = statement
        .query_map([&identity.agent_session_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .ok()?
        .flatten()
        .collect();
    turns.reverse();
    let mut out = Vec::new();
    for (asked, answered, ts) in turns {
        let n = out.len();
        out.extend(message("user", &asked, ts.clone(), n));
        let n = out.len();
        out.extend(message("assistant", &answered, ts, n));
    }
    Some(out)
}

// ---- Cursor Agent ----------------------------------------------------------

fn folders(paths: &RuntimePaths, root: &Path) -> Vec<(String, PathBuf)> {
    entries(paths, root)
        .unwrap_or_default()
        .into_iter()
        .filter(|e| e.is_dir)
        .map(|e| {
            let path = root.join(&e.name);
            (e.name, path)
        })
        .collect()
}

/// Where the text of chat `id` is, whichever project folder holds it.
fn cursor_record(
    paths: &RuntimePaths,
    identity: &TranscriptSessionIdentity,
    id: &str,
) -> Option<PathBuf> {
    folders(paths, &under_home(identity, ".cursor/projects")?)
        .into_iter()
        .map(|(_, project)| {
            project
                .join("agent-transcripts")
                .join(id)
                .join(format!("{id}.jsonl"))
        })
        .find(|path| existing_file(paths, path))
}

fn cursor_conversations(
    paths: &RuntimePaths,
    identity: &TranscriptSessionIdentity,
) -> Option<Conversations> {
    let chats = under_home(identity, ".cursor/chats")?;
    let mut out = Conversations::new();
    for (_, project) in folders(paths, &chats) {
        for (id, chat) in folders(paths, &project) {
            let Some(meta) = discovery::read_metadata(paths, &chat.join("meta.json"))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            else {
                continue;
            };
            if !declared::safe_id(&id)
                || !meta["cwd"]
                    .as_str()
                    .is_some_and(|cwd| same_path(cwd, &identity.cwd))
            {
                continue;
            }
            let store = chat.join("store.db");
            let stamps = meta["createdAtMs"]
                .as_i64()
                .into_iter()
                .chain(modified(&store))
                .chain(cursor_record(paths, identity, &id).and_then(|p| modified(&p)))
                .collect();
            out.insert(
                id,
                Conversation {
                    title: meta["title"].as_str().unwrap_or_default().to_owned(),
                    stamps,
                },
            );
        }
    }
    Some(out)
}

fn cursor_messages(
    paths: &RuntimePaths,
    identity: &TranscriptSessionIdentity,
) -> Option<Vec<AgentChatMessage>> {
    let record = cursor_record(paths, identity, &identity.agent_session_id)?;
    let mut out = Vec::new();
    for line in lines(paths, &record)? {
        let role = match line["role"].as_str() {
            Some(role @ ("user" | "assistant")) => role,
            _ => continue,
        };
        let text = line["message"]["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|part| part["type"] == "text")
            .filter_map(|part| part["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let text = if role == "user" {
            inside(&text, "user_query")
        } else {
            &text
        };
        let n = out.len();
        out.extend(message(role, text, String::new(), n));
    }
    Some(out)
}

// ---------------------------------------------------------------------------

impl AgentHistory {
    /// What was said in conversation `identity.agent_session_id`, oldest first;
    /// `None` when there is no such record.
    pub(super) fn store_messages(
        &self,
        identity: &TranscriptSessionIdentity,
        source: ResumeSource,
    ) -> Option<Vec<AgentChatMessage>> {
        // The id names a folder or a row: nothing that could leave the store.
        if !declared::safe_id(&identity.agent_session_id) {
            return None;
        }
        match source {
            ResumeSource::AntigravitySummaries => antigravity_messages(&self.paths, identity),
            ResumeSource::OpencodeSqlite => opencode_store::read_session(
                &self.paths,
                &opencode_db(&self.paths, identity)?,
                &identity.agent_session_id,
            )
            .ok()?,
            ResumeSource::GrokSessions => grok_messages(&self.paths, identity),
            ResumeSource::CopilotStore => copilot_messages(&self.paths, identity),
            ResumeSource::CursorChats => cursor_messages(&self.paths, identity),
        }
    }

    /// The first thing asked in conversation `id`, on one line.
    fn first_asked(
        &self,
        identity: &TranscriptSessionIdentity,
        source: ResumeSource,
        id: &str,
        cache: &mut LocateCache,
    ) -> Option<String> {
        cache
            .requests
            .entry((source, identity.home_dir.clone(), id.to_owned()))
            .or_insert_with(|| {
                let mut of = identity.clone();
                of.agent_session_id = id.to_owned();
                self.store_messages(&of, source)
                    .unwrap_or_default()
                    .iter()
                    .find(|m| digest::is_request(m))
                    .map(|m| m.text.clone())
            })
            .clone()
    }

    fn folder_conversations(
        &self,
        identity: &TranscriptSessionIdentity,
        source: ResumeSource,
        cache: &mut LocateCache,
    ) -> Arc<Conversations> {
        let paths = &self.paths;
        cache
            .folders
            .entry((
                source,
                identity.cwd.clone(),
                identity.home_dir.clone(),
                identity.grok_home.clone(),
            ))
            .or_insert_with(|| {
                let found = match source {
                    ResumeSource::AntigravitySummaries => {
                        antigravity_conversations(paths, identity)
                    }
                    ResumeSource::OpencodeSqlite => opencode_conversations(paths, identity),
                    ResumeSource::GrokSessions => grok_conversations(paths, identity),
                    ResumeSource::CopilotStore => copilot_conversations(paths, identity),
                    ResumeSource::CursorChats => cursor_conversations(paths, identity),
                };
                Arc::new(found.unwrap_or_default())
            })
            .clone()
    }

    /// The conversation `id` as a candidate, whether or not its folder lists it.
    pub fn conversation_candidate(
        &self,
        identity: &TranscriptSessionIdentity,
        source: ResumeSource,
        id: &str,
        cache: &mut LocateCache,
    ) -> Candidate {
        let found = self.folder_conversations(identity, source, cache);
        let conversation = found.get(id);
        let asked = self.first_asked(identity, source, id, cache);
        candidate(
            id,
            asked
                .or_else(|| conversation.map(|c| c.title.clone()))
                .unwrap_or_default(),
            conversation
                .and_then(|c| c.stamps.iter().min())
                .map(|at| rfc3339(*at))
                .unwrap_or_default(),
        )
    }

    /// Whether a running continued session's CLI has since opened another
    /// conversation (`/new`), which it tells the Hub nothing about: showing the
    /// continued one would then be showing the wrong record.
    pub(super) fn moved_on(&self, identity: &TranscriptSessionIdentity) -> bool {
        let saved = identity.agent_session_id.as_str();
        let Some(source) = ResumeSource::of(&identity.provider) else {
            return false;
        };
        let Some(started) = millis(&identity.started_at) else {
            return false;
        };
        !saved.is_empty()
            && self
                .locate_conversation(
                    identity,
                    source,
                    (started, i64::MAX),
                    false,
                    &mut LocateCache::default(),
                )
                .began
                .iter()
                .any(|id| id != saved)
    }

    /// The conversations of this folder that a session running from `from` to
    /// `to` (Unix milliseconds) may have held. `rivalled`: another session of
    /// the same AI CLI ran in the folder meanwhile, so none is certain.
    pub fn locate_conversation(
        &self,
        identity: &TranscriptSessionIdentity,
        source: ResumeSource,
        (from, to): (i64, i64),
        rivalled: bool,
        cache: &mut LocateCache,
    ) -> Located {
        if identity.cwd.is_empty() {
            return Located::default();
        }
        let found = self.folder_conversations(identity, source, cache);
        // Used while the session ran, or only spanning that time.
        let mut near: Vec<(i64, bool, &String, &String)> = found
            .iter()
            .filter_map(|(id, c)| {
                let began = *c.stamps.iter().min()?;
                let last = *c.stamps.iter().max()?;
                let used = c.stamps.iter().any(|at| (from..=to).contains(at));
                (used || (began < from && last > to)).then_some((began, used, id, &c.title))
            })
            .collect();
        near.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.2.cmp(b.2)));
        let mut out = Located {
            rivalled,
            ..Default::default()
        };
        for (began, used, id, title) in near {
            if out.candidates.len() >= MAX_CANDIDATES {
                break;
            }
            let asked = self.first_asked(identity, source, id, cache);
            // Grok opens a conversation before anything is typed.
            if source == ResumeSource::GrokSessions && asked.is_none() {
                continue;
            }
            if used {
                out.used.push(id.clone());
            }
            if began >= from {
                out.began.push(id.clone());
            }
            out.candidates.push(candidate(
                id,
                asked.unwrap_or_else(|| title.clone()),
                rfc3339(began),
            ));
        }
        out.only = (!rivalled && out.candidates.len() == 1 && out.used.len() == 1)
            .then(|| out.used[0].clone());
        out
    }
}

fn candidate(id: &str, title: String, started_at: String) -> Candidate {
    let title = crate::storage::mask_secrets(&title);
    let line = title.split_whitespace().collect::<Vec<_>>().join(" ");
    Candidate {
        conversation_id: id.to_owned(),
        title: line.chars().take(TITLE_CHARS).collect(),
        started_at,
    }
}
