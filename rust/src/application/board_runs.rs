//! Work the board's owner handed to one assignee, which that assignee's picker
//! (Many Iris) took and asks this Hub to open as a conversation. many-iris #46
//! (2026-11-22): the picker takes the work and reports it to the board;
//! many-ai-cli runs it (its folder, its approvals, its usage).
//!
//! Boundaries kept here:
//!
//! - Nothing here takes work. The picker asks, showing its own writer key, and
//!   the Hub opens a card only after the board says, to that key, that the
//!   assignee took exactly this request of this item
//!   (`BoardSync::taken_by_picker`). A program that can read the key can
//!   therefore open only work the owner handed to the assignee and its picker
//!   took, and each request once: a started request is written to a ledger
//!   that outlives a restart, and nothing reopens it.
//! - The first prompt is written here from the board's own words for the work
//!   (the request's title and the item's reference), never from the caller.
//! - Only an ACP provider the person marked `unattended_board_runs` on the
//!   dashboard is opened (`AcpSessions::open_for_board`). Its permission
//!   requests and every later prompt stay with the person.
//! - Each card gets its own folder: a git worktree of the project's listed
//!   repository under `work_root`, on a branch of its own.
//! - The Hub writes nothing to the board for this work; the picker does.
//!   Through `state` only the summary block of the agent's last turn and short
//!   reasons leave, masked; the rest of the conversation stays on this machine.
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::application::acp_sessions::{
    AcpSessionError, AcpSessions, BoardNotice, BoardRun, NoticeSink, Phase, TurnOutcome,
    credit_exhausted,
};
use crate::application::board_sync::{BoardRunsSettings, BoardSync, Taken, read_key};
use crate::files::safe_fs::Dir;
use crate::orchestration::child_launch::safe_token;
use crate::orchestration::relay::worktree::RelayGit;
use crate::proto::core::TaskCancellation;
use crate::terminal::session::completion::{DONE_CLOSE, DONE_OPEN, extract_blocks};

/// The ledger of started requests, in the Hub's own folder.
pub const LEDGER: &str = "board-runs.jsonl";
/// The longest summary handed back to the picker, in characters.
const SUMMARY_MAX: usize = 2000;
/// The longest error text handed back, in characters.
const REASON_MAX: usize = 500;
/// The longest a card's `git worktree add` may take.
const FOLDER_TIMEOUT: Duration = Duration::from_secs(60);
/// How long an AI whose paid allowance ran out opens no board work. Then one
/// run is tried again: the day the allowance comes back differs by plan, and a
/// refused request costs nothing.
pub const USED_UP_FOR: Duration = Duration::from_secs(24 * 60 * 60);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The picker's request to open one card it took.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartRequest {
    pub project: String,
    pub item_id: String,
    pub request_id: String,
}

/// The card's conversation, as opened.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Opened {
    pub request_id: String,
    pub session_id: u64,
    pub cwd: String,
    pub branch: String,
}

/// Where a card's conversation is, for the picker that took the card.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RunView {
    pub request_id: String,
    pub project: String,
    pub item_id: String,
    /// `running`, `waiting_permission`, `turn_ended`, `ended`, or `lost` (the
    /// Hub restarted, or the conversation could not be opened).
    pub state: &'static str,
    pub session_id: Option<u64>,
    pub pending_permissions: usize,
    pub stop_reason: Option<String>,
    pub turn_error: Option<String>,
    /// The summary block of the agent's last turn, masked.
    pub summary: Option<String>,
    pub reason: Option<String>,
    /// The last turn failed because the AI's paid allowance ran out.
    pub allowance_used_up: bool,
}

