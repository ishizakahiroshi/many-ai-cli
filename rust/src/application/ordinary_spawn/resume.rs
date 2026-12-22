//! Continuing a stopped session where it left off (the session cards: Hub
//! closed or stopped, the conversation stays on a card, and ［続ける］ starts
//! it again). Nothing here starts an AI on its own: only a person's press on
//! the signed-in dashboard reaches `resume_stopped`, and it starts exactly the
//! one row it names. Listing the cards and showing a stopped session's earlier
//! screen start nothing.
//!
//! A continued session is an ordinary start (`OrdinarySpawnService::start`)
//! with the stopped row's provider, folder and subscription profile (the
//! profile the row actually ran with, never a new automatic choice), the start
//! settings saved on the row (`LaunchSpec`; the defaults when none were saved),
//! the provider's declared arguments for opening that conversation
//! (`launch.resume_args`), and no first prompt. A setting that needs the
//! person's confirmation (skipping approvals) asks again exactly as `/api/spawn`
//! does.
use super::*;
use crate::proto::core::{
    ConversationArg, DbSessionId, SessionCardRow, SessionStorage, TranscriptSessionIdentity,
};
use serde::Serialize;

/// The row has no conversation id of its AI CLI (it started outside the Hub's
/// tracking, or its CLI names none: agy).
pub const NO_CONVERSATION: &str = "no_conversation_id";
/// The provider declares no way to open an earlier conversation.
pub const PROVIDER_CANNOT_RESUME: &str = "provider_cannot_resume";
/// The session's folder is gone (a removed worktree, a moved project).
pub const CWD_MISSING: &str = "cwd_missing";
/// How many rows back a continued session may name (`resumed_from` chain).
const CHAIN_LIMIT: usize = 64;

/// What ［続ける］ names. `risk_confirmed` is the person's answer to the same
/// confirmation `/api/spawn` asks for; `client_request_id` ties the new
/// session to the press the way an ordinary start does.
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ResumeRequest {
    pub db_session_id: i64,
    pub risk_confirmed: bool,
    pub client_request_id: String,
}

/// What a press of ［続ける］ did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResumeOutcome {
    /// A new session was started; it registers like any start.
    Started,
    /// A session continuing this row runs already; nothing was started.
    AlreadyRunning(LiveSessionId),
    /// A session continuing this row is still starting; nothing was started.
    Starting,
}

/// Why ［続ける］ started nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResumeError {
    /// The ordinary start refused (the same errors as `/api/spawn`, such as
    /// `risk_confirmation_required`).
    Spawn(SpawnError),
    /// This row cannot be continued. `reason` is one word the screen can
    /// branch on; `session` is the running session when there is one.
    Refused {
        status: u16,
        code: &'static str,
        reason: &'static str,
        session: Option<LiveSessionId>,
    },
}
fn refused(status: u16, code: &'static str, reason: &'static str) -> ResumeError {
    ResumeError::Refused {
        status,
        code,
        reason,
        session: None,
    }
}

/// One stopped session on the cards.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct SessionCard {
    /// The row's id: `/api/session-chat` and `/api/session-log` take it as
    /// `session_db_id` (the earlier screen), ［続ける］ and × name it.
    pub session_db_id: i64,
    pub provider: String,
    pub cwd: String,
    /// `label`, else `auto_title` (the session list's own rule); may be empty.
    pub name: String,
    pub label: String,
    pub auto_title: String,
    pub display_name: String,
    pub started_at: String,
    pub ended_at: String,
    pub last_output_at: String,
    pub state: String,
    pub end_reason: String,
    pub subscription_id: String,
    /// ［続ける］ opens the same conversation.
    pub resumable: bool,
    /// Why not, when not: `provider_cannot_resume`, `no_conversation_id` or
    /// `cwd_missing` (empty when resumable).
    pub resume_blocker: String,
    pub cwd_exists: bool,
    /// Started with approvals skipped (`bypassPermissions`, Codex
    /// `danger-full-access` or `never`); continuing asks for confirmation again.
    pub skips_confirmation: bool,
    /// Attachment records the Hub saved for the session (`/api/session-chat`;
    /// conversation bodies are not saved there).
    pub message_count: i64,
    /// The earlier screen has a terminal log to show (`/api/session-log`).
    pub log_available: bool,
    /// The row this one continued, if any.
    pub resumed_from: Option<i64>,
    /// The Hub still holds the stopped session (its × card in the live list);
    /// `null` after a Hub restart.
    pub live_session_id: Option<i64>,
}

