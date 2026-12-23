//! Chat view of OpenCode's shared SQLite store (`reader.format: opencode_sqlite`).
//!
//! One file holds every OpenCode session of a data folder. A Hub session is
//! matched to the top-level OpenCode session created in its working directory
//! nearest to its start (the CLI creates the session on the first prompt);
//! two candidates less than a second apart leave it unmatched.
//!
//! Version 2 keeps conversations in `session_v2` / `session_message` /
//! `session_part`. It migrates a version 1 store in place, and the old
//! `session` / `message` / `part` tables then stop receiving conversations, so
//! the v2 tables are read whenever they exist and the v1 ones only otherwise.
//!
//! Only ids, kinds, times and the text of user prompts and text parts are
//! selected. Tool input and output, reasoning, metadata and every other table
//! stay in SQLite. The store is opened read-only.
use super::{
    declared::{cap, safe_id},
    discovery::same_path,
};
use crate::{
    approval::transcript::parser::AgentChatMessage,
    config::RuntimePaths,
    proto::{
        core::TranscriptSessionIdentity,
        time::{Timestamp, format_rfc3339, parse_rfc3339},
    },
};
use rusqlite::{Connection, OpenFlags, params};
use std::{collections::HashMap, io, path::Path, time::Duration};

/// How long before the Hub session's start an OpenCode session may be created
/// and still belong to it (the clocks are read by different processes).
const BEFORE_START_MS: i64 = 5_000;
/// How long after the start the first prompt may come.
const AFTER_START_MS: i64 = 600_000;
/// The newest messages read for one page set.
const MAX_MESSAGES: i64 = 2_000;

struct Tables {
    session: &'static str,
    message: &'static str,
    part: &'static str,
    v2: bool,
}
const V2: Tables = Tables {
    session: "session_v2",
    message: "session_message",
    part: "session_part",
    v2: true,
};
const V1: Tables = Tables {
    session: "session",
    message: "message",
    part: "part",
    v2: false,
};

/// `json_extract(data, path)` when it is a string, otherwise NULL. Never raises
/// on a malformed row.
fn text_at(path: &str) -> String {
    format!(
        "CASE WHEN json_valid(data) THEN CASE WHEN json_type(data, '{path}') = 'text' \
         THEN json_extract(data, '{path}') END END"
    )
}

/// A part flag (`synthetic`, `ignored`) that is not set to true.
fn not_flagged(path: &str) -> String {
    format!(
        "COALESCE(CASE WHEN json_valid(data) THEN CASE WHEN json_type(data, '{path}') = 'true' \
         THEN 1 END END, 0) = 0"
    )
}

/// The messages of the OpenCode session this Hub session started, oldest
/// first. `Ok(None)` when the store has no conversation tables or no session
/// matches (yet); `Err` when the store cannot be read.
pub(super) fn read_messages(
    paths: &RuntimePaths,
    db: &Path,
    identity: &TranscriptSessionIdentity,
) -> io::Result<Option<Vec<AgentChatMessage>>> {
    if paths.is_trial() {
        paths.relative_to_selected_root(db)?;
    }
    if !db.is_file() {
        return Ok(None);
    }
    let Ok(started) = parse_rfc3339(&identity.started_at) else {
        return Ok(None);
    };
    let at = started
        .unix_seconds()
        .saturating_mul(1000)
        .saturating_add(i64::from(started.subsec_nanos() / 1_000_000));
    let connection = open(db)?;
    read(&connection, &identity.cwd, at).map_err(io::Error::other)
}

/// The messages of the OpenCode session `id`, oldest first. `Ok(None)` when
/// the store has no conversation tables or no such session.
pub(super) fn read_session(
    paths: &RuntimePaths,
    db: &Path,
    id: &str,
) -> io::Result<Option<Vec<AgentChatMessage>>> {
    if paths.is_trial() {
        paths.relative_to_selected_root(db)?;
    }
    if !db.is_file() {
        return Ok(None);
    }
    let connection = open(db)?;
    let Some(tables) = tables(&connection) else {
        return Ok(None);
    };
    let exists: bool = connection
        .query_row(
            &format!(
                "SELECT EXISTS(SELECT 1 FROM {} WHERE id = ?1)",
                tables.session
            ),
            params![id],
            |row| row.get(0),
        )
        .map_err(io::Error::other)?;
    if !exists {
        return Ok(None);
    }
    messages(&connection, &tables, id)
        .map(Some)
        .map_err(io::Error::other)
}

fn open(db: &Path) -> io::Result<Connection> {
    let connection = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(io::Error::other)?;
    connection
        .busy_timeout(Duration::from_millis(200))
        .map_err(io::Error::other)?;
    connection
        .execute_batch("PRAGMA query_only=ON")
        .map_err(io::Error::other)?;
    Ok(connection)
}

fn tables(connection: &Connection) -> Option<Tables> {
    let all = |t: &Tables| {
        [t.session, t.message, t.part]
            .iter()
            .all(|name| has_table(connection, name).unwrap_or(false))
    };
    [V2, V1].into_iter().find(all)
}

fn read(
    connection: &Connection,
    cwd: &str,
    at: i64,
) -> rusqlite::Result<Option<Vec<AgentChatMessage>>> {
    let Some(tables) = tables(connection) else {
        return Ok(None);
    };
    let Some(session) = bind(connection, &tables, cwd, at)? else {
        return Ok(None);
    };
    messages(connection, &tables, &session).map(Some)
}

