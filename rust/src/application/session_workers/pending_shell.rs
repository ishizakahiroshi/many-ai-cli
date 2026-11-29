//! Reads the unanswered shell calls of a Claude transcript for approval
//! authorization (audit U23, `approval::shell_authority`). Runs on a blocking
//! thread, never under the session lock, and reads only a bounded tail of the
//! parent transcript and of the most recent sub-agent logs (sub-agent calls are
//! drawn in the same prompt but logged beside the parent, see subagent_activity).
use super::{subagent_activity, transcript_path};
use crate::{
    application::session_observations::subagents::{artifact_metadata, entries, open_artifact},
    approval::shell_authority::pending_claude_shell_commands,
    config::RuntimePaths,
    proto::core::TranscriptSessionIdentity,
    terminal::session::PendingShellLookup,
};
use std::{
    io::{Read, Seek, SeekFrom},
    path::Path,
    sync::Arc,
    time::SystemTime,
};

/// A pending call is the newest record of its log; the tail only needs to hold it.
const TAIL_BYTES: u64 = 512 * 1024;
/// How far back the record a tail cut falls in is followed to its start.
const RECORD_BYTES: u64 = 4 * 1024 * 1024;
const BACK_CHUNK: u64 = 64 * 1024;
/// Sub-agent logs looked at, newest first.
const SUBAGENT_LOGS: usize = 4;

pub(crate) fn lookup(paths: RuntimePaths) -> PendingShellLookup {
    Arc::new(move |identity: TranscriptSessionIdentity| {
        let paths = paths.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || read(&paths, &identity))
                .await
                .ok()
                .flatten()
        })
    })
}

fn read(paths: &RuntimePaths, identity: &TranscriptSessionIdentity) -> Option<Vec<String>> {
    if identity.provider != "claude" {
        return None;
    }
    let transcript = transcript_path::resolve(paths, identity)?;
    let mut pending = tail(paths, &transcript)?;
    if let Some(dir) = subagent_activity::dir_for_transcript(&identity.provider, &transcript)
        && let Ok(found) = entries(paths, &dir)
    {
        let mut logs: Vec<(SystemTime, std::path::PathBuf)> = found
            .into_iter()
            .filter(|entry| !entry.is_dir && entry.name.ends_with(".jsonl"))
            .filter_map(|entry| {
                let path = dir.join(&entry.name);
                let modified = artifact_metadata(paths, &path).ok()?.modified().ok()?;
                Some((modified, path))
            })
            .collect();
        logs.sort_by(|left, right| right.0.cmp(&left.0));
        for (_, log) in logs.into_iter().take(SUBAGENT_LOGS) {
            // Audit U3-B1: a log that could not be read may hold the call the
            // prompt is for; without it another call could look like the only one.
            pending.extend(tail(paths, &log)?);
        }
    }
    Some(pending)
}

fn tail(paths: &RuntimePaths, path: &Path) -> Option<Vec<String>> {
    let mut file = open_artifact(paths, path).ok()?;
    let len = file.metadata().ok()?.len();
    let bytes = whole_records_tail(&mut file, len)?;
    Some(pending_claude_shell_commands(&bytes, false))
}

/// The last `TAIL_BYTES` of a log, widened back to the start of the record the
/// cut falls in (audit U3-B1). A record cut there may be a pending call; dropping
/// it could leave another call as the only one. `None` when that record start is
/// further back than `RECORD_BYTES`.
fn whole_records_tail<R: Read + Seek>(file: &mut R, len: u64) -> Option<Vec<u8>> {
    let mut start = len.saturating_sub(TAIL_BYTES);
    let floor = start.saturating_sub(RECORD_BYTES);
    while start > 0 {
        let chunk_start = start.saturating_sub(BACK_CHUNK).max(floor);
        if chunk_start == start {
            return None;
        }
        file.seek(SeekFrom::Start(chunk_start)).ok()?;
        let mut chunk = Vec::new();
        file.by_ref()
            .take(start - chunk_start)
            .read_to_end(&mut chunk)
            .ok()?;
        if let Some(at) = chunk.iter().rposition(|byte| *byte == b'\n') {
            start = chunk_start + at as u64 + 1;
            break;
        }
        start = chunk_start;
    }
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    file.take(len - start).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn read(log: &[u8]) -> Option<Vec<u8>> {
        whole_records_tail(&mut Cursor::new(log), log.len() as u64)
    }

    #[test]
    fn audit_u3_b1_the_record_a_tail_cut_falls_in_is_read_whole() {
        // A short log is read whole.
        assert_eq!(read(b"a\nb\n").as_deref(), Some(b"a\nb\n".as_slice()));
        // A record longer than the tail starts before the cut: it is read whole,
        // and the records before it are not.
        let big = "x".repeat(TAIL_BYTES as usize + 10);
        let log = format!("older\n{big}\nnewer\n");
        assert_eq!(
            read(log.as_bytes()),
            Some(format!("{big}\nnewer\n").into_bytes())
        );
        // A cut right after a line break keeps the tail as it is.
        let log = format!("{}\n{}", "a".repeat(100), "b".repeat(TAIL_BYTES as usize));
        assert_eq!(
            read(log.as_bytes()).map(|b| b.len()),
            Some(TAIL_BYTES as usize)
        );
        // A record whose start is too far back is not guessed at.
        let log = format!(
            "older\n{}",
            "x".repeat((TAIL_BYTES + RECORD_BYTES) as usize + 10)
        );
        assert_eq!(read(log.as_bytes()), None);
    }
}