/// A row the person did not start as an ordinary session: never a card, never
/// continued (the same line the Chrome reopen draws).
pub fn excluded_kind(row: &SessionCardRow) -> Option<&'static str> {
    if row.parent_session_id.0 != 0 || row.auto || !row.role.trim().is_empty() {
        Some("child")
    } else if !row.orchestration_id.0.trim().is_empty() {
        Some("orchestration")
    } else if row.provider.is_empty() || row.provider == "shell" {
        Some("shell")
    } else if config::is_headless_execution_mode(&saved_settings(row).0.execution_mode) {
        Some("headless")
    } else {
        None
    }
}

/// The start settings saved on the row, and whether there were any.
fn saved_settings(row: &SessionCardRow) -> (LaunchSpec, bool) {
    match serde_json::from_str::<LaunchSpec>(&row.launch_spec) {
        Ok(spec) if !row.launch_spec.trim().is_empty() => (spec, true),
        _ => (LaunchSpec::default(), false),
    }
}

fn skips_confirmation(spec: &LaunchSpec) -> bool {
    spec.permission_mode == "bypassPermissions"
        || spec.sandbox == "danger-full-access"
        || spec.ask_for_approval == "never"
}

fn cwd_exists(row: &SessionCardRow) -> bool {
    let path = Path::new(&row.cwd);
    // A network share or device path is never checked (that would contact
    // another host); a start refuses such a folder anyway.
    crate::files::scope::local_spelling(&row.cwd).is_ok() && path.is_absolute() && path.is_dir()
}