fn has_table(connection: &Connection, name: &str) -> rusqlite::Result<bool> {
    connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        params![name],
        |row| row.get(0),
    )
}

/// The id of the session nearest to `at` in this working directory.
fn bind(
    connection: &Connection,
    tables: &Tables,
    cwd: &str,
    at: i64,
) -> rusqlite::Result<Option<String>> {
    if cwd.is_empty() {
        return Ok(None);
    }
    let sql = format!(
        "SELECT id, directory, time_created FROM {} \
         WHERE parent_id IS NULL AND time_created BETWEEN ?1 AND ?2",
        tables.session
    );
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map(params![at - BEFORE_START_MS, at + AFTER_START_MS], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, Option<String>>(1)?,
            row.get::<_, i64>(2)?,
        ))
    })?;
    let mut best: Option<(String, u64)> = None;
    let mut second: Option<u64> = None;
    for row in rows {
        let (id, directory, created) = row?;
        if !directory.is_some_and(|d| same_path(&d, cwd)) {
            continue;
        }
        let delta = (created - at).unsigned_abs();
        if best.as_ref().is_none_or(|(_, d)| delta < *d) {
            if let Some((_, d)) = &best {
                second = Some(*d);
            }
            best = Some((id, delta));
        } else if second.is_none_or(|d| delta < d) {
            second = Some(delta);
        }
    }
    let Some((id, best)) = best else {
        return Ok(None);
    };
    if second.is_some_and(|s| s.saturating_sub(best) < 1000) {
        return Ok(None);
    }
    Ok(Some(id))
}

struct Row {
    id: String,
    role: &'static str,
    time: i64,
    text: Option<String>,
}

fn messages(
    connection: &Connection,
    tables: &Tables,
    session: &str,
) -> rusqlite::Result<Vec<AgentChatMessage>> {
    // v2 names the kind in a column and keeps a prompt's text on the message;
    // v1 keeps the role in the JSON and every text in a part.
    let sql = if tables.v2 {
        format!(
            "SELECT id, type, time_created, {} FROM {} \
             WHERE session_id = ?1 AND type IN ('user', 'assistant') \
             ORDER BY seq DESC, id DESC LIMIT ?2",
            text_at("$.text"),
            tables.message
        )
    } else {
        format!(
            "SELECT id, {}, time_created, NULL FROM {} \
             WHERE session_id = ?1 ORDER BY time_created DESC, id DESC LIMIT ?2",
            text_at("$.role"),
            tables.message
        )
    };
    let mut statement = connection.prepare(&sql)?;
    let mut rows = Vec::new();
    for row in statement.query_map(params![session, MAX_MESSAGES], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, Option<String>>(1)?,
            row.get::<_, Option<i64>>(2)?,
            row.get::<_, Option<String>>(3)?,
        ))
    })? {
        let (id, role, time, text) = row?;
        let role = match role.as_deref() {
            Some("user") => "user",
            Some("assistant") => "assistant",
            _ => continue,
        };
        rows.push(Row {
            id,
            role,
            time: time.unwrap_or_default(),
            text,
        });
    }
    rows.reverse();
    let mut parts: HashMap<String, Vec<String>> =
        rows.iter().map(|r| (r.id.clone(), Vec::new())).collect();
    let sql = if tables.v2 {
        format!(
            "SELECT message_id, {} FROM {} \
             WHERE session_id = ?1 AND type = 'text' AND {} AND {} \
             ORDER BY message_id, ordinal",
            text_at("$.text"),
            tables.part,
            not_flagged("$.synthetic"),
            not_flagged("$.ignored")
        )
    } else {
        format!(
            "SELECT message_id, {} FROM {} \
             WHERE session_id = ?1 AND {} = 'text' AND {} AND {} \
             ORDER BY message_id, time_created, id",
            text_at("$.text"),
            tables.part,
            text_at("$.type"),
            not_flagged("$.synthetic"),
            not_flagged("$.ignored")
        )
    };
    let mut statement = connection.prepare(&sql)?;
    for row in statement.query_map(params![session], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
    })? {
        let (message, text) = row?;
        if let (Some(list), Some(text)) = (parts.get_mut(&message), text) {
            let text = text.trim();
            if !text.is_empty() {
                list.push(text.to_owned());
            }
        }
    }
    let mut out = Vec::new();
    for (index, row) in rows.into_iter().enumerate() {
        let own = row.text.as_deref().map(str::trim).unwrap_or_default();
        let text = if own.is_empty() {
            parts.remove(&row.id).unwrap_or_default().join("\n\n")
        } else {
            own.to_owned()
        };
        let text = cap(&crate::storage::mask_secrets(text.trim()));
        if text.is_empty() {
            continue;
        }
        out.push(AgentChatMessage {
            role: row.role.into(),
            kind: "text".into(),
            text,
            ts: timestamp(row.time),
            message_id: if safe_id(&row.id) {
                row.id
            } else {
                format!("m{index}")
            },
            ..Default::default()
        });
    }
    Ok(out)
}

fn timestamp(ms: i64) -> String {
    if ms <= 0 {
        return String::new();
    }
    Timestamp::from_unix(
        ms.div_euclid(1000),
        (ms.rem_euclid(1000) * 1_000_000) as u32,
    )
    .ok()
    .and_then(|t| format_rfc3339(t).ok())
    .unwrap_or_default()
}
