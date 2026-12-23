//! Production registration, transcript and completion integration. All session
//! admission is delegated to the sole SessionEngine; only bounded file-parser
//! continuations live in this worker owner.
use crate::{
    application::event_observer::{EventWarning, GitTurnCompletionCallbacks},
    approval::transcript::{
        parser::{ParseState, ProviderFormat},
        reader::ReadBudget,
    },
    config::{ConfigStore, RuntimePaths},
    files::{FilesService, GitTurnSnapshot},
    hub::task_owner::HubTaskHandle,
    orchestration::{
        child_launch::board::BoardStore,
        handoff::{
            HandoffStore, KIND_DONE, KIND_SESSION_END, KIND_SESSION_REATTACH, KIND_SESSION_START,
            KIND_TRANSCRIPT, KIND_TURN_SUMMARY, Record, RecordKey,
        },
        initial_prompt::{
            InitialPromptCallbacks, InitialPromptDriver, InitialPromptOutcome, InitialPromptRequest,
        },
    },
    proto::{
        self,
        core::*,
        time::{Timestamp, format_rfc3339, parse_rfc3339},
    },
    terminal::session::SessionEngine,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock, Weak},
    time::Duration,
};

mod branch_refresh;
mod handoff_hooks;
mod observations;
pub(crate) mod pending_shell;
#[cfg(test)]
mod recovery_core_prompt_tests;
mod subagent_activity;
#[cfg(test)]
mod tests;
mod transcript_path;
type ActiveRoutineProbe = dyn Fn(&str, Timestamp) -> bool + Send + Sync;
type RoutineRecorder = dyn Fn(&proto::DoneSummary) -> Result<(), SessionError> + Send + Sync;
type ConductorRenderer = dyn Fn(&OrchestrationId) -> Result<String, SessionError> + Send + Sync;
/// Types a notice into a parent through the orchestration program, which holds
/// it while the parent cannot take it (audit N04).
type ParentNotice = dyn Fn(SessionBinding, String, TaskCancellation) -> CoreFuture<'static, Result<(), SessionError>>
    + Send
    + Sync;
/// Types a request the Hub makes of an AI session (a handoff note, a turn
/// summary) as guarded input (audit N05). These used to be plain internal input:
/// pasted and entered into whatever the session showed, an approval prompt
/// included, where the Enter is the answer. `Ok(Some(rest))` is exactly what was
/// not written because the session cannot take it now.
async fn type_guarded(
    core: &SessionEngine,
    binding: SessionBinding,
    bytes: Vec<u8>,
) -> Result<Option<Vec<u8>>, SessionError> {
    let receipt = core
        .submit(
            binding,
            InputRequest {
                bytes,
                authority: InputAuthority::GuardedInternal,
            },
            Timestamp::now(),
            &TaskCancellation::default(),
        )
        .await;
    match receipt.disposition {
        InputDisposition::TransportWritten { .. } => Ok(None),
        InputDisposition::Failed {
            unsent_remainder,
            detail,
        } if guarded_input_held(&detail) => Ok(Some(unsent_remainder)),
        _ => Err(SessionError::Transport(
            "internal prompt delivery failed".into(),
        )),
    }
}
/// Keeps trying `rest` until the session takes it, for at most `wait`. `false`
/// when it was never typed: the caller gives the request up.
async fn type_when_free(
    workers: &Weak<SessionWorkers>,
    binding: SessionBinding,
    mut rest: Vec<u8>,
    wait: Duration,
    cancel: &TaskCancellation,
) -> bool {
    let until = tokio::time::Instant::now() + wait;
    loop {
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(500)) => {}
            _ = cancel.token().cancelled() => return false,
        }
        let Some(owner) = workers.upgrade() else {
            return false;
        };
        let Ok(core) = owner.core() else {
            return false;
        };
        match type_guarded(&core, binding, rest).await {
            Ok(None) => return true,
            Ok(Some(left)) if tokio::time::Instant::now() < until => rest = left,
            _ => return false,
        }
    }
}
type WorkflowCompletion =
    dyn Fn(SessionBinding, &proto::WorkflowProgress) -> Result<(), SessionError> + Send + Sync;
