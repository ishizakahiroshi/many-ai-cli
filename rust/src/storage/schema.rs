//! Additive Go-compatible schema, one physical SQLite connection.
use super::*;

pub(super) fn open_connection(
    path: &Path,
    init_timeout: Duration,
    trial: bool,
) -> StorageResult<(Connection, bool)> {
    // Production refuses a symlinked database too (audit C31): the directory
    // is already walked without following symlinks, and this keeps SQLite from
    // following one swapped in after that walk.
    let _ = trial;
    let flags = rusqlite::OpenFlags::default() | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW;
    // SQLITE_OPEN_NOFOLLOW also rejects Darwin's system /var alias. Expand
    // only the fixed OS aliases; do not follow arbitrary trial path components.
    let path = crate::config::paths::native_system_path(path);
    let mut conn = Connection::open_with_flags(path.as_ref(), flags)
        .map_err(|e| sql_error(StorageErrorKind::Open, e))?;
    let fts = initialize(&mut conn, init_timeout)?;
    purge_message_bodies(&mut conn, fts, init_timeout)?;
    mask_stored_approvals(&conn).map_err(|e| sql_error(StorageErrorKind::Open, e))?;
    Ok((conn, fts))
}
/// Approval rows written before their text was masked may hold a secret in the
/// question, context, raw block, choices or chosen text. Mask them in place;
/// rows already masked are left untouched, so this is cheap on every later open.
fn mask_stored_approvals(conn: &Connection) -> rusqlite::Result<()> {
    let rows = conn
        .prepare("SELECT id,COALESCE(question,''),COALESCE(context,''),COALESCE(block,''),options_json,COALESCE(selected_text,'') FROM approvals")?
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, Option<String>>(4)?, r.get::<_, String>(5)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, question, context, block, options, selected) in rows {
        // Choices are compared decoded, so a row is not rewritten on every open
        // just because its JSON is re-encoded. Unreadable choices are already
        // shown as an empty list; their raw text is masked as plain text.
        let (masked_options, options_changed) = match options.as_deref() {
            None => (None, false),
            Some(raw) => match serde_json::from_str::<Vec<crate::proto::ApprovalOption>>(raw) {
                Ok(list) => {
                    let masked = text::masked_options(&list);
                    let changed = masked != list;
                    (
                        Some(serde_json::to_string(&masked).unwrap_or_else(|_| "null".into())),
                        changed,
                    )
                }
                Err(_) => {
                    let masked = text::mask_secrets(raw);
                    let changed = masked != raw;
                    (Some(masked), changed)
                }
            },
        };
        let masked = (
            text::mask_secrets(&question),
            text::mask_secrets(&context),
            text::mask_secrets(&block),
            text::mask_secrets(&selected),
        );
        if options_changed || masked != (question, context, block, selected) {
            conn.execute(
                "UPDATE approvals SET question=?,context=?,block=?,selected_text=NULLIF(?,''),options_json=? WHERE id=?",
                params![masked.0, masked.1, masked.2, masked.3, masked_options, id],
            )?;
        }
    }
    Ok(())
}
/// Databases written by earlier versions hold conversation bodies. Remove them
/// once (zeroing freed pages) so a stored secret does not outlive the upgrade.
fn purge_message_bodies(conn: &mut Connection, fts: bool, timeout: Duration) -> StorageResult<()> {
    let stale = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM messages WHERE NOT (role='system' AND kind='attach')) OR EXISTS(SELECT 1 FROM events) OR EXISTS(SELECT 1 FROM sessions WHERE COALESCE(first_message,'')<>'' OR COALESCE(last_message,'')<>'')",
            [],
            |r| r.get::<_, bool>(0),
        )
        .map_err(|e| sql_error(StorageErrorKind::Open, e))?;
    if !stale {
        return Ok(());
    }
    deadline(conn, Instant::now() + timeout).map_err(|e| sql_error(StorageErrorKind::Open, e))?;
    let purged = (|| -> rusqlite::Result<()> {
        conn.execute_batch("PRAGMA secure_delete=ON")?;
        if fts {
            conn.execute_batch("INSERT INTO messages_fts(messages_fts) VALUES('delete-all')")?;
        }
        conn.execute_batch("DELETE FROM messages WHERE NOT (role='system' AND kind='attach'); DELETE FROM events; UPDATE sessions SET first_message=NULL,last_message=NULL WHERE first_message IS NOT NULL OR last_message IS NOT NULL;")?;
        if fts {
            conn.execute_batch("INSERT INTO messages_fts(messages_fts) VALUES('rebuild')")?;
        }
        // Reclaiming the file is best effort; the rows above are already gone.
        let _ = conn.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);");
        Ok(())
    })()
    .map_err(|e| sql_error(StorageErrorKind::Open, e));
    let _ = conn.execute_batch("PRAGMA secure_delete=OFF");
    conn.progress_handler(0, None::<fn() -> bool>)
        .map_err(|e| sql_error(StorageErrorKind::Open, e))?;
    purged
}
/// Removes the saved conversation lines of the cards so that they do not stay
/// in the database file (the same steps as `purge_message_bodies`).
pub(super) fn purge_card_lines(conn: &mut Connection, timeout: Duration) -> rusqlite::Result<()> {
    let stale = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sessions WHERE card_first_request<>'' OR card_last_line<>'')",
        [],
        |r| r.get::<_, bool>(0),
    )?;
    if !stale {
        return Ok(());
    }
    deadline(conn, Instant::now() + timeout)?;
    let purged = (|| -> rusqlite::Result<()> {
        conn.execute_batch("PRAGMA secure_delete=ON")?;
        conn.execute_batch(
            "UPDATE sessions SET card_first_request='',card_last_line='',card_record='',card_digest_key=''",
        )?;
        // Reclaiming the file is best effort; the values are already gone.
        let _ = conn.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);");
        Ok(())
    })();
    let _ = conn.execute_batch("PRAGMA secure_delete=OFF");
    purged
}
fn initialize(conn: &mut Connection, init_timeout: Duration) -> StorageResult<bool> {
    // The timeout must precede even journal mode: the first pragma can contend.
    conn.busy_timeout(Duration::from_secs(3))
        .map_err(|e| sql_error(StorageErrorKind::Open, e))?;
    deadline(conn, Instant::now() + init_timeout)
        .map_err(|e| sql_error(StorageErrorKind::Open, e))?;
    let initialized = (|| -> rusqlite::Result<bool> {
        conn.execute_batch("PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON; PRAGMA auto_vacuum=INCREMENTAL; PRAGMA journal_mode=WAL;")?;
        conn.execute_batch(include_str!("schema.sql"))?;
        let session_columns = [
            ("title", "TEXT"), ("tags_json", "TEXT"), ("summary", "TEXT"),
            ("parent_session_id", "INTEGER NOT NULL DEFAULT 0"), ("role", "TEXT"),
            ("auto", "INTEGER NOT NULL DEFAULT 0"), ("depth", "INTEGER NOT NULL DEFAULT 0"),
            ("orchestration_id", "TEXT"), ("board_path", "TEXT"), ("worktree_branch", "TEXT"),
            ("pinned", "INTEGER NOT NULL DEFAULT 0"), ("color", "TEXT"), ("note", "TEXT"),
            ("auto_title", "TEXT"), ("archived", "INTEGER NOT NULL DEFAULT 0"), ("subscription_id", "TEXT"),
            // Rust only (see schema.sql). No foreign key on resumed_from: a
            // history reset deletes rows a later row may point at.
            ("agent_session_id", "TEXT NOT NULL DEFAULT ''"), ("launch_spec", "TEXT NOT NULL DEFAULT ''"),
            ("resumed_from", "INTEGER"), ("card_dismissed", "INTEGER NOT NULL DEFAULT 0"),
            ("card_pinned", "INTEGER NOT NULL DEFAULT 0"), ("card_digest_key", "TEXT NOT NULL DEFAULT ''"),
            ("card_first_request", "TEXT NOT NULL DEFAULT ''"), ("card_last_line", "TEXT NOT NULL DEFAULT ''"),
            ("card_record", "TEXT NOT NULL DEFAULT ''"),
        ];
        ensure_columns(conn, "sessions", &session_columns)?;
        ensure_columns(conn, "approvals", &[("provider", "TEXT"), ("candidate_key", "TEXT"), ("source_epoch", "INTEGER NOT NULL DEFAULT 0"), ("block", "TEXT")])?;
        // Absence of FTS is a supported capability, not a failed database open.
        Ok(conn.execute_batch("CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(text, raw_text, content='messages', content_rowid='id')").is_ok())
    })().map_err(|e| sql_error(StorageErrorKind::Open, e));
    conn.progress_handler(0, None::<fn() -> bool>)
        .map_err(|e| sql_error(StorageErrorKind::Open, e))?;
    initialized
}
fn ensure_columns(
    conn: &Connection,
    table: &str,
    columns: &[(&str, &str)],
) -> rusqlite::Result<()> {
    let have = conn
        .prepare(&format!("PRAGMA table_info({table})"))?
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (name, declaration) in columns {
        if !have.iter().any(|s| s == name) {
            conn.execute_batch(&format!(
                "ALTER TABLE {table} ADD COLUMN {name} {declaration}"
            ))?;
        }
    }
    Ok(())
}
/// rusqlite 0.41 takes the connection exclusively to install a handler.
pub(super) fn deadline(conn: &mut Connection, at: Instant) -> rusqlite::Result<()> {
    conn.progress_handler(1000, Some(move || Instant::now() >= at))
}
pub(super) fn apply_pending_reset(directory: &Dir) -> StorageResult<()> {
    match directory.metadata(directory::RESET_MARKER) {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => {
            return Err(error(
                StorageErrorKind::Open,
                "database reset marker could not be read safely",
            ));
        }
    }
    // Every unlink is relative to the held directory. Renaming an ancestor
    // cannot redirect recovery to a replacement pathname's database/sidecars.
    for name in [directory::DATABASE, directory::WAL, directory::SHM] {
        match directory.remove_file(name) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => {
                return Err(error(
                    StorageErrorKind::Open,
                    "pending database reset could not remove a database file",
                ));
            }
        }
    }
    directory.remove_file(directory::RESET_MARKER).map_err(|_| {
        error(
            StorageErrorKind::Open,
            "pending reset marker could not be removed",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
    #[test]
    fn unavailable_fts_is_a_supported_initialization_capability() {
        let root = tempfile::tempdir().unwrap();
        let mut c = Connection::open(root.path().join("synthetic.db")).unwrap();
        c.authorizer(Some(|ctx: AuthContext<'_>| {
            if matches!(ctx.action, AuthAction::CreateVtable { .. }) {
                Authorization::Deny
            } else {
                Authorization::Allow
            }
        }))
        .unwrap();
        assert!(!initialize(&mut c, Duration::from_secs(30)).unwrap());
        c.execute(
            "INSERT INTO sessions(live_session_id,jsonl_path) VALUES (1,'synthetic')",
            [],
        )
        .unwrap();
        assert_eq!(
            c.query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            1
        );
    }
    #[test]
    fn failed_pending_file_removal_keeps_the_recovery_marker() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("any-ai-cli.db");
        std::fs::create_dir(&path).unwrap();
        std::fs::write(companion(&path, ".reset-pending"), "synthetic marker").unwrap();
        assert!(apply_pending_reset(&Dir::open(root.path()).unwrap()).is_err());
        assert!(companion(&path, ".reset-pending").exists());
    }
    #[test]
    fn busy_timeout_precedes_journal_initialization() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("synthetic.db");
        let c = Connection::open(&path).unwrap();
        c.execute_batch("CREATE TABLE synthetic_lock(value); BEGIN EXCLUSIVE")
            .unwrap();
        let copy = path.clone();
        let begin = Instant::now();
        let waiter = thread::spawn(move || open_connection(&copy, Duration::from_secs(30), true));
        thread::sleep(Duration::from_millis(80));
        c.execute_batch("COMMIT").unwrap();
        let (_, fts) = waiter.join().unwrap().unwrap();
        assert!(fts);
        assert!(begin.elapsed() >= Duration::from_millis(80));
    }
}