#[derive(Debug)]
pub enum BoardRunError {
    /// No usable `board-runs.json`.
    NotConfigured,
    BadRequest(&'static str),
    /// The board does not say the assignee took this request.
    NotTaken,
    /// The board's owner stopped everything.
    Paused,
    /// The board could not be asked.
    Unreached,
    /// This request was opened before (or tried); it is never opened again.
    AlreadyStarted,
    /// No such request was started here.
    NotFound,
    /// The ledger of started requests cannot be read or written, so nothing
    /// is opened (a request could otherwise open twice).
    Ledger,
    /// The card's folder could not be made.
    Folder(String),
    Agent(AcpSessionError),
    /// The AI's paid allowance ran out; its board work stays closed for
    /// `USED_UP_FOR`.
    AllowanceUsedUp,
}

impl std::fmt::Display for BoardRunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotConfigured => write!(f, "board runs are not set up on this Hub"),
            Self::BadRequest(reason) => write!(f, "{reason}"),
            Self::NotTaken => write!(
                f,
                "the board does not say this assignee took this request of this item"
            ),
            Self::Paused => write!(f, "the board's owner stopped everything"),
            Self::Unreached => write!(f, "the board could not be asked"),
            Self::AlreadyStarted => write!(
                f,
                "this request was already opened; it is never opened again"
            ),
            Self::NotFound => write!(f, "no such board run"),
            Self::Ledger => write!(
                f,
                "the ledger of started board runs cannot be read or written, so nothing is opened"
            ),
            Self::Folder(reason) => write!(f, "the card's folder could not be made: {reason}"),
            Self::Agent(error) => write!(f, "{error}"),
            Self::AllowanceUsedUp => write!(
                f,
                "this AI's paid allowance ran out; its board work stays closed for 24 hours, then one run is tried again"
            ),
        }
    }
}

#[derive(Clone, Debug)]
struct Started {
    project: String,
    item_id: String,
    /// The conversation; `None` after a restart or when opening failed.
    session: Option<u64>,
    /// Why the conversation could not be opened.
    failed: Option<String>,
}

#[derive(Deserialize, Serialize)]
struct LedgerLine {
    request_id: String,
    project: String,
    item_id: String,
}

pub struct BoardRuns {
    board: Arc<BoardSync>,
    acp: AcpSessions,
    git: RelayGit,
    /// The folder of the ledger; `None` keeps it in memory only (tests).
    ledger: Option<PathBuf>,
    /// The ledger exists but could not be read: nothing is opened, since a
    /// request it lists could otherwise be opened a second time.
    ledger_unreadable: bool,
    started: Mutex<BTreeMap<String, Started>>,
    /// One card is opened at a time, so two asks for one request cannot both pass.
    opening: tokio::sync::Mutex<()>,
    /// AIs whose paid allowance ran out, and until when they open no board work.
    used_up: Mutex<BTreeMap<String, Instant>>,
}

/// A board run's notice as the person's channels show it: which card and what
/// it waits for, never the conversation's words. Japanese, as the notification
/// labels are (`crate::notify::kind_label`).
fn notice_text(notice: &BoardNotice) -> (String, String) {
    let (session, board) = match notice {
        BoardNotice::PermissionWaiting { session, board, .. }
        | BoardNotice::TurnEnded { session, board, .. }
        | BoardNotice::AllowanceUsedUp { session, board, .. } => (session, board),
    };
    let title = format!("看板 {}（ACP #{session}）", board.item_id);
    let body = match notice {
        BoardNotice::PermissionWaiting { .. } => {
            "許可の確認を待っています。ダッシュボードのエージェントセッションで答えてください。"
        }
        BoardNotice::TurnEnded { failed: false, .. } => "回が終わりました。",
        BoardNotice::TurnEnded { failed: true, .. } => "回がエラーで終わりました。",
        BoardNotice::AllowanceUsedUp { .. } => {
            "この AI の無料分を使い切りました。この AI の看板の仕事は 24 時間開きません。"
        }
    };
    (title, body.to_owned())
}

/// Sends a board run's notice to ntfy and Web Push (the permission request
/// only), without the conversation's words. Neither carries an answer: the
/// person answers on the dashboard.
pub fn send_notice(
    notifications: Option<&Arc<crate::notify::Manager>>,
    push: Option<&Arc<crate::application::push::PushManager>>,
    notice: &BoardNotice,
) {
    let (title, body) = notice_text(notice);
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    match notice {
        BoardNotice::PermissionWaiting {
            session,
            request_key,
            ..
        } => {
            let id = format!("acp-{session}-{request_key}");
            if let Some(manager) = notifications {
                let _ = manager.send_approval(crate::notify::ApprovalPayload {
                    id: id.clone(),
                    session_id: *session as i64,
                    title: title.clone(),
                    body: body.clone(),
                    ..Default::default()
                });
            }
            if let Some(push) = push {
                let _ = push.send_approval(crate::application::push::ApprovalPayload {
                    id,
                    session_id: *session as i64,
                    title,
                    body,
                    url: "/".into(),
                    ..Default::default()
                });
            }
        }
        BoardNotice::TurnEnded {
            session, failed, ..
        } => {
            if let Some(manager) = notifications {
                let _ = manager.send_done(crate::notify::DonePayload {
                    id: format!("acp-{session}-turn-{unique}"),
                    session_id: *session as i64,
                    title,
                    summary: body,
                    kind: if *failed { "failure" } else { "" }.into(),
                });
            }
        }
        BoardNotice::AllowanceUsedUp { session, .. } => {
            if let Some(manager) = notifications {
                let _ = manager.send_done(crate::notify::DonePayload {
                    id: format!("acp-{session}-used-up-{unique}"),
                    session_id: *session as i64,
                    title,
                    summary: body,
                    kind: "needs_action".into(),
                });
            }
        }
    }
}