/// The `次:` and `未検証:` tails of a DONE summary as one handoff line.
/// `計画:` and `成果:` are the tails the board sync reads
/// (application::board_sync); they end these two and are not part of them.
fn intent_text(summary: &str) -> Option<String> {
    use std::sync::LazyLock;
    static NEXT: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?:^|(?-u:\s))次:(?-u:\s)*(.+?)(?:(?-u:\s)+(?:未検証|計画|成果):|$)")
            .unwrap()
    });
    static UNVERIFIED: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?:^|(?-u:\s))未検証:(?-u:\s)*(.+?)(?:(?-u:\s)+(?:計画|成果):|$)")
            .unwrap()
    });
    let next = NEXT
        .captures(summary)
        .map(|matched| matched[1].trim().to_owned())
        .unwrap_or_default();
    let unverified = UNVERIFIED
        .captures(summary)
        .map(|matched| matched[1].trim().to_owned())
        .unwrap_or_default();
    match (next.is_empty(), unverified.is_empty()) {
        (true, true) => None,
        (false, false) => Some(format!("次: {next} / 未検証: {unverified}")),
        (false, true) => Some(format!("次: {next}")),
        _ => Some(format!("未検証: {unverified}")),
    }
}
fn storage_error(detail: &str) -> SessionError {
    SessionError::Storage(StorageError {
        kind: StorageErrorKind::Write,
        detail: detail.into(),
    })
}