impl OrdinarySpawnService {
    /// Why ［続ける］ cannot open this row's conversation, else `None`.
    fn blocker(
        &self,
        row: &SessionCardRow,
        registry: Option<&crate::profile::registry::Registry>,
    ) -> Option<&'static str> {
        let usable = registry
            .and_then(|r| r.lookup(&row.provider))
            .is_some_and(|d| d.definition.enabled.unwrap_or(true) && d.definition.launch.is_some());
        let declared = registry.and_then(|r| r.declared(&row.provider));
        let launch = declared.as_ref().and_then(|d| d.launch.as_ref());
        if !usable || launch.is_none_or(|l| l.resume_args.is_empty()) {
            return Some(PROVIDER_CANNOT_RESUME);
        }
        if crate::core_provider_launch::resume_args(launch, row.agent_session_id.trim()).is_none() {
            return Some(NO_CONVERSATION);
        }
        if !cwd_exists(row) {
            return Some(CWD_MISSING);
        }
        None
    }

    /// Every session the Hub holds, by its row: the live id and whether its
    /// wrapper is connected (running).
    fn held_rows(&self) -> std::collections::BTreeMap<DbSessionId, (LiveSessionId, bool)> {
        self.core
            .registered_session_ids()
            .into_iter()
            .filter_map(|id| self.core.details(id))
            .filter_map(|d| d.db_id.map(|db| (db, (d.binding.session, d.connected))))
            .collect()
    }

    /// The session the Hub still holds for this row, if any.
    pub fn held_session(&self, row: DbSessionId) -> Option<LiveSessionId> {
        self.held_rows().get(&row).map(|(live, _)| *live)
    }

    /// Where a stopped session's own conversation record (the AI CLI's
    /// transcript) is found, rebuilt from its row the way a running session's
    /// is known: the folder, the start time, the conversation id, and the
    /// subscription profile's folder it ran with (the Hub's home otherwise).
    /// Each provider reads only its own folder field, so the profile's folder
    /// stands in all of them.
    pub fn stopped_identity(&self, row: &SessionCardRow) -> TranscriptSessionIdentity {
        let (profile_env, profile_dir) = self
            .config
            .snapshot()
            .ok()
            .and_then(|snapshot| {
                crate::profile::subscriptions::profile_environment(
                    self.config.runtime_paths(),
                    &self.home,
                    &snapshot.config,
                    &row.provider,
                    &row.subscription_id,
                )
            })
            .map(|(env, dir)| (env, dir.to_string_lossy().into_owned()))
            .unwrap_or_default();
        let conversation = row.agent_session_id.trim();
        TranscriptSessionIdentity {
            provider: row.provider.clone(),
            cwd: row.cwd.clone(),
            started_at: row.started_at.clone(),
            home_dir: self.home.to_string_lossy().into_owned(),
            claude_dir: profile_dir.clone(),
            codex_home: profile_dir.clone(),
            grok_home: profile_dir.clone(),
            agent_session_id: if crate::core_provider_session::conversation_id_shape(conversation) {
                conversation.to_owned()
            } else {
                String::new()
            },
            profile_env,
            profile_dir,
            ..Default::default()
        }
    }

    /// The running session that continues `from`, directly or through later
    /// rows (`resumed_from`).
    fn running_continuation(
        &self,
        storage: &dyn SessionStorage,
        from: DbSessionId,
    ) -> Option<LiveSessionId> {
        self.held_rows()
            .into_iter()
            .filter(|(_, (_, connected))| *connected)
            .find_map(|(row, (live, _))| {
                let mut current = row;
                for _ in 0..CHAIN_LIMIT {
                    let next = storage.session_resume_meta(current).ok()?.resumed_from?;
                    if next == from {
                        return Some(live);
                    }
                    current = next;
                }
                None
            })
    }

    /// The stopped sessions for the cards, newest first, at most `limit`.
    pub fn session_cards(
        &self,
        storage: &dyn SessionStorage,
        limit: usize,
    ) -> Result<Vec<SessionCard>, crate::proto::core::StorageError> {
        let rows = storage.session_card_rows(i64::try_from(limit).unwrap_or(i64::MAX))?;
        let registry = (self.registry)().ok();
        let held = self.held_rows();
        Ok(rows
            .into_iter()
            .filter(|row| excluded_kind(row).is_none())
            .take(limit)
            .map(|row| {
                let blocker = self.blocker(&row, registry.as_ref());
                let (settings, _) = saved_settings(&row);
                SessionCard {
                    session_db_id: row.id.0,
                    name: if row.label.trim().is_empty() {
                        row.auto_title.clone()
                    } else {
                        row.label.clone()
                    },
                    cwd_exists: cwd_exists(&row),
                    resumable: blocker.is_none(),
                    resume_blocker: blocker.unwrap_or_default().into(),
                    skips_confirmation: skips_confirmation(&settings),
                    log_available: !row.log_path.is_empty() && Path::new(&row.log_path).is_file(),
                    resumed_from: row.resumed_from.map(|id| id.0),
                    live_session_id: held.get(&row.id).map(|(live, _)| live.0),
                    provider: row.provider,
                    cwd: row.cwd,
                    label: row.label,
                    auto_title: row.auto_title,
                    display_name: row.display,
                    started_at: row.started_at,
                    ended_at: row.ended_at,
                    last_output_at: row.last_output_at,
                    state: row.state,
                    end_reason: row.end_reason,
                    subscription_id: row.subscription_id,
                    message_count: row.message_count,
                }
            })
            .collect())
    }

    /// ［続ける］ on one stopped row: start its conversation again, unless a
    /// session continuing it runs or starts already.
    pub async fn resume_stopped(
        self: &Arc<Self>,
        storage: Arc<dyn SessionStorage>,
        request: ResumeRequest,
        verified: &VerifiedConfirmationRequest,
        waiter: &HttpWaitCancellation,
        now: Timestamp,
        offset: i32,
    ) -> Result<ResumeOutcome, ResumeError> {
        // Starting an AI is the person's own press on the signed-in dashboard
        // (this machine's or a phone's over the Hub's allowed hosts); the Hub
        // token alone (the CLI, a session's AI, a script) is not.
        if !verified.from_ui() {
            return Err(refused(403, "dashboard_required", "dashboard_required"));
        }
        let from = DbSessionId(request.db_session_id);
        let row = storage
            .session_card_row(from)
            .map_err(|_| refused(503, "storage_unavailable", "storage_unavailable"))?
            .ok_or_else(|| refused(404, "session_not_found", "not_found"))?;
        if let Some(reason) = excluded_kind(&row) {
            return Err(refused(400, "session_not_resumable", reason));
        }
        if let Some((live, connected)) = self.held_rows().get(&row.id).copied()
            && (connected || row.ended_at.is_empty())
        {
            return Err(ResumeError::Refused {
                status: 409,
                code: "session_running",
                reason: "running",
                session: Some(live),
            });
        }
        if row.ended_at.is_empty() {
            return Err(refused(409, "session_running", "running"));
        }
        // One press, one session: a second press (or a second screen) while
        // the first start is under way, or after it registered, starts nothing.
        let Some(_claim) = ResumeClaim::take(self, from) else {
            return Ok(ResumeOutcome::Starting);
        };
        if let Some(live) = self.running_continuation(storage.as_ref(), from) {
            return Ok(ResumeOutcome::AlreadyRunning(live));
        }
        if self.core.resume_pending(from) {
            return Ok(ResumeOutcome::Starting);
        }
        let registry = (self.registry)().ok();
        match self.blocker(&row, registry.as_ref()) {
            Some(CWD_MISSING) => return Err(refused(400, "cwd_missing", CWD_MISSING)),
            Some(reason) => return Err(refused(409, "resume_unavailable", reason)),
            None => {}
        }
        let conversation = ConversationArg::new(row.agent_session_id.trim())
            .ok_or_else(|| refused(409, "resume_unavailable", NO_CONVERSATION))?;
        let (settings, known) = saved_settings(&row);
        let label = row.label.trim();
        let label = if label.starts_with('-')
            || !crate::profile::validation::valid_spawn_model_label(label)
        {
            String::new()
        } else {
            label.to_owned()
        };
        let body = OrdinarySpawnRequest {
            client_request_id: request.client_request_id,
            provider: row.provider.clone(),
            cwd: row.cwd.clone(),
            model: settings.model,
            model_selection_mode: settings.model_selection_mode,
            risk_confirmed: request.risk_confirmed,
            label,
            permission_mode: settings.permission_mode,
            sandbox: settings.sandbox,
            ask_for_approval: settings.ask_for_approval,
            route: settings.route,
            utf8_session: settings.utf8_session,
            // The folder it ran in (a kept worktree included), as it is.
            isolate_worktree: Some(false),
            delegation: known.then_some(settings.delegation),
            // The profile it ran with: an automatic choice is made only once,
            // when the session first started.
            subscription_profile_id: row.subscription_id.clone(),
            effort: settings.effort,
            execution_mode: settings.execution_mode,
            permission_preset: settings.permission_preset,
            // Nothing is sent: the conversation opens waiting for the person.
            initial_prompt: String::new(),
            ..Default::default()
        };
        self.start(
            body,
            verified,
            waiter,
            now,
            offset,
            Some(Reopen::Stopped(Continue { from, conversation })),
        )
        .await
        .map(|_| ResumeOutcome::Started)
        .map_err(ResumeError::Spawn)
    }
}

