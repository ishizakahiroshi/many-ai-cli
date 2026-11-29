//! Reads the unanswered shell calls of a Claude transcript for approval
//! authorization (audit U23, `approval::shell_authority`). Runs on a blocking
//! thread, never under the session lock. Sub-agent calls are drawn in the same
//! prompt but logged beside the parent (see subagent_activity), so the most
//! recent sub-agent logs are read too.
//!
//! Each log is read from its first record (followup 9 of audit U3-B1). A call
//! left unanswered before a tail read is still pending; without it, another call
//! could look like the only one and verify the prompt. What was read is kept, so
//! a later read only reads what was appended. A log that cannot be read to its
//! newest whole record gives no answer, and the prompt stays unverified.
use super::{subagent_activity, transcript_path};
use crate::{
    application::session_observations::subagents::{artifact_metadata, entries, open_artifact},
    approval::shell_authority::PendingCalls,
    config::RuntimePaths,
    proto::core::TranscriptSessionIdentity,
    terminal::session::PendingShellLookup,
};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::SystemTime,
};

/// Longest record read. A longer one is not guessed at: the log gives no answer.
const RECORD_BYTES: u64 = 16 * 1024 * 1024;
/// Bytes compared at the start of a log and just before where the last read
/// stopped, to notice a log that was replaced rather than appended to.
const CHECK_BYTES: u64 = 4 * 1024;
/// Logs whose reading is kept; the least recently read is forgotten first.
const KEPT_LOGS: usize = 64;
/// Sub-agent logs looked at, newest first.
const SUBAGENT_LOGS: usize = 4;

pub(crate) fn lookup(paths: RuntimePaths) -> PendingShellLookup {
    let kept = Arc::new(Mutex::new(Kept::default()));
    Arc::new(move |identity: TranscriptSessionIdentity| {
        let paths = paths.clone();
        let kept = kept.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || read(&paths, &kept, &identity))
                .await
                .ok()
                .flatten()
        })
    })
}

fn read(
    paths: &RuntimePaths,
    kept: &Mutex<Kept>,
    identity: &TranscriptSessionIdentity,
) -> Option<Vec<String>> {
    if identity.provider != "claude" {
        return None;
    }
    let transcript = transcript_path::resolve(paths, identity)?;
    let mut pending = follow(paths, kept, &transcript)?;
    if let Some(dir) = subagent_activity::dir_for_transcript(&identity.provider, &transcript)
        && let Ok(found) = entries(paths, &dir)
    {
        let mut logs: Vec<(SystemTime, PathBuf)> = found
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
            pending.extend(follow(paths, kept, &log)?);
        }
    }
    Some(pending)
}

/// The pending calls of one log, read on from where the last read stopped. The
/// lock is not held while the log is read.
fn follow(paths: &RuntimePaths, kept: &Mutex<Kept>, path: &Path) -> Option<Vec<String>> {
    let prior = lock(kept).get(path);
    let progress = open_artifact(paths, path).ok().and_then(|mut file| {
        let len = file.metadata().ok()?.len();
        advance(&mut file, len, prior)
    })?;
    let commands = progress.calls.commands();
    lock(kept).keep(path.to_path_buf(), progress);
    Some(commands)
}

fn lock(kept: &Mutex<Kept>) -> MutexGuard<'_, Kept> {
    kept.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// How far one log has been read, and the calls still pending at that point.
#[derive(Clone, Debug, Default)]
struct Progress {
    /// Bytes read; always just after a line break.
    offset: u64,
    /// The first bytes of the log, up to `CHECK_BYTES`.
    head: Vec<u8>,
    /// The bytes just before `offset`, up to `CHECK_BYTES`.
    seam: Vec<u8>,
    calls: PendingCalls,
}

#[derive(Default)]
struct Kept {
    logs: HashMap<PathBuf, (u64, Progress)>,
    clock: u64,
}

impl Kept {
    fn get(&self, path: &Path) -> Progress {
        self.logs
            .get(path)
            .map(|(_, progress)| progress.clone())
            .unwrap_or_default()
    }

    fn keep(&mut self, path: PathBuf, progress: Progress) {
        self.clock += 1;
        self.logs.insert(path, (self.clock, progress));
        while self.logs.len() > KEPT_LOGS {
            let Some(oldest) = self
                .logs
                .iter()
                .min_by_key(|(_, (used, _))| *used)
                .map(|(path, _)| path.clone())
            else {
                break;
            };
            self.logs.remove(&oldest);
        }
    }
}