pub trait RegistrationHook: Send + Sync {
    fn registered(
        &self,
        binding: SessionBinding,
        metadata: &SpawnRegistrationMetadata,
    ) -> Result<(), SessionError>;
}
struct Owners {
    core: Weak<SessionEngine>,
    effects: Weak<dyn CoreEffectSink>,
}
pub struct SessionWorkers {
    config: Arc<ConfigStore>,
    paths: RuntimePaths,
    files: Arc<FilesService>,
    boards: Arc<BoardStore>,
    handoff: HandoffStore,
    tasks: HubTaskHandle,
    warning: EventWarning,
    owners: OnceLock<Owners>,
    started: std::sync::atomic::AtomicBool,
    this: Weak<SessionWorkers>,
    branch_refresh: Arc<branch_refresh::Owner>,
    conductor_renderer: OnceLock<Arc<ConductorRenderer>>,
    parent_notice: OnceLock<Arc<ParentNotice>>,
    active_routine_probe: OnceLock<Arc<ActiveRoutineProbe>>,
    routine_recorder: OnceLock<Arc<RoutineRecorder>>,
    observation_registry: OnceLock<super::spawn_policy::RegistrySnapshot>,
    observation_temporary: OnceLock<PathBuf>,
    workflow_completion: OnceLock<Arc<WorkflowCompletion>>,
    #[cfg(test)]
    completion_append_hook: OnceLock<Arc<dyn Fn() + Send + Sync>>,
}
pub struct SessionWorkerGuard {
    cancel: HubShutdownCancellation,
    join: Option<tokio::task::JoinHandle<()>>,
    branch_join: Option<tokio::task::JoinHandle<()>>,
}
impl Drop for SessionWorkerGuard {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(join) = self.join.take() {
            join.abort();
        }
        if let Some(join) = self.branch_join.take() {
            join.abort();
        }
    }
}
impl SessionWorkerGuard {
    /// Stop the polling producer before draining the effect lane it feeds.
    pub async fn stop_and_join(mut self) {
        self.cancel.cancel();
        // This task only admits periodic work. Already admitted refreshes are
        // retained by the Hub effect lane and drained after producers stop.
        if let Some(join) = self.branch_join.take() {
            join.abort();
            let _ = join.await;
        }
        if let Some(mut join) = self.join.take()
            && tokio::time::timeout(Duration::from_secs(2), &mut join)
                .await
                .is_err()
        {
            join.abort();
            let _ = join.await;
        }
    }
}
impl SessionWorkers {
    pub fn new(
        config: Arc<ConfigStore>,
        paths: RuntimePaths,
        files: Arc<FilesService>,
        tasks: HubTaskHandle,
        warning: EventWarning,
    ) -> Arc<Self> {
        Arc::new_cyclic(|this| Self {
            branch_refresh: branch_refresh::Owner::new(
                files.branch_reader(),
                this.clone(),
                tasks.clone(),
                crate::files::change_watch::ChangeWatch::native(),
            ),
            config,
            boards: Arc::new(BoardStore::new(&paths)),
            handoff: HandoffStore::new(paths.clone()),
            paths,
            files,
            tasks,
            warning,
            owners: OnceLock::new(),
            started: false.into(),
            this: this.clone(),
            conductor_renderer: OnceLock::new(),
            parent_notice: OnceLock::new(),
            active_routine_probe: OnceLock::new(),
            routine_recorder: OnceLock::new(),
            observation_registry: OnceLock::new(),
            observation_temporary: OnceLock::new(),
            workflow_completion: OnceLock::new(),
            #[cfg(test)]
            completion_append_hook: OnceLock::new(),
        })
    }
    #[cfg(test)]
    pub(crate) fn set_completion_append_hook(&self, hook: Arc<dyn Fn() + Send + Sync>) {
        assert!(self.completion_append_hook.set(hook).is_ok());
    }
    pub fn set_observation_registry(
        &self,
        registry: super::spawn_policy::RegistrySnapshot,
    ) -> Result<(), SessionError> {
        self.observation_registry
            .set(registry)
            .map_err(|_| SessionError::InvalidRequest("observation registry already bound".into()))
    }
    pub fn set_observation_temporary(&self, native_temporary: &Path) -> Result<(), SessionError> {
        let temporary = self.paths.usage_hook_temporary_dir(native_temporary);
        self.observation_temporary.set(temporary).map_err(|_| {
            SessionError::InvalidRequest("observation temporary root already bound".into())
        })
    }
    pub fn set_workflow_completion(
        &self,
        callback: Arc<WorkflowCompletion>,
    ) -> Result<(), SessionError> {
        self.workflow_completion.set(callback).map_err(|_| {
            SessionError::InvalidRequest("workflow completion callback already bound".into())
        })
    }
    pub fn set_conductor_renderer(
        &self,
        renderer: Arc<ConductorRenderer>,
    ) -> Result<(), SessionError> {
        self.conductor_renderer
            .set(renderer)
            .map_err(|_| SessionError::InvalidRequest("conductor renderer already bound".into()))
    }
    pub fn set_parent_notice(&self, notice: Arc<ParentNotice>) -> Result<(), SessionError> {
        self.parent_notice
            .set(notice)
            .map_err(|_| SessionError::InvalidRequest("parent notice already bound".into()))
    }
    pub fn set_active_routine_probe(
        &self,
        probe: Arc<ActiveRoutineProbe>,
    ) -> Result<(), SessionError> {
        self.active_routine_probe
            .set(probe)
            .map_err(|_| SessionError::InvalidRequest("routine probe already bound".into()))
    }
    pub fn set_routine_recorder(&self, recorder: Arc<RoutineRecorder>) -> Result<(), SessionError> {
        self.routine_recorder
            .set(recorder)
            .map_err(|_| SessionError::InvalidRequest("routine recorder already bound".into()))
    }
    pub(crate) fn enqueue_initial_request(
        &self,
        request: InitialPromptRequest,
    ) -> Result<(), SessionError> {
        // A registered AI CLI's input box is known only from its `screen`
        // declaration, read from the same registry the Hub launches with.
        let registry = self.observation_registry.get().cloned();
        let driver = Arc::new(
            InitialPromptDriver::new(
                Arc::downgrade(&self.core()?),
                self.this.upgrade().ok_or(SessionError::Shutdown)?,
            )
            .with_screen(Arc::new(move |provider| {
                let registry = registry.as_ref().and_then(|snapshot| snapshot().ok());
                crate::orchestration::initial_prompt::ScreenSignals::from_registry(
                    provider,
                    registry.as_ref(),
                )
            })),
        );
        drop(driver.start_owned(&self.tasks, request)?);
        Ok(())
    }
    pub(crate) fn conductor_prompt(id: &str) -> String {
        transcript_path::conductor_prompt(id)
    }
    pub fn enqueue_child_prompt(
        &self,
        child: &crate::orchestration::child_launch::RegisteredChild,
    ) -> Result<(), SessionError> {
        if let Some(request) = InitialPromptRequest::for_child(child) {
            self.enqueue_initial_request(request)?;
        }
        Ok(())
    }
    pub fn bind(
        &self,
        core: Weak<SessionEngine>,
        effects: Weak<dyn CoreEffectSink>,
    ) -> Result<(), SessionError> {
        self.owners
            .set(Owners { core, effects })
            .map_err(|_| SessionError::InvalidRequest("session worker owners already bound".into()))
    }
    fn core(&self) -> Result<Arc<SessionEngine>, SessionError> {
        self.owners
            .get()
            .and_then(|owners| owners.core.upgrade())
            .ok_or(SessionError::Shutdown)
    }
    async fn apply(&self, effects: CoreEffects) -> Result<(), SessionError> {
        let sink = self
            .owners
            .get()
            .and_then(|owners| owners.effects.upgrade())
            .ok_or(SessionError::Shutdown)?;
        sink.apply(effects).await.map_err(|failure| failure.error)
    }
    fn config(&self) -> Result<crate::config::Config, SessionError> {
        self.config
            .snapshot()
            .map(|s| s.config)
            .map_err(|_| storage_error("configuration snapshot unavailable"))
    }
    fn append_handoff(
        &self,
        binding: SessionBinding,
        mut record: Record,
    ) -> Result<(), SessionError> {
        if !self.config()?.handoff.enabled_or_default() {
            return Ok(());
        }
        let core = self.core()?;
        let Some(details) = core.details(binding.session) else {
            return Err(SessionError::StaleBinding);
        };
        if details.binding.incarnation != binding.incarnation {
            return Err(SessionError::StaleBinding);
        }
        let key = RecordKey::for_snapshot(&details.snapshot);
        record.provider = details.snapshot.provider;
        record.cwd = details.snapshot.cwd;
        record.branch = details.snapshot.branch;
        record.model = details.snapshot.model;
        record.subscription_id = details.snapshot.subscription_profile_id;
        self.handoff
            .append(key, record, Timestamp::now())
            .map_err(|_| storage_error("handoff record append failed"))
    }
    pub fn start(self: &Arc<Self>) -> Result<SessionWorkerGuard, SessionError> {
        let core = self.core()?;
        if self.started.swap(true, std::sync::atomic::Ordering::AcqRel) {
            return Err(SessionError::InvalidRequest(
                "session workers already started".into(),
            ));
        }
        // Subscribe synchronously before returning; listening cannot race the
        // first registration. Polling starts immediately, matching Go timers.
        let events = core.subscribe();
        let cancel = HubShutdownCancellation::default();
        let task_cancel = cancel.clone();
        let weak = Arc::downgrade(self);
        let join = tokio::spawn(async move {
            run(weak, events, task_cancel).await;
        });
        let branch_refresh = self.branch_refresh.clone();
        let branch_cancel = cancel.clone();
        let branch_join = tokio::spawn(async move {
            branch_refresh.run_timer(branch_cancel).await;
        });
        Ok(SessionWorkerGuard {
            cancel,
            join: Some(join),
            branch_join: Some(branch_join),
        })
    }
    async fn event(&self, event: CoreEvent) -> Result<(), SessionError> {
        match event {
            // A reattach under the same number is the same launch going on, so
            // it must not start a new handoff segment: the records written
            // before a Hub restart still belong to this session (#46).
            CoreEvent::Registered { binding, resumed } => self.append_handoff(
                binding,
                Record {
                    kind: if resumed {
                        KIND_SESSION_REATTACH
                    } else {
                        KIND_SESSION_START
                    }
                    .into(),
                    ..Default::default()
                },
            ),
            CoreEvent::TurnSummary {
                binding,
                turn,
                text,
            } => {
                if self.config()?.handoff.turn_summary_enabled() {
                    self.append_handoff(
                        binding,
                        Record {
                            kind: KIND_TURN_SUMMARY.into(),
                            turn,
                            text,
                            ..Default::default()
                        },
                    )
                } else {
                    Ok(())
                }
            }
            CoreEvent::TranscriptChanged { binding, path, .. } => self.append_handoff(
                binding,
                Record {
                    kind: KIND_TRANSCRIPT.into(),
                    transcript: path.to_string_lossy().into_owned(),
                    ..Default::default()
                },
            ),
            CoreEvent::Ended { binding, .. } => self.append_handoff(
                binding,
                Record {
                    kind: KIND_SESSION_END.into(),
                    ..Default::default()
                },
            ),
            CoreEvent::OutputObserved { binding, clean, at } => {
                let core = self.core()?;
                for message in self
                    .files
                    .observe_commit_output(core.as_ref(), binding, &clean, at)
                {
                    self.apply(core.broadcast_ui(message)).await?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
    /// Called by the ordered observer before publishing a completion frame.
    pub fn record_completed(
        &self,
        binding: SessionBinding,
        summary: &proto::DoneSummary,
    ) -> Result<(), SessionError> {
        let text = if summary.kind.trim().is_empty() {
            summary.text.clone()
        } else {
            format!("[{}] {}", summary.kind.trim(), summary.text)
        };
        self.append_handoff(
            binding,
            Record {
                kind: KIND_DONE.into(),
                text,
                ..Default::default()
            },
        )?;
        // A per-instance test seam makes a later append fail after the first
        // real append committed, without replacing storage or racing the OS.
        #[cfg(test)]
        if let Some(hook) = self.completion_append_hook.get() {
            hook();
        }
        if let Some(text) = intent_text(&summary.text) {
            self.append_handoff(
                binding,
                Record {
                    kind: crate::orchestration::handoff::KIND_INTENT.into(),
                    text,
                    ..Default::default()
                },
            )?;
        }
        Ok(())
    }
    async fn poll(
        &self,
        cursors: &mut BTreeMap<LiveSessionId, Cursor>,
    ) -> Result<(), SessionError> {
        let core = self.core()?;
        self.apply(core.evaluate_idle(Timestamp::now())).await?;
        let ids = core.active_ids();
        cursors.retain(|id, _| ids.contains(id));
        for id in ids {
            let Some(details) = core.details(id) else {
                continue;
            };
            if !details.connected || core.is_usage_probe(details.binding)? {
                continue;
            }
            let Some(format) = ProviderFormat::for_provider(&details.snapshot.provider) else {
                continue;
            };
            if let Some(cursor) = cursors.get(&id)
                && cursor.primed
                && details.snapshot.provider == "codex"
                && let Some(view) =
                    core.codex_thread_follow_view(details.binding, Timestamp::now())?
            {
                let (next, ambiguous) = transcript_path::thread_switch(
                    &self.paths,
                    &view,
                    &cursor.path,
                    Timestamp::now(),
                );
                core.apply_codex_thread_follow(details.binding, &cursor.path, next, ambiguous)?;
            }
            let Some(details) = core.details(id) else {
                continue;
            };
            let Some(path) = transcript_path::resolve(&self.paths, &details.transcript) else {
                if core.observe_transcript_miss(details.binding)? {
                    (self.warning)(
                        "approval marker source fell back to VT",
                        &SessionError::Transport(
                            "provider transcript unresolved for three polls".into(),
                        ),
                    );
                }
                continue;
            };
            // The selected path is a discovery hint. Reads authorize by a held
            // selected-root directory capability, never a check-then-reopen path.
            let file = match crate::application::session_observations::subagents::open_artifact(
                &self.paths,
                &path,
            ) {
                Ok(file) => file,
                Err(_) => {
                    if core.observe_transcript_miss(details.binding)? {
                        (self.warning)(
                            "approval marker source fell back to VT",
                            &storage_error("provider transcript is unreadable"),
                        );
                    }
                    continue;
                }
            };
            // The transcript this session follows changed (`/clear`, `/new`, a
            // resumed conversation). A file written moments ago is a new
            // conversation, so it is read from its start as live: a turn that
            // finished (and ended in a DONE block) before the switch was noticed
            // is not lost to the prime, which reads only the last entry.
            let switched = cursors.get(&id).is_some_and(|known| {
                known.primed && known.binding == details.binding && known.path != path
            });
            let fresh_file = switched && file_is_fresh(&file);
            let cursor = cursors
                .entry(id)
                .or_insert_with(|| Cursor::new(details.binding, path.clone()));
            if cursor.binding != details.binding || cursor.path != path {
                *cursor = Cursor::new(details.binding, path.clone());
            }
            // Sub-agent logs live outside the parent transcript (subagent_activity.rs).
            // Looked at every PROBE_INTERVAL, whatever `workflow.subagent_tree_enabled` says.
            let probe_at = Timestamp::now();
            if details.snapshot.state == "running"
                && cursor.subagent_checked_at.is_none_or(|at| {
                    probe_at
                        .duration_since(at)
                        .map_or(true, |elapsed| elapsed >= subagent_activity::PROBE_INTERVAL)
                })
            {
                cursor.subagent_checked_at = Some(probe_at);
                if let Some(latest) =
                    subagent_activity::latest_mtime(&self.paths, &details.snapshot.provider, &path)
                {
                    match core.apply_observation(
                        details.binding,
                        SessionObservation::SubagentActivity { latest },
                        probe_at,
                    ) {
                        Ok(effects) => self.apply(effects).await?,
                        Err(SessionError::StaleBinding) => {}
                        Err(error) => return Err(error),
                    }
                }
            }
            let prime = !cursor.primed && !fresh_file;
            let messages = if prime {
                cursor
                    .parse
                    .read_prime_tail_file(file, format, &ReadBudget::page())
            } else {
                cursor
                    .parse
                    .read_forward_file(file, format, &ReadBudget::live())
            };
            let messages = match messages {
                Ok(messages) => messages,
                Err(_) => {
                    if core.observe_transcript_miss(details.binding)? {
                        (self.warning)(
                            "approval marker source fell back to VT",
                            &storage_error("provider transcript is unreadable"),
                        );
                    }
                    continue;
                }
            };
            if prime && !cursor.parse.adopt_prime_cursor() {
                continue;
            }
            cursor.primed = true;
            if !core.is_current(details.binding) {
                continue;
            }
            let now = Timestamp::now();
            // Restore provider activity on prime as well as live reads. Existing
            // snapshots and session_update frames then carry the same state, so
            // reconnects need no separate client-side turn tracker.
            if let Some(active) = cursor.parse.codex_turn_active() {
                self.apply(core.observe_codex_turn_activity(details.binding, active, now)?)
                    .await?;
            }
            if let Some(active) = cursor.parse.claude_open_tools_active() {
                self.apply(core.observe_provider_open_tools(details.binding, active, now)?)
                    .await?;
            }
            let safe = cursor.parse.read_state.safe_offset;
            if cursor.published_path.as_ref() != Some(&path) || safe != cursor.published_offset {
                let effects = core.apply_observation(
                    details.binding,
                    SessionObservation::Transcript {
                        path: path.clone(),
                        agent_session_id: details.transcript.agent_session_id.clone(),
                        safe_offset: i64::try_from(safe).unwrap_or(i64::MAX),
                        grew_at: format_rfc3339(now).map_err(|_| {
                            SessionError::InvalidRequest(
                                "invalid transcript growth timestamp".into(),
                            )
                        })?,
                    },
                    now,
                )?;
                self.apply(effects).await?;
                cursor.published_path = Some(path.clone());
                cursor.published_offset = safe;
            }
            // Authoritative approval admission precedes UI delivery. A prime
            // reconstructs existing view, never a new Codex completion signal.
            self.apply(core.observe_transcript_batch(
                details.binding,
                path.clone(),
                &messages,
                prime,
                now,
            )?)
            .await?;
            for message in messages {
                let wire = serde_json::to_vec(&message)
                    .map_err(|_| storage_error("transcript message encoding failed"))?;
                let decoded = crate::proto::wire::decode::<proto::AgentChatMessage>(&wire)
                    .map_err(|_| storage_error("transcript message wire conversion failed"))?;
                self.apply(core.broadcast_ui(proto::Message {
                    r#type: "agent_chat".into(),
                    session_id: id.0,
                    provider: details.snapshot.provider.clone(),
                    messages: vec![decoded],
                    ..Default::default()
                }))
                .await?;
            }
            if !prime {
                for completion in cursor.parse.take_completions() {
                    if let Ok(at) = parse_rfc3339(&completion.at) {
                        // A confirmed Git work predicate must be established by
                        // completion capture; provider transcript end alone
                        // never turns ordinary conversation into a DONE card.
                        let summary = proto::DoneSummary {
                            session_id: id.0,
                            provider: "codex".into(),
                            text: completion.last_agent_message,
                            kind: "unknown".into(),
                            at: completion.at,
                            ..Default::default()
                        };
                        let label = details.snapshot.launch_label.clone();
                        let active = self
                            .active_routine_probe
                            .get()
                            .is_some_and(|probe| probe(&label, at));
                        self.apply(core.observe_codex_completion_with_routine(
                            details.binding,
                            summary,
                            at,
                            &label,
                            active,
                        )?)
                        .await?;
                    }
                }
            }
        }
        Ok(())
    }
}
/// How recently a switched-to transcript must have been written to count as
/// the start of a new conversation rather than an old one being resumed.
const FRESH_TRANSCRIPT: Duration = Duration::from_secs(120);
fn file_is_fresh(file: &std::fs::File) -> bool {
    file.metadata()
        .and_then(|meta| meta.modified())
        .is_ok_and(|modified| {
            modified
                .elapsed()
                .map_or(true, |age| age <= FRESH_TRANSCRIPT)
        })
}
struct Cursor {
    binding: SessionBinding,
    path: PathBuf,
    parse: ParseState,
    primed: bool,
    published_path: Option<PathBuf>,
    published_offset: u64,
    /// When the sub-agent log folder was last looked at (see `subagent_activity`).
    subagent_checked_at: Option<Timestamp>,
}
impl Cursor {
    fn new(binding: SessionBinding, path: PathBuf) -> Self {
        Self {
            binding,
            path,
            parse: ParseState::default(),
            primed: false,
            published_path: None,
            published_offset: 0,
            subagent_checked_at: None,
        }
    }
}
async fn run(
    weak: Weak<SessionWorkers>,
    mut events: Box<dyn CoreEventSubscription>,
    cancel: HubShutdownCancellation,
) {
    let mut tick = tokio::time::interval(Duration::from_millis(200));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut cursors = BTreeMap::new();
    let mut observations = observations::Collector::default();
    let mut transcript_tick = 0;
    loop {
        tokio::select! { biased;
            _ = cancel.token().cancelled() => break,
            event = events.next(&cancel) => {
                let Some(worker) = weak.upgrade() else { break; };
                match event {
                    CoreEventPoll::Event(event) => {
                        observations.event(&worker, &event.event);
                        if let Err(error) = worker.event(event.event).await { (worker.warning)("session worker event", &error); }
                    },
                    CoreEventPoll::Lagged {..} => { (worker.warning)("session worker event lag", &SessionError::Transport("completion evidence was lost; do not replay completed events".into())); cursors.clear(); },
                    CoreEventPoll::Cancelled | CoreEventPoll::Closed => break,
                }
            },
            _ = tick.tick() => {
                let Some(worker) = weak.upgrade() else { break; };
                transcript_tick += 1;
                let result = if transcript_tick == 5 { transcript_tick = 0; worker.poll(&mut cursors).await } else {
                    match worker.core() {Ok(core) => worker.apply(core.evaluate_idle(Timestamp::now())).await, Err(error) => Err(error)}
                };
                if let Err(error) = result { (worker.warning)("session worker poll", &error); }
                if let Err(error) = observations.poll(&worker, Timestamp::now()).await {
                    (worker.warning)("session observations", &error);
                }
            }
        }
    }
}
impl RegistrationHook for SessionWorkers {
    fn registered(
        &self,
        binding: SessionBinding,
        metadata: &SpawnRegistrationMetadata,
    ) -> Result<(), SessionError> {
        self.core()?.note_registration_prompt(binding, metadata)?;
        let request =
            InitialPromptRequest::for_registration(binding, metadata, |orchestration| match self
                .conductor_renderer
                .get()
            {
                Some(renderer) => renderer(orchestration),
                None => Ok(transcript_path::conductor_prompt(&orchestration.0)),
            })?;
        if let Some(request) = request {
            self.enqueue_initial_request(request)?;
        }
        Ok(())
    }
}
impl InitialPromptCallbacks for SessionWorkers {
    fn record_outcome(
        &self,
        binding: SessionBinding,
        outcome: &InitialPromptOutcome,
        at: Timestamp,
    ) -> Result<(), SessionError> {
        self.core()?
            .record_initial_prompt_outcome(binding, outcome, at)
    }
    fn append_board_failure<'a>(
        &'a self,
        path: &'a Path,
        text: String,
        cancel: &'a TaskCancellation,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async move {
            if cancel.token().is_cancelled() {
                return Err(SessionError::Cancelled);
            }
            if self.paths.is_trial() {
                transcript_path::check_trial_path(&self.paths, path)?;
            }
            self.boards
                .append(path, "hub", &text, Timestamp::now())
                .map_err(|_| storage_error("initial prompt failure board append failed"))
        })
    }
    fn notify_parent_failure<'a>(
        &'a self,
        parent: SessionBinding,
        limit: &'static str,
        detail: String,
        cancel: &'a TaskCancellation,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async move {
            // Audit N04: the parent may be on an approval prompt by now, and the
            // Enter of this notice would answer it. The orchestration program
            // types it as guarded input and holds it until the parent is free.
            let text = format!("[MANY-AI-CLI-ORCHESTRATION-ERROR] {limit}: {detail}");
            if let Some(notice) = self.parent_notice.get() {
                return notice(parent, text, cancel.clone()).await;
            }
            // No orchestration program is bound: guarded all the same, without a
            // place to hold it. The board already carries the failure.
            let core = self.core()?;
            let receipt = core
                .submit(
                    parent,
                    InputRequest {
                        bytes: format!("\x1b[200~{text}\x1b[201~\r").into_bytes(),
                        authority: InputAuthority::GuardedInternal,
                    },
                    Timestamp::now(),
                    cancel,
                )
                .await;
            match receipt.disposition {
                InputDisposition::TransportWritten { .. } => Ok(()),
                InputDisposition::Failed { detail, .. } if guarded_input_held(&detail) => {
                    Err(SessionError::Transport(format!(
                        "parent startup failure notice was not typed: {detail}"
                    )))
                }
                _ => Err(SessionError::Transport(
                    "parent startup failure notice could not be delivered".into(),
                )),
            }
        })
    }
    fn apply_effects<'a>(
        &'a self,
        effects: CoreEffects,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(self.apply(effects))
    }
    fn warning(&self, operation: &'static str, error: &SessionError) {
        (self.warning)(operation, error);
    }
}
impl GitTurnCompletionCallbacks for SessionWorkers {
    fn routine_completed<'a>(
        &'a self,
        _binding: SessionBinding,
        summary: &'a proto::DoneSummary,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async move { self.routine_recorder.get().ok_or(SessionError::Shutdown)?(summary) })
    }
    fn handoff_note_written<'a>(
        &'a self,
        binding: SessionBinding,
        path: &'a Path,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async move { self.finish_handoff_note(binding, path).await })
    }
    fn before_done_publish<'a>(
        &'a self,
        binding: SessionBinding,
        summary: &'a proto::DoneSummary,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async move { self.record_completed(binding, summary) })
    }
    fn inject_turn_summary<'a>(
        &'a self,
        binding: SessionBinding,
        turn: i64,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async move {
            let cfg = self.config()?;
            if !cfg.handoff.enabled_or_default() || !cfg.handoff.turn_summary_enabled() {
                return Ok(());
            }
            let core = self.core()?;
            if !core.begin_turn_summary(binding, turn, Timestamp::now())? {
                return Ok(());
            }
            let prompt = transcript_path::turn_summary_prompt(
                cfg.user_prefs.display.lang.is_empty()
                    || cfg.user_prefs.display.lang.eq_ignore_ascii_case("ja"),
            );
            let bytes = format!("\x1b[200~{prompt}\x1b[201~\r").into_bytes();
            let Some(rest) = type_guarded(&core, binding, bytes).await.map_err(|_| {
                SessionError::Transport("turn summary prompt delivery failed".into())
            })?
            else {
                return Ok(());
            };
            // Audit N05: the session is on an approval prompt (or not ready).
            // The request is typed once it is free, early enough for an answer
            // inside the 60 seconds `begin_turn_summary` waits; otherwise that
            // wait runs out and no summary is recorded for this turn.
            let retry = self.tasks.effect_permit().map_err(|_| {
                SessionError::Transport("turn summary prompt delivery unavailable".into())
            })?;
            let workers = self.this.clone();
            let cancel = retry.cancellation();
            drop(retry.start(async move {
                if !type_when_free(&workers, binding, rest, Duration::from_secs(20), &cancel).await
                    && !cancel.token().is_cancelled()
                    && let Some(owner) = workers.upgrade()
                {
                    (owner.warning)(
                        "turn summary prompt",
                        &SessionError::Transport(
                            "not typed: the session was waiting on an approval or not ready".into(),
                        ),
                    );
                }
            }));
            Ok(())
        })
    }
    fn after_git_turn_broadcast<'a>(
        &'a self,
        binding: SessionBinding,
        turn: &'a GitTurnSnapshot,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async move {
            let core = self.core()?;
            self.apply(core.completion_after_git(binding, turn.files, &turn.ended_at)?)
                .await
        })
    }
}