/// The stopped row a start continues and the conversation it opens.
pub(super) struct Continue {
    pub(super) from: DbSessionId,
    pub(super) conversation: ConversationArg,
}
impl Continue {
    /// The ordinary start's kind, opening the conversation. Only an ordinary
    /// AI start continues a session.
    pub(super) fn kind(&self, ordinary: WrappedStartKind) -> Result<WrappedStartKind, SpawnError> {
        match ordinary {
            WrappedStartKind::OrdinaryAi { delegation } => Ok(WrappedStartKind::Resume {
                conversation: self.conversation,
                delegation,
            }),
            _ => Err(SpawnError::bad("unsupported session")),
        }
    }
    pub(super) fn mark(&self, metadata: &mut SpawnRegistrationMetadata) {
        metadata.resumed_from = Some(self.from);
        metadata.resumed_conversation = self.conversation.as_str().to_owned();
    }
}

/// While a press of ［続ける］ on a row is being handled, no other press on the
/// same row proceeds.
struct ResumeClaim<'a> {
    service: &'a OrdinarySpawnService,
    row: DbSessionId,
}
impl<'a> ResumeClaim<'a> {
    fn take(service: &'a OrdinarySpawnService, row: DbSessionId) -> Option<Self> {
        let mut claimed = service
            .resuming
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        claimed.insert(row).then_some(Self { service, row })
    }
}
impl Drop for ResumeClaim<'_> {
    fn drop(&mut self) {
        self.service
            .resuming
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&self.row);
    }
}