/// Reads the whole records `prior` has not read yet. A log that is not `prior`'s
/// log grown by appending is read again from its first record. A record still
/// being written (no line break yet) is left for the next read. `None` when the
/// log cannot be read or a record is longer than `RECORD_BYTES`: the records
/// after it are unknown.
fn advance<R: Read + Seek>(file: &mut R, len: u64, prior: Progress) -> Option<Progress> {
    let mut progress = if continues(file, len, &prior)? {
        prior
    } else {
        Progress::default()
    };
    file.seek(SeekFrom::Start(progress.offset)).ok()?;
    let mut reader = BufReader::with_capacity(
        64 * 1024,
        file.by_ref().take(len.saturating_sub(progress.offset)),
    );
    let mut record = Vec::new();
    loop {
        record.clear();
        let read = reader
            .by_ref()
            .take(RECORD_BYTES + 1)
            .read_until(b'\n', &mut record)
            .ok()?;
        if record.last() != Some(&b'\n') {
            if read as u64 > RECORD_BYTES {
                return None;
            }
            break;
        }
        progress.calls.feed(&record[..record.len() - 1]);
        progress.offset += read as u64;
    }
    drop(reader);
    progress.head = bytes_at(file, 0, progress.offset.min(CHECK_BYTES))?;
    let seam = progress.offset.min(CHECK_BYTES);
    progress.seam = bytes_at(file, progress.offset - seam, seam)?;
    Some(progress)
}

/// Whether the log still holds, unchanged, the bytes `prior` read.
fn continues<R: Read + Seek>(file: &mut R, len: u64, prior: &Progress) -> Option<bool> {
    if prior.offset == 0 {
        return Some(true);
    }
    if prior.offset > len {
        return Some(false);
    }
    let head = bytes_at(file, 0, prior.head.len() as u64);
    let seam_len = prior.seam.len() as u64;
    let seam = bytes_at(file, prior.offset - seam_len, seam_len);
    match (head, seam) {
        (Some(head), Some(seam)) => Some(head == prior.head && seam == prior.seam),
        _ => None,
    }
}