/// Compares two secrets without stopping at the first differing byte.
fn same_secret(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A revision a card's worktree may start at: a branch, tag or commit name.
fn valid_base(base: &str) -> bool {
    !base.is_empty()
        && base.len() <= 200
        && !base.starts_with('-')
        && !base.contains("..")
        && base
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | '^' | '~'))
}

fn short(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// An error or end reason as it leaves for the picker: masked and short.
fn masked(text: &str) -> String {
    short(&crate::notify::mask_outbound(text), REASON_MAX)
}

/// The summary block of the agent's last words, masked; `None` without one.
pub fn summary_of(turn_text: &str) -> Option<String> {
    let blocks = extract_blocks(turn_text, DONE_OPEN, DONE_CLOSE);
    let last = blocks.last()?.trim();
    (!last.is_empty()).then(|| short(&crate::notify::mask_outbound(last), SUMMARY_MAX))
}

/// The first prompt of a card's conversation, from the board's own words.
pub fn first_prompt(project: &str, item_id: &str, title: &str, source_ref: Option<&str>) -> String {
    let mut text = format!(
        "Work handed over on the board.\nProject: {project}\nCard: {item_id}\nRequest: {title}\n"
    );
    if let Some(reference) = source_ref {
        text.push_str(&format!("Reference: {reference}\n"));
    }
    text.push_str(&format!(
        "\nWork in this folder, a git worktree made for this card on a branch of its own. \
         When the work is done, end your last message with a summary of one or two sentences \
         in this form, and add `成果: <https URL>` inside it for a pull request you opened:\n\
         {DONE_OPEN} <summary> {DONE_CLOSE}\n"
    ));
    text
}

impl BoardRuns {
    /// `ledger_dir` holds the ledger of started requests (`None` = memory
    /// only). A request already in the ledger is never opened again.
    pub fn new(
        board: Arc<BoardSync>,
        acp: AcpSessions,
        git: RelayGit,
        ledger_dir: Option<&Path>,
    ) -> Self {
        let mut started = BTreeMap::new();
        let mut ledger_unreadable = false;
        if let Some(dir) = ledger_dir {
            match std::fs::read_to_string(dir.join(LEDGER)) {
                // A line cut short by a stop mid-write named a request that
                // never got its folder; skipping it is right.
                Ok(text) => {
                    for line in text.lines() {
                        if let Ok(entry) = serde_json::from_str::<LedgerLine>(line) {
                            started.insert(
                                entry.request_id,
                                Started {
                                    project: entry.project,
                                    item_id: entry.item_id,
                                    session: None,
                                    failed: Some("the Hub restarted".into()),
                                },
                            );
                        }
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => ledger_unreadable = true,
            }
        }
        Self {
            board,
            acp,
            git,
            ledger: ledger_dir.map(Path::to_path_buf),
            ledger_unreadable,
            started: Mutex::new(started),
            opening: tokio::sync::Mutex::new(()),
            used_up: Mutex::new(BTreeMap::new()),
        }
    }

    /// The sink for `AcpSessions::set_board_notices`: it closes an AI's board
    /// work when its allowance runs out, and passes every notice to the
    /// person's channels (`send_notice`).
    pub fn notice_sink(
        self: &Arc<Self>,
        notifications: Option<Arc<crate::notify::Manager>>,
        push: Option<Arc<crate::application::push::PushManager>>,
    ) -> Arc<NoticeSink> {
        let runs: Weak<Self> = Arc::downgrade(self);
        Arc::new(move |notice: BoardNotice| {
            if let BoardNotice::AllowanceUsedUp { provider, .. } = &notice
                && let Some(runs) = runs.upgrade()
            {
                runs.note_used_up(provider);
            }
            send_notice(notifications.as_ref(), push.as_ref(), &notice);
        })
    }

    /// Opens no board work of `provider` for `USED_UP_FOR`.
    pub fn note_used_up(&self, provider: &str) {
        lock(&self.used_up).insert(provider.to_owned(), Instant::now() + USED_UP_FOR);
    }

    /// Whether `provider`'s board work is closed because its allowance ran out.
    fn used_up(&self, provider: &str) -> bool {
        let mut used_up = lock(&self.used_up);
        let now = Instant::now();
        used_up.retain(|_, until| *until > now);
        used_up.contains_key(provider)
    }

    /// Whether board runs are set up (`board-runs.json` is readable).
    pub fn configured(&self) -> bool {
        self.board.board_runs().is_some()
    }

    /// Whether `presented` is the picker's writer key named in board-runs.json.
    /// No key file, an unreadable one or an empty presentation is a refusal.
    pub fn picker_key_matches(&self, presented: &str) -> bool {
        let Some(settings) = self.board.board_runs() else {
            return false;
        };
        let Some(key) = read_key(&settings.runs.picker_key_file) else {
            return false;
        };
        !presented.is_empty() && same_secret(presented, &key)
    }

    /// Opens the card the picker took: asks the board, writes the request to
    /// the ledger, makes the card's folder, and opens the conversation with
    /// the first prompt written from the board's words.
    pub async fn start(&self, request: &StartRequest) -> Result<Opened, BoardRunError> {
        let settings = self
            .board
            .board_runs()
            .ok_or(BoardRunError::NotConfigured)?;
        if self.ledger_unreadable {
            return Err(BoardRunError::Ledger);
        }
        // Checked before the board is asked and a folder is made, so a provider
        // the person has not marked costs no request (`open_for_board` checks
        // again when it opens).
        if let Some(reason) =
            crate::profile::declared::board_run_refusal_for(&settings.runs.provider)
        {
            return Err(BoardRunError::Agent(AcpSessionError::Refused(reason)));
        }
        // An AI whose allowance ran out costs no request either.
        if self.used_up(&settings.runs.provider) {
            return Err(BoardRunError::AllowanceUsedUp);
        }
        if request.project.trim().is_empty()
            || request.item_id.trim().is_empty()
            || request.request_id.trim().is_empty()
        {
            return Err(BoardRunError::BadRequest(
                "project, item_id and request_id are required",
            ));
        }
        let Some(repo) = settings
            .projects
            .iter()
            .find(|(project, _)| *project == request.project)
            .map(|(_, repo)| repo.clone())
        else {
            return Err(BoardRunError::BadRequest(
                "the project is not listed in board-runs.json",
            ));
        };
        let _one_at_a_time = self.opening.lock().await;
        if lock(&self.started).contains_key(&request.request_id) {
            return Err(BoardRunError::AlreadyStarted);
        }
        let (title, source_ref) = match self
            .board
            .taken_by_picker(
                &settings,
                &request.project,
                &request.item_id,
                &request.request_id,
            )
            .await
        {
            Taken::Yes { title, source_ref } => (title, source_ref),
            Taken::No => return Err(BoardRunError::NotTaken),
            Taken::Paused => return Err(BoardRunError::Paused),
            Taken::Unreached => return Err(BoardRunError::Unreached),
        };
        // From here the request counts as started, whatever happens next: it is
        // never opened twice, and a failure is reported, not retried.
        self.remember(request)?;
        let result = self
            .open(&settings, &repo, request, &title, source_ref.as_deref())
            .await;
        let mut started = lock(&self.started);
        if let Some(entry) = started.get_mut(&request.request_id) {
            match &result {
                Ok(opened) => entry.session = Some(opened.session_id),
                Err(error) => entry.failed = Some(masked(&error.to_string())),
            }
        }
        result
    }

    fn remember(&self, request: &StartRequest) -> Result<(), BoardRunError> {
        if let Some(folder) = &self.ledger {
            let line = serde_json::to_string(&LedgerLine {
                request_id: request.request_id.clone(),
                project: request.project.clone(),
                item_id: request.item_id.clone(),
            })
            .map_err(|_| BoardRunError::Ledger)?;
            let written = Dir::open_or_create_private_components(folder)
                .and_then(|dir| dir.open_append(LEDGER))
                .and_then(|mut file| {
                    file.write_all(format!("{line}\n").as_bytes())?;
                    file.sync_all()
                });
            // Without the ledger line a restart could open the card again.
            if written.is_err() {
                return Err(BoardRunError::Ledger);
            }
        }
        lock(&self.started).insert(
            request.request_id.clone(),
            Started {
                project: request.project.clone(),
                item_id: request.item_id.clone(),
                session: None,
                failed: None,
            },
        );
        Ok(())
    }

    async fn open(
        &self,
        settings: &BoardRunsSettings,
        repo: &Path,
        request: &StartRequest,
        title: &str,
        source_ref: Option<&str>,
    ) -> Result<Opened, BoardRunError> {
        let base = settings.runs.base.as_deref().unwrap_or("HEAD");
        if !valid_base(base) {
            return Err(BoardRunError::Folder(
                "base in board-runs.json is not a revision name".into(),
            ));
        }
        let name = format!(
            "{}-{}",
            safe_token(&request.item_id),
            safe_token(&request.request_id)
        );
        let folder: PathBuf = settings
            .runs
            .work_root
            .join(safe_token(&request.project))
            .join(&name);
        if std::fs::symlink_metadata(&folder).is_ok() {
            return Err(BoardRunError::Folder(
                "the card's folder already exists".into(),
            ));
        }
        let parent = folder
            .parent()
            .ok_or_else(|| BoardRunError::Folder("work_root has no parent".into()))?;
        Dir::open_or_create_private_components(parent)
            .map_err(|error| BoardRunError::Folder(error.to_string()))?;
        let branch = format!("many-ai-cli/board/{name}");
        let target = folder.to_string_lossy().into_owned();
        self.git
            .run(
                repo,
                &["worktree", "add", "-b", &branch, &target, base],
                FOLDER_TIMEOUT,
                &TaskCancellation::default(),
            )
            .await
            .map_err(|error| BoardRunError::Folder(short(&error, REASON_MAX)))?;
        let run =
            BoardRun::after_board_checks(&request.project, &request.item_id, &request.request_id);
        let prompt = first_prompt(&request.project, &request.item_id, title, source_ref);
        let view = self
            .acp
            .open_for_board(&run, &settings.runs.provider, &target, &prompt)
            .await
            .map_err(BoardRunError::Agent)?;
        Ok(Opened {
            request_id: request.request_id.clone(),
            session_id: view.id,
            cwd: target,
            branch,
        })
    }

    /// Where the card's conversation is. Read only.
    pub fn state(&self, request_id: &str) -> Result<RunView, BoardRunError> {
        let started = lock(&self.started)
            .get(request_id)
            .cloned()
            .ok_or(BoardRunError::NotFound)?;
        let mut view = RunView {
            request_id: request_id.to_owned(),
            project: started.project,
            item_id: started.item_id,
            state: "lost",
            session_id: started.session,
            pending_permissions: 0,
            stop_reason: None,
            turn_error: None,
            summary: None,
            reason: started.failed,
            allowance_used_up: false,
        };
        let Some(state) = started.session.and_then(|id| self.acp.board_run_state(id)) else {
            if view.reason.is_none() {
                view.reason = Some("the conversation is gone".into());
            }
            return Ok(view);
        };
        view.pending_permissions = state.pending_permissions;
        view.summary = summary_of(&state.turn_text);
        match &state.last_turn {
            Some(TurnOutcome::Ended { stop_reason }) => {
                view.stop_reason = Some(stop_reason.clone())
            }
            Some(TurnOutcome::Failed { message }) => {
                view.allowance_used_up = credit_exhausted(message);
                view.turn_error = Some(masked(message));
            }
            None => {}
        }
        view.reason = state.ended_reason.as_deref().map(masked);
        view.state = match state.phase {
            Phase::Ended => "ended",
            _ if state.pending_permissions > 0 => "waiting_permission",
            Phase::Running => "running",
            Phase::Idle if state.last_turn.is_some() => "turn_ended",
            Phase::Idle => "running",
        };
        Ok(view)
    }
}

#[cfg(test)]
pub(crate) mod tests;