fn bytes_at<R: Read + Seek>(file: &mut R, at: u64, count: u64) -> Option<Vec<u8>> {
    file.seek(SeekFrom::Start(at)).ok()?;
    let mut bytes = Vec::new();
    file.by_ref().take(count).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 == count).then_some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::approval::{
        shell_authority::{CommandAuthority, authorize},
        summary::summarize,
    };
    use std::io::Cursor;

    const QUESTION: &str = "Do you want to proceed?";

    fn tool_use(id: &str, name: &str, input: serde_json::Value) -> String {
        serde_json::json!({
            "type": "assistant",
            "message": {"role": "assistant", "content": [
                {"type": "tool_use", "id": id, "name": name, "input": input}
            ]}
        })
        .to_string()
    }
    fn bash(id: &str, command: &str) -> String {
        tool_use(
            id,
            "Bash",
            serde_json::json!({"command": command, "description": "synthetic"}),
        )
    }
    fn tool_result(id: &str) -> String {
        serde_json::json!({
            "type": "user",
            "message": {"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": id, "content": "ok"}
            ]}
        })
        .to_string()
    }
    fn log(records: &[String]) -> Vec<u8> {
        records
            .iter()
            .flat_map(|record| record.bytes().chain(std::iter::once(b'\n')))
            .collect()
    }
    fn advance_bytes(log: &[u8], prior: Progress) -> Option<Progress> {
        advance(&mut Cursor::new(log), log.len() as u64, prior)
    }
    fn pending(log: &[u8]) -> Option<Vec<String>> {
        advance_bytes(log, Progress::default()).map(|progress| progress.calls.commands())
    }

    #[test]
    fn followup9_a_call_far_before_the_newest_records_is_still_pending() {
        // A harmless call is kept unanswered, then far more than a tail read's
        // worth of other records, then the call the prompt is for.
        let filler = "x".repeat(2 * 1024 * 1024);
        let records = [
            bash("a", "ls -la"),
            tool_use("w", "Write", serde_json::json!({"content": filler})),
            tool_result("w"),
            bash("b", "ls -la\n./synthetic.sh"),
        ];
        let found = pending(&log(&records)).expect("the log is read");
        assert_eq!(
            found,
            vec!["ls -la".to_owned(), "ls -la\n./synthetic.sh".to_owned()]
        );
        let context = "Bash command\n\n  ls -la\n  List files";
        let (summary, authority) = authorize(
            summarize(QUESTION, context),
            QUESTION,
            context,
            Some(&found),
        );
        assert_eq!(authority, CommandAuthority::Unverified);
        assert_ne!(summary.risk, "low");
        // Once the early call is answered, the later one is the only one again.
        let mut answered = records.to_vec();
        answered.insert(3, tool_result("a"));
        assert_eq!(
            pending(&log(&answered)),
            Some(vec!["ls -la\n./synthetic.sh".to_owned()])
        );
    }

    #[test]
    fn followup9_a_later_read_reads_only_what_was_appended() {
        let first = log(&[bash("a", "ls -la"), tool_result("a"), bash("b", "pwd")]);
        let progress = advance_bytes(&first, Progress::default()).expect("read");
        assert_eq!(progress.offset, first.len() as u64);
        assert_eq!(progress.calls.commands(), vec!["pwd".to_owned()]);
        let mut grown = first.clone();
        grown.extend(log(&[tool_result("b"), bash("c", "git status")]));
        let next = advance_bytes(&grown, progress).expect("read on");
        assert_eq!(next.offset, grown.len() as u64);
        assert_eq!(next.calls.commands(), vec!["git status".to_owned()]);
        // The kept state is what a read from the first record gives.
        assert_eq!(pending(&grown), Some(next.calls.commands()));
    }

    #[test]
    fn followup9_a_replaced_log_is_read_again_from_its_first_record() {
        let old = log(&[bash("a", "pwd"), tool_result("a")]);
        let progress = advance_bytes(&old, Progress::default()).expect("read");
        // Same length or longer, different bytes: nothing of the old read is reused.
        let mut replaced = log(&[bash("q", "ls -la"), bash("r", "git status")]);
        assert!(replaced.len() > old.len());
        let next = advance_bytes(&replaced, progress.clone()).expect("read again");
        assert_eq!(next.calls.commands(), pending(&replaced).expect("read"));
        assert_eq!(next.calls.commands().len(), 2);
        // A shorter log cannot be the old one grown.
        replaced.truncate(old.len() - 1);
        let next = advance_bytes(&replaced, progress).expect("read again");
        let fresh = advance_bytes(&replaced, Progress::default()).expect("read");
        assert_eq!(next.offset, fresh.offset);
        assert_eq!(next.calls.commands(), fresh.calls.commands());
    }

    #[test]
    fn followup9_a_record_still_being_written_is_left_for_the_next_read() {
        let whole = log(&[bash("a", "pwd")]);
        let mut partial = whole.clone();
        let next = bash("b", "ls -la");
        partial.extend_from_slice(&next.as_bytes()[..next.len() / 2]);
        let progress = advance_bytes(&partial, Progress::default()).expect("read");
        assert_eq!(progress.offset, whole.len() as u64);
        assert_eq!(progress.calls.commands(), vec!["pwd".to_owned()]);
        let mut done = whole.clone();
        done.extend(log(&[next]));
        let progress = advance_bytes(&done, progress).expect("read on");
        assert_eq!(
            progress.calls.commands(),
            vec!["pwd".to_owned(), "ls -la".to_owned()]
        );
    }

    #[test]
    fn followup9_a_record_too_long_to_read_gives_no_answer() {
        let mut long = log(&[bash("a", "pwd")]);
        long.extend(std::iter::repeat_n(b'x', RECORD_BYTES as usize + 1));
        long.push(b'\n');
        long.extend(log(&[bash("b", "ls -la")]));
        assert_eq!(pending(&long), None);
    }

    #[test]
    fn kept_logs_are_bounded() {
        let mut kept = Kept::default();
        for i in 0..=KEPT_LOGS {
            kept.keep(PathBuf::from(format!("log{i}")), Progress::default());
        }
        assert_eq!(kept.logs.len(), KEPT_LOGS);
        assert!(!kept.logs.contains_key(Path::new("log0")));
        assert!(
            kept.logs
                .contains_key(&PathBuf::from(format!("log{KEPT_LOGS}")))
        );
    }
}
