//! The single Hub session state owner. Registration explicitly initializes
//! optional persistence outside the state lock before publishing the new card.
//! All returned CoreEffects are unapplied. Only asynchronous input/actions call
//! the injected effect sink, and never while holding the state mutex.
use super::{
    events::CoreEventBus,
    input::InputState,
    journal::SessionJournal,
    replay::{self, ReplayBuffer},
    vt::VtBuffer,
};
use crate::proto::time::Timestamp;
use crate::{
    approval::{
        marker::TranscriptSource,
        record::ApprovalState,
        suppression::{MarkerSuppressionDecision, MarkerSuppressionState},
    },
    proto::{self, core::*},
    storage::mask_secrets,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{Arc, Mutex, RwLock},
    time::Duration,
};

mod approvals;
mod authorization;
pub mod board_input;
mod branch;
pub mod completion;
pub mod confirmations;
mod headless_progress;
mod input;
pub mod iris_confirmation;
mod lane;
mod lifecycle;
mod observations;
mod relay;
mod spawning;
mod ui;
mod usage;

pub const USER_TURN_MARKER: &[u8] = b"\x1b]47777;user-turn\x07";
pub type LiveApprovalPolicy =
    Arc<dyn Fn(&str, &str, &proto::ApprovalSummary) -> bool + Send + Sync>;
/// Whether "approve all" is still on for a session (`approval::approve_all`).
pub type LiveApproveAll = Arc<dyn Fn(LiveSessionId) -> bool + Send + Sync>;
pub type EngineWarningHandler = Arc<dyn Fn(&str, &SessionError) + Send + Sync>;
pub type DetectedModelRoute = Arc<dyn Fn(&str, &str) -> String + Send + Sync>;
pub type SubscriptionName = Arc<dyn Fn(&str, &str) -> String + Send + Sync>;
/// The variable and folder a subscription profile gives a session of the
/// provider (`launch.config_dir_env`), for an exact provider key and normalized
/// profile ID. `None` when the provider has no profiles or it cannot be resolved.
pub type SubscriptionDir = Arc<dyn Fn(&str, &str) -> Option<(String, String)> + Send + Sync>;
pub type BranchLookup = Arc<dyn Fn(String) -> CoreFuture<'static, String> + Send + Sync>;
/// Reads the unanswered shell calls of a session's provider transcript. `None`
/// means the transcript could not be read. Called outside the state lock.
pub type PendingShellLookup = Arc<
    dyn Fn(TranscriptSessionIdentity) -> CoreFuture<'static, Option<Vec<String>>> + Send + Sync,
>;
/// The handoff records already on disk, as far as session numbering needs
/// them (#44). Called outside the state lock, under the registration lock.
pub trait SessionRecordIndex: Send + Sync {
    /// Highest session number that already has records on `day` (`YYYYMMDD`).
    fn highest_number_on(&self, day: &str) -> std::io::Result<i64>;
    /// Save only the numbering day and its high-water mark, before acknowledgement.
    fn save_number(&self, day: &str, number: i64) -> std::io::Result<()>;
    /// Whether a wrapper coming back as `number` is a launch an earlier
    /// version recorded under the bare number, so it keeps writing there.
    fn continues_legacy_launch(
        &self,
        number: i64,
        started_at: &str,
        provider: &str,
        cwd: &str,
    ) -> bool;
    /// Records a launch of an AI only a person starts (its number, day and
    /// provider) when the Hub registers it. Written whether or not handoff
    /// recording is on. A wrapper that comes back after a Hub restart has
    /// nothing else to show that the Hub started it.
    fn save_launch(&self, _day: &str, _number: i64, _provider: &str) -> std::io::Result<()> {
        Ok(())
    }
    /// Forgets that launch once it has ended, so it cannot be re-attached.
    fn end_launch(&self, _day: &str, _number: i64) -> std::io::Result<()> {
        Ok(())
    }
    /// Whether that launch was recorded and has not ended.
    fn launch_recorded(&self, _day: &str, _number: i64, _provider: &str) -> bool {
        false
    }
}
pub struct EngineOptions {
    pub hub_instance: String,
    /// Session numbers are the day's running count (#44): a Hub started again
    /// on the same day continues above the numbers this index has recorded.
    /// Absence numbers each day from 1, skipping numbers still in use.
    pub record_index: Option<Arc<dyn SessionRecordIndex>>,
    pub token_statusbar: bool,
    /// Live cache/config route inference; never performs network IO.
    pub model_route: DetectedModelRoute,
    /// Current display label for an exact provider key and normalized profile ID.
    pub subscription_name: SubscriptionName,
    /// Where the session's profile moved the provider's data, so its history
    /// is read from there. Absence reads every session from the default place.
    pub subscription_dir: SubscriptionDir,
    /// Production binds the same bounded Git lookup used by periodic refresh.
    pub branch_lookup: BranchLookup,
    pub submit_timing: SubmitTiming,
    pub idle_after: Duration,
    /// How long the screen must stay quiet before it is read for a native
    /// approval prompt (see `NATIVE_SETTLE` in observations.rs). Zero reads it
    /// on every output chunk, the way the engine did before; only the unit
    /// tests' default does that, so their fixtures need no clock.
    pub native_settle: Duration,
    pub approval_phrases: BTreeMap<String, Vec<String>>,
    /// Live policy lookup; absence means automatic approvals are disabled.
    pub approval_policy: Option<LiveApprovalPolicy>,
    /// Live "approve all" lookup; absence means it is never on.
    pub approve_all: Option<LiveApproveAll>,
    /// Transcript evidence for heading-style shell prompts (audit U23). Absence
    /// leaves such prompts unverified: only a person may approve them.
    pub pending_shell: Option<PendingShellLookup>,
    /// Required for confirmation disclosure and actual child/refusal dispatch.
    /// Absence leaves the capability explicitly unavailable.
    pub confirmation_executor: Option<Arc<dyn confirmations::ConfirmationExecutor>>,
    /// Reports optional persistence degradation without copying user bodies.
    pub warning: EngineWarningHandler,
}
impl Default for EngineOptions {
    fn default() -> Self {
        Self {
            hub_instance: String::new(),
            record_index: None,
            subscription_name: Arc::new(|_, _| String::new()),
            subscription_dir: Arc::new(|_, _| None),
            branch_lookup: Arc::new(|_| Box::pin(async { String::new() })),
            token_statusbar: true,
            model_route: Arc::new(|provider, model| {
                if model.trim().is_empty() {
                    ""
                } else if model.contains(":cloud") {
                    "ollama"
                } else if provider == "claude" {
                    "anthropic"
                } else if provider == "codex" {
                    "openai"
                } else {
                    ""
                }
                .into()
            }),
            submit_timing: SubmitTiming::default(),
            idle_after: Duration::from_secs(3),
            native_settle: if cfg!(test) {
                Duration::ZERO
            } else {
                observations::NATIVE_SETTLE
            },
            approval_phrases: BTreeMap::new(),
            approval_policy: None,
            approve_all: None,
            pending_shell: None,
            confirmation_executor: None,
            warning: Arc::new(|operation, error| eprintln!("session core {operation}: {error:?}")),
        }
    }
}
pub struct SessionEngine {
    ui_presence: tokio::sync::watch::Sender<UiPresence>,
    options: EngineOptions,
    approval_phrases: RwLock<BTreeMap<String, Vec<String>>>,
    state: Mutex<State>,
    /// Serializes init/restore I/O without blocking output/input under state.
    registration: tokio::sync::Mutex<()>,
    journal: Arc<SessionJournal>,
    transport: Arc<dyn WrapperTransport>,
    effects: Arc<dyn CoreEffectSink>,
    spawner: Arc<dyn WrappedSessionSpawner>,
    events: CoreEventBus,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct UiPresence {
    pub generation: u64,
    pub count: usize,
    pub disconnected_at: Option<tokio::time::Instant>,
}
struct PendingSpawn {
    lease: ProviderSpawnLease,
    metadata: SpawnRegistrationMetadata,
}
struct State {
    /// Highest number given out on `numbering_day` (#44).
    next_id: i64,
    /// `YYYYMMDD` of the latest number given out; empty before the first.
    numbering_day: String,
    next_incarnation: u64,
    next_reservation: u64,
    auth_epoch: AuthEpoch,
    sessions: BTreeMap<LiveSessionId, Session>,
    /// Dismissed numbers with the start days of the launches dismissed under
    /// them. A wrapper started on such a day may not come back; the same
    /// number given out again on a later day may. An empty day is unknown and
    /// stops every launch under that number.
    dismissed: BTreeMap<LiveSessionId, BTreeSet<String>>,
    /// Every rollout a Codex session of this Hub has read, with the time it was
    /// first seen unread (`None`: a running session still reads it). Kept after
    /// the session closes, so its conversation is not taken for another
    /// session's next thread.
    codex_rollouts: BTreeMap<String, Option<Timestamp>>,
    revoked_relay_children: BTreeSet<String>,
    uis: BTreeMap<UiConnectionId, UiState>,
    retired_uis: BTreeMap<(UiConnectionId, AuthEpoch), Arc<authorization::UiWorkState>>,
    last_ui_size: TerminalSize,
    admission: AdmissionState,
    spawn_proofs: BTreeMap<String, PendingSpawn>,
    persistence_lane: Arc<lane::InputLane>,
    confirmations: BTreeMap<SpawnConfirmationId, ConfirmationEntry>,
    next_confirmation: u64,
    next_confirmation_decision: u64,
    confirmations_stopped: bool,
}
struct Session {
    binding: SessionBinding,
    snapshot: SessionSnapshot,
    connected: bool,
    pid: i64,
    db_id: Option<DbSessionId>,
    git_root: Option<PathBuf>,
    branch_refresh: branch::RefreshState,
    transcript: TranscriptSessionIdentity,
    /// The conversation id this incarnation last wrote to its row (see the
    /// transcript observation). A stale id read again is not written back.
    saved_conversation_id: String,
    transcript_offset: i64,
    approval: ApprovalState,
    marker_source: TranscriptSource,
    marker_suppression: MarkerSuppressionState,
    approval_reservation: Option<(ApprovalReservationId, ApprovalActionBinding)>,
    workflow: Option<proto::WorkflowProgress>,
    subagents: Option<proto::SubagentTree>,
    observer_turn_started_at: Timestamp,
    cross_message_screen_signature: String,
    done: Option<proto::DoneSummary>,
    completion: completion::CompletionState,
    replay: ReplayBuffer,
    replay_epoch: ReplayEpoch,
    pty_bytes_seen: i64,
    vt: VtBuffer,
    size: TerminalSize,
    resize_debounce: Option<Timestamp>,
    controlling_ui: Option<UiConnectionId>,
    input: InputState,
    input_lane: Arc<lane::InputLane>,
    iris_ack: Option<(InputSeq, tokio::sync::oneshot::Sender<()>)>,
    iris_invalidated: Option<CandidateIdentity>,
    awaiting_submit_enter: bool,
    last_output: Option<Timestamp>,
    /// High-water mark of the provider's sub-agent log folder; reset by a new turn.
    subagent_activity_at: Option<Timestamp>,
    /// Hub wall-clock time when sub-agent log growth was last observed during a running turn (A2).
    subagent_activity_observed_at: Option<Timestamp>,
    /// Hub wall-clock time when live post-prime transcript offset grew during a running turn (A2).
    live_transcript_grew_at: Option<Timestamp>,
    /// When `transcript_grew_at` last went to the UI, and whether a newer value waits.
    transcript_grew_sent_at: Option<Timestamp>,
    transcript_grew_pending: bool,
    output_generation: u64,
    usage_probe: bool,
    subscription_login: bool,
    /// Output arrived since the screen was last read for a native prompt. The
    /// read waits for the screen to settle (`NATIVE_SETTLE`, see observations.rs).
    native_scan_pending: bool,
    /// Whether the last settled look at the screen found a native approval prompt.
    native_prompt_visible: bool,
    /// Last transcript read of unanswered shell calls (`None`: not read or
    /// unreadable). Filled outside the lock by `refresh_pending_shell`.
    pending_shell: Option<Arc<[String]>>,
    usage: Option<proto::Message>,
    model_revision: u64,
    initial_model_scan_bytes: usize,
    initial_model_scan_done: bool,
    ended: Option<SessionEnd>,
}
pub struct SessionObservationSnapshot {
    pub details: SessionDetails,
    pub tail: Vec<String>,
    pub output_generation: u64,
    pub confirmed_turn: u64,
    pub turn_started_at: Timestamp,
    pub resize_debounce: Option<Timestamp>,
}
struct UiState {
    binding: UiBinding,
    authorization: Option<Arc<dyn UiAuthorization>>,
    active: Option<LiveSessionId>,
    sizes: BTreeMap<LiveSessionId, TerminalSize>,
    priming: bool,
    queued: Vec<UiFrame>,
    work: Arc<authorization::UiWorkState>,
}
enum UiFrame {
    Message(Box<proto::Message>),
    GitTurn(GitTurnNotification),
    SpawnCorrelation(SpawnCorrelationNotification),
    HeadlessProgress(HeadlessProgressNotification),
}
struct ConfirmationEntry {
    pending: PendingSpawnConfirmation,
    completion: Arc<confirmations::Completion>,
    decision: Option<u64>,
}
fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}
/// Session numbering (#44). The number on screen is the day's running count;
/// the handoff records are named by day and number, so a number given out
/// again on another day never reaches an earlier launch's records.
impl State {
    /// On a new day, numbering starts above `floor`: the highest number the
    /// handoff records already use that day (a Hub restarted the same day
    /// does not go back to 1).
    fn enter_numbering_day(&mut self, day: &str, floor: Option<i64>) {
        if self.numbering_day != day {
            self.numbering_day = day.to_owned();
            self.next_id = floor.unwrap_or(0).max(0);
        }
    }
    /// The next number of the current day. Numbers still held by a card on
    /// screen (a session started before midnight keeps its number) and numbers
    /// dismissed on an unknown day are skipped.
    fn next_free_number(&self) -> Option<LiveSessionId> {
        let mut candidate = self.next_id.checked_add(1)?;
        while self.sessions.contains_key(&LiveSessionId(candidate))
            || self
                .dismissed
                .get(&LiveSessionId(candidate))
                .is_some_and(|days| days.contains(""))
        {
            candidate = candidate.checked_add(1)?;
        }
        Some(LiveSessionId(candidate))
    }
    /// Whether a wrapper started on `day` may not come back as `id`.
    fn dismissed_for(&self, id: LiveSessionId, day: &str) -> bool {
        self.dismissed
            .get(&id)
            .is_some_and(|days| days.contains("") || days.contains(day))
    }
    fn mark_dismissed(&mut self, id: LiveSessionId, started_at: &str) {
        let day = crate::orchestration::handoff::record_day(started_at).unwrap_or_default();
        self.dismissed.entry(id).or_default().insert(day);
    }
    /// Records what each Codex session reads now and returns the rollouts that
    /// were read before and no longer are. `codex` is the provider of the
    /// asking session, which the caller has already checked is Codex.
    fn released_codex_rollouts(&mut self, codex: &str, now: Timestamp) -> Vec<ReleasedRollout> {
        let mut read = BTreeSet::new();
        for s in self.sessions.values() {
            if s.snapshot.provider != codex {
                continue;
            }
            let running = !terminal(&s.snapshot.state);
            for path in [
                s.transcript.native_log_path.clone(),
                s.marker_source.resolved_path.to_string_lossy().into_owned(),
            ] {
                if path.is_empty() {
                    continue;
                }
                self.codex_rollouts.entry(path.clone()).or_insert(None);
                if running {
                    read.insert(path);
                }
            }
        }
        let mut released = Vec::new();
        for (path, released_at) in &mut self.codex_rollouts {
            if read.contains(path) {
                *released_at = None;
            } else {
                released.push(ReleasedRollout {
                    path: path.clone(),
                    released_at: *released_at.get_or_insert(now),
                });
            }
        }
        released
    }
}
impl SessionEngine {
    /// Highest number already recorded on `day`, read only when numbering
    /// enters that day. Blocking I/O: call outside the state lock.
    fn numbering_floor(&self, day: &str) -> Result<Option<i64>, SessionError> {
        if lock(&self.state).numbering_day == day {
            return Ok(None);
        }
        self.options
            .record_index
            .as_ref()
            .map(|index| index.highest_number_on(day))
            .transpose()
            .map_err(|_| {
                SessionError::Storage(StorageError {
                    kind: StorageErrorKind::Query,
                    detail: "could not read the daily session number".into(),
                })
            })
    }
    fn save_number(&self, day: &str, number: i64) -> Result<(), SessionError> {
        if let Some(index) = &self.options.record_index {
            index.save_number(day, number).map_err(|_| {
                SessionError::Storage(StorageError {
                    kind: StorageErrorKind::Write,
                    detail: "could not save the daily session number".into(),
                })
            })?;
        }
        Ok(())
    }
}
fn timestamp(now: Timestamp) -> Result<String, SessionError> {
    proto::time::format_rfc3339(now).map_err(|_| {
        SessionError::InvalidRequest("timestamp is outside the supported range".into())
    })
}
fn terminal(state: &str) -> bool {
    matches!(
        state,
        "completed" | "error" | "disconnected" | "done" | "timeout" | "dismissed"
    )
}
fn history(
    id: LiveSessionId,
    now: Timestamp,
    kind: &str,
    values: JsonObject,
) -> Result<CoreEffect, SessionError> {
    Ok(history_at(id, timestamp(now)?, kind, values))
}
fn history_at(id: LiveSessionId, at: String, kind: &str, mut values: JsonObject) -> CoreEffect {
    values.insert("ts".into(), at.into());
    values.insert("type".into(), kind.into());
    values.insert("session_id".into(), id.0.into());
    CoreEffect::Persist(PersistenceEffect::Event {
        session: id,
        event: HistoryEvent(values),
    })
}
fn object(value: serde_json::Value) -> JsonObject {
    value.as_object().cloned().expect("internal history object")
}
impl SessionEngine {
    pub fn new(
        options: EngineOptions,
        journal: Arc<SessionJournal>,
        transport: Arc<dyn WrapperTransport>,
        effects: Arc<dyn CoreEffectSink>,
        spawner: Arc<dyn WrappedSessionSpawner>,
        events: CoreEventBus,
    ) -> Self {
        Self {
            approval_phrases: RwLock::new(options.approval_phrases.clone()),
            options,
            ui_presence: tokio::sync::watch::channel(UiPresence::default()).0,
            state: Mutex::new(State {
                next_id: 0,
                numbering_day: String::new(),
                next_incarnation: 0,
                next_reservation: 0,
                auth_epoch: AuthEpoch(0),
                sessions: BTreeMap::new(),
                dismissed: BTreeMap::new(),
                codex_rollouts: BTreeMap::new(),
                revoked_relay_children: BTreeSet::new(),
                uis: BTreeMap::new(),
                retired_uis: BTreeMap::new(),
                last_ui_size: TerminalSize::default(),
                admission: AdmissionState::default(),
                spawn_proofs: BTreeMap::new(),
                persistence_lane: Arc::new(lane::InputLane::default()),
                confirmations: BTreeMap::new(),
                next_confirmation: 0,
                next_confirmation_decision: 0,
                confirmations_stopped: false,
            }),
            registration: tokio::sync::Mutex::new(()),
            journal,
            transport,
            effects,
            spawner,
            events,
        }
    }
    pub fn journal(&self) -> &Arc<SessionJournal> {
        &self.journal
    }
    pub fn set_approval_phrases(&self, set: BTreeMap<String, Vec<String>>) {
        *self
            .approval_phrases
            .write()
            .unwrap_or_else(|e| e.into_inner()) = set;
    }
    fn approval_phrases_for(&self, provider: &str) -> Vec<String> {
        let set = self
            .approval_phrases
            .read()
            .unwrap_or_else(|e| e.into_inner());
        let mut phrases = set.get(provider).cloned().unwrap_or_default();
        if provider != "common" {
            phrases.extend(set.get("common").into_iter().flatten().cloned());
        }
        phrases
    }
    pub fn snapshot(&self, id: LiveSessionId) -> Option<SessionSnapshot> {
        lock(&self.state)
            .sessions
            .get(&id)
            .map(|s| s.snapshot.clone())
    }
    pub fn registered_session_count(&self) -> usize {
        lock(&self.state).sessions.len()
    }
    pub fn registered_session_ids(&self) -> Vec<LiveSessionId> {
        lock(&self.state).sessions.keys().copied().collect()
    }
    /// Usage hook reference counts include hidden probes, like Go's registry.
    pub fn usage_hook_sessions(&self) -> Vec<SessionSnapshot> {
        lock(&self.state)
            .sessions
            .values()
            .filter(|s| {
                !matches!(
                    s.snapshot.state.as_str(),
                    "completed" | "error" | "disconnected"
                )
            })
            .map(|s| s.snapshot.clone())
            .collect()
    }
    pub fn snapshots(&self) -> Vec<SessionSnapshot> {
        lock(&self.state)
            .sessions
            .values()
            .filter(|s| !s.usage_probe)
            .map(|s| s.snapshot.clone())
            .collect()
    }
    pub fn details(&self, id: LiveSessionId) -> Option<SessionDetails> {
        lock(&self.state).sessions.get(&id).map(Session::details)
    }
    /// Atomic worker view. File/adapter callbacks must run after this returns.
    pub fn session_observation_snapshot(
        &self,
        binding: SessionBinding,
    ) -> Result<SessionObservationSnapshot, SessionError> {
        let mut state = lock(&self.state);
        let s = state.session(binding)?;
        if !s.connected {
            return Err(SessionError::StaleBinding);
        }
        Ok(SessionObservationSnapshot {
            details: s.details(),
            tail: s.vt.tail_lines_with_scrollback(200),
            output_generation: s.output_generation,
            confirmed_turn: s.completion.confirmed_turn,
            turn_started_at: s.observer_turn_started_at,
            resize_debounce: s.resize_debounce,
        })
    }
    /// One-lock observation for initial delivery. This is read-only and carries
    /// no stronger approval guarantee than the fixed Go input path.
    pub fn initial_prompt_observation(
        &self,
        binding: SessionBinding,
    ) -> Result<(SessionDetails, Vec<String>), SessionError> {
        let state = lock(&self.state);
        let session = state
            .sessions
            .get(&binding.session)
            .ok_or(SessionError::NotFound(binding.session))?;
        if session.binding != binding || !session.connected {
            return Err(SessionError::StaleBinding);
        }
        Ok((session.details(), session.vt.lines()))
    }
    /// Cleanup belongs to a session incarnation, not a retired socket. Warm
    /// reattach may release the same gate; an ID reused for a new session may not.
    pub fn clear_initial_gate_scoped(&self, binding: SessionBinding) -> bool {
        let mut state = lock(&self.state);
        let Some(session) = state.sessions.get_mut(&binding.session) else {
            return false;
        };
        if session.binding.incarnation != binding.incarnation {
            return false;
        }
        session.input.clear_initial_gate();
        true
    }
    pub fn active_ids(&self) -> Vec<LiveSessionId> {
        lock(&self.state)
            .sessions
            .values()
            .filter(|s| s.connected)
            .map(|s| s.binding.session)
            .collect()
    }
    pub fn is_current(&self, binding: SessionBinding) -> bool {
        lock(&self.state)
            .sessions
            .get(&binding.session)
            .is_some_and(|s| s.binding == binding && s.connected)
    }
    pub fn auth_epoch(&self) -> AuthEpoch {
        lock(&self.state).auth_epoch
    }
    pub fn subscribe(&self) -> Box<dyn CoreEventSubscription> {
        self.events.subscribe()
    }
    fn warn(&self, operation: &str, error: &SessionError) {
        (self.options.warning)(operation, error);
    }
    async fn apply_effects(&self, effects: CoreEffects) -> Result<(), SessionError> {
        self.effects
            .apply(effects)
            .await
            .map_err(|failure| failure.error)
    }
}
impl State {
    fn session(&mut self, binding: SessionBinding) -> Result<&mut Session, SessionError> {
        let s = self
            .sessions
            .get_mut(&binding.session)
            .ok_or(SessionError::NotFound(binding.session))?;
        if s.binding != binding {
            return Err(SessionError::StaleBinding);
        }
        Ok(s)
    }
    fn authorized(&self, ui: UiBinding) -> bool {
        self.auth_epoch == ui.auth_epoch
            && self.uis.get(&ui.connection).is_some_and(|s| {
                s.binding == ui && s.authorization.as_ref().is_none_or(|auth| auth.is_valid())
            })
    }
    /// Expand broadcast effects while holding the exact state snapshot lock.
    /// Priming is unbounded like the Go baseline; do not invent a disconnect cap.
    fn route(&mut self, effects: CoreEffects) -> CoreEffects {
        let mut out = Vec::new();
        let ended: BTreeMap<_, _> = effects
            .0
            .iter()
            .filter_map(|effect| match effect {
                CoreEffect::Persist(PersistenceEffect::EndSession { binding, .. }) => {
                    Some((binding.session, *binding))
                }
                _ => None,
            })
            .collect();
        for effect in effects.0 {
            match effect {
                CoreEffect::Broadcast(message) => {
                    if message.session_id > 0
                        && self
                            .sessions
                            .get(&LiveSessionId(message.session_id))
                            .is_some_and(|s| s.usage_probe)
                    {
                        continue;
                    }
                    for ui in self.uis.values_mut() {
                        if ui.priming {
                            ui.queued.push(UiFrame::Message(Box::new(message.clone())));
                        } else {
                            out.push(CoreEffect::SendUiBestEffort {
                                binding: ui.binding,
                                message: message.clone(),
                            });
                        }
                    }
                }
                CoreEffect::BroadcastGitTurn(event) => {
                    if self
                        .sessions
                        .get(&LiveSessionId(event.session_id))
                        .is_some_and(|s| s.usage_probe)
                    {
                        continue;
                    }
                    for ui in self.uis.values_mut() {
                        if ui.priming {
                            ui.queued.push(UiFrame::GitTurn(event.clone()));
                        } else {
                            out.push(CoreEffect::SendUiGitTurn {
                                binding: ui.binding,
                                event: event.clone(),
                                best_effort: true,
                            });
                        }
                    }
                }
                CoreEffect::BroadcastSpawnCorrelation(event) => {
                    if self
                        .sessions
                        .get(&LiveSessionId(event.session_id))
                        .is_some_and(|s| s.usage_probe)
                    {
                        continue;
                    }
                    for ui in self.uis.values_mut() {
                        if ui.priming {
                            ui.queued.push(UiFrame::SpawnCorrelation(event.clone()));
                        } else {
                            out.push(CoreEffect::SendUiSpawnCorrelation {
                                binding: ui.binding,
                                event: event.clone(),
                                best_effort: true,
                            });
                        }
                    }
                }
                CoreEffect::BroadcastHeadlessProgress(event) => {
                    if self
                        .sessions
                        .get(&LiveSessionId(event.session_id))
                        .is_some_and(|s| s.usage_probe)
                    {
                        continue;
                    }
                    for ui in self.uis.values_mut() {
                        if ui.priming {
                            // One latest snapshot per session, kept at its lane position.
                            if let Some(queued) = ui.queued.iter_mut().find(|frame| {
                                matches!(frame, UiFrame::HeadlessProgress(old) if old.session_id == event.session_id)
                            }) {
                                *queued = UiFrame::HeadlessProgress(event.clone());
                            } else {
                                ui.queued.push(UiFrame::HeadlessProgress(event.clone()));
                            }
                        } else {
                            out.push(CoreEffect::SendUiHeadlessProgress {
                                binding: ui.binding,
                                event: event.clone(),
                                best_effort: true,
                            });
                        }
                    }
                }
                CoreEffect::Persist(effect) => {
                    let id = super::journal::persistence_session(&effect);
                    let binding = self
                        .sessions
                        .get(&id)
                        .map(|s| s.binding)
                        .or_else(|| ended.get(&id).copied());
                    if let Some(binding) = binding {
                        let scope = if matches!(
                            effect,
                            PersistenceEffect::EndSession { .. }
                                | PersistenceEffect::EndReasonMark { .. }
                                | PersistenceEffect::OrchestrationMeta { .. }
                                | PersistenceEffect::SessionState { .. }
                        ) {
                            PersistenceBindingScope::ExactWrapper
                        } else {
                            PersistenceBindingScope::Incarnation
                        };
                        out.push(CoreEffect::PersistBound {
                            binding,
                            scope,
                            effect,
                            order: Box::new(self.persistence_lane.reserve()),
                        });
                    } else {
                        out.push(CoreEffect::Persist(effect));
                    }
                }
                other => out.push(other),
            }
        }
        CoreEffects(out)
    }
}
impl Session {
    fn details(&self) -> SessionDetails {
        SessionDetails {
            binding: self.binding,
            last_output_at: self.last_output,
            snapshot: self.snapshot.clone(),
            db_id: self.db_id,
            git_root: self.git_root.clone(),
            transcript: self.transcript.clone(),
            approval: self.approval.snapshot(),
            prompt_visible: self.native_prompt_visible,
            workflow: self.workflow.clone(),
            subagents: self.subagents.clone(),
            done: self.done.clone(),
            connected: self.connected,
        }
    }
    fn card_meta(&self) -> SessionCardMeta {
        SessionCardMeta {
            label: self.snapshot.label.clone(),
            pinned: self.snapshot.pinned,
            color: self.snapshot.color.clone(),
            note: self.snapshot.note.clone(),
            auto_title: self.snapshot.auto_title.clone(),
        }
    }
    fn update_message(&self) -> proto::Message {
        let s = &self.snapshot;
        proto::Message {
            r#type: "session_update".into(),
            session_id: s.id.0,
            provider: s.provider.clone(),
            display_name: s.display.clone(),
            cwd: s.cwd.clone(),
            branch: s.branch.clone(),
            project_id: s.project_id.clone(),
            label: s.label.clone(),
            launch_label: s.launch_label.clone(),
            model: s.model.clone(),
            execution_mode: s.execution_mode.clone(),
            permission_mode: s.permission_mode.clone(),
            route: s.route.clone(),
            state: s.state.clone(),
            output_idle: s.activity.output_idle,
            workflow_active: s.activity.workflow_active,
            awaiting_user: s.activity.awaiting_user,
            awaiting_approval: s.activity.awaiting_approval,
            activity: Some(s.activity.clone()),
            approval_source_epoch: self.approval.epoch().0,
            last_output_at: s.last_output_at.clone(),
            started_at: s.started_at.clone(),
            parent_session_id: s.parent_session_id.0,
            handoff_from: s.handoff_from.0,
            role: s.role.clone(),
            auto: s.auto,
            depth: s.depth,
            orchestration_id: s.orchestration_id.0.clone(),
            board_path: s.board_path.clone(),
            worktree_branch: s.worktree_branch.clone(),
            board_notify_pending: s.board_notify_pending,
            relays: s.relays.iter().flatten().cloned().collect(),
            cross_session_messages: s.cross_session_messages.clone(),
            subscription_id: s.subscription_profile_id.clone(),
            subscription_name: s.subscription_profile_name.clone(),
            ..Default::default()
        }
    }
    fn short_update(&self) -> proto::Message {
        let s = &self.snapshot;
        proto::Message {
            r#type: "session_update".into(),
            session_id: s.id.0,
            provider: s.provider.clone(),
            display_name: s.display.clone(),
            cwd: s.cwd.clone(),
            branch: s.branch.clone(),
            label: s.label.clone(),
            model: s.model.clone(),
            route: s.route.clone(),
            state: s.state.clone(),
            last_output_at: s.last_output_at.clone(),
            ..Default::default()
        }
    }
    fn activity_update(&self) -> proto::Message {
        let mut m = self.short_update();
        let a = &self.snapshot.activity;
        m.output_idle = a.output_idle;
        m.workflow_active = a.workflow_active;
        m.awaiting_user = a.awaiting_user;
        m.awaiting_approval = a.awaiting_approval;
        m.activity = Some(a.clone());
        m.transcript_grew_at = self.snapshot.transcript_grew_at.clone();
        m
    }
    fn summary_update(&self, meta: bool) -> proto::Message {
        let mut m = self.short_update();
        m.first_message = self.snapshot.first_message.clone();
        m.last_message = self.snapshot.last_message.clone();
        if meta {
            m.session_meta = Some(self.wire_card_meta());
        }
        m
    }
    fn model_update(&self) -> proto::Message {
        // Go applyDetectedModel includes effort and message summaries; generic
        // registration, reattach, and activity updates deliberately omit effort.
        let mut message = self.summary_update(false);
        message.effort = self.snapshot.effort.clone();
        message
    }
    fn wire_card_meta(&self) -> proto::SessionMeta {
        let s = &self.snapshot;
        proto::SessionMeta {
            label: s.label.clone(),
            pinned: s.pinned,
            color: s.color.clone(),
            note: s.note.clone(),
            auto_title: s.auto_title.clone(),
        }
    }
    fn card_update(&self) -> proto::Message {
        let s = &self.snapshot;
        proto::Message {
            r#type: "session_update".into(),
            session_id: s.id.0,
            provider: s.provider.clone(),
            display_name: s.display.clone(),
            cwd: s.cwd.clone(),
            branch: s.branch.clone(),
            state: s.state.clone(),
            session_meta: Some(self.wire_card_meta()),
            ..Default::default()
        }
    }
    fn replay_done(&self) -> proto::Message {
        let c = self.approval.consumed();
        proto::Message {
            r#type: "reattach_replay_done".into(),
            session_id: self.binding.session.0,
            replay: true,
            replay_epoch: self.replay_epoch.0,
            approval_source_epoch: self.approval.epoch().0,
            approval_consumed: c.is_some_and(|c| !c.key.is_empty()),
            approval_candidate_key: c.map(|c| c.key.clone()).unwrap_or_default(),
            approval_candidate_shape: c.map(|c| c.shape.clone()).unwrap_or_default(),
            approval_consumed_epoch: c.map(|c| c.source_epoch.0).unwrap_or_default(),
            ..Default::default()
        }
    }
}

impl SessionCore for SessionEngine {
    fn register<'a>(
        &'a self,
        request: RegisterRequest,
        connection: WrapperConnectionId,
        now: Timestamp,
    ) -> CoreFuture<'a, Result<Registration, SessionError>> {
        Box::pin(SessionEngine::register(self, request, connection, now))
    }
    fn reattach<'a>(
        &'a self,
        request: ReattachRequest,
        connection: WrapperConnectionId,
        now: Timestamp,
    ) -> CoreFuture<'a, Result<Reattachment, SessionError>> {
        Box::pin(SessionEngine::reattach(self, request, connection, now))
    }
    fn snapshot(&self, id: LiveSessionId) -> Option<SessionSnapshot> {
        SessionEngine::snapshot(self, id)
    }
    fn snapshots(&self) -> Vec<SessionSnapshot> {
        SessionEngine::snapshots(self)
    }
    fn registered_session_ids(&self) -> Vec<LiveSessionId> {
        SessionEngine::registered_session_ids(self)
    }
    fn high_risk_approval_open(&self, session: LiveSessionId) -> bool {
        SessionEngine::high_risk_approval_open(self, session)
    }
    fn details(&self, id: LiveSessionId) -> Option<SessionDetails> {
        SessionEngine::details(self, id)
    }
    fn active_ids(&self) -> Vec<LiveSessionId> {
        SessionEngine::active_ids(self)
    }
    fn spawn_failed(
        &self,
        attempt: SpawnAttemptId,
        provider: &str,
    ) -> Result<CoreEffects, SessionError> {
        SessionEngine::spawn_failed(self, attempt, provider)
    }
    fn is_current(&self, binding: SessionBinding) -> bool {
        SessionEngine::is_current(self, binding)
    }
    fn apply_observation(
        &self,
        binding: SessionBinding,
        observation: SessionObservation,
        now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        SessionEngine::apply_observation(self, binding, observation, now)
    }
    fn observe_headless_progress(
        &self,
        binding: SessionBinding,
        progress: crate::orchestration::headless_progress::HeadlessProgress,
    ) -> Result<CoreEffects, SessionError> {
        SessionEngine::observe_headless_progress(self, binding, progress)
    }
    fn observe_output(
        &self,
        binding: SessionBinding,
        chunk: OutputChunk,
        now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        SessionEngine::observe_output(self, binding, chunk, now)
    }
    fn observe_end(
        &self,
        binding: SessionBinding,
        end: SessionEnd,
        now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        SessionEngine::observe_end(self, binding, end, now)
    }
    fn disconnected(
        &self,
        binding: SessionBinding,
        now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        SessionEngine::disconnected(self, binding, now)
    }
    fn resize(
        &self,
        ui: UiBinding,
        id: LiveSessionId,
        size: TerminalSize,
        now: Timestamp,
    ) -> (ResizeOutcome, CoreEffects) {
        SessionEngine::resize(self, ui, id, size, now)
    }
    fn reset_history(
        &self,
        id: LiveSessionId,
        now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        SessionEngine::reset_history(self, id, now)
    }
    fn dismiss(&self, id: LiveSessionId, now: Timestamp) -> Result<CoreEffects, SessionError> {
        SessionEngine::dismiss(self, id, now)
    }
    fn reset_history_from_ui(
        &self,
        ui: UiBinding,
        id: LiveSessionId,
        now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        SessionEngine::reset_history_from_ui(self, ui, id, now)
    }
    fn dismiss_from_ui(
        &self,
        ui: UiBinding,
        id: LiveSessionId,
        now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        SessionEngine::dismiss_from_ui(self, ui, id, now)
    }
    fn stop(
        &self,
        id: LiveSessionId,
        reason: StopReason,
        now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        SessionEngine::stop(self, id, reason, now)
    }
    fn mark_exit_all(&self, id: LiveSessionId) -> Result<CoreEffects, SessionError> {
        SessionEngine::mark_exit_all(self, id)
    }
    fn registered_session_count(&self) -> usize {
        SessionEngine::registered_session_count(self)
    }
    fn patch_card_meta(
        &self,
        id: LiveSessionId,
        patch: SessionCardMetaPatch,
    ) -> Result<SessionCardMetaUpdate, SessionError> {
        SessionEngine::patch_card_meta(self, id, patch)
    }
    fn update_card_meta(
        &self,
        id: LiveSessionId,
        meta: SessionCardMeta,
    ) -> Result<CoreEffects, SessionError> {
        SessionEngine::update_card_meta(self, id, meta)
    }
    fn auth_epoch(&self) -> AuthEpoch {
        SessionEngine::auth_epoch(self)
    }
    fn attach_ui(
        &self,
        ui: UiBinding,
        active: Option<LiveSessionId>,
        size: Option<TerminalSize>,
    ) -> Result<UiPriming, SessionError> {
        SessionEngine::attach_ui(self, ui, active, size)
    }
    fn attach_ui_authorized(
        &self,
        ui: UiBinding,
        active: Option<LiveSessionId>,
        size: Option<TerminalSize>,
        authorization: Arc<dyn UiAuthorization>,
    ) -> Result<UiPriming, SessionError> {
        SessionEngine::attach_ui_authorized(self, ui, active, size, authorization)
    }
    fn finish_ui_priming(&self, ui: UiBinding) -> Result<CoreEffects, SessionError> {
        SessionEngine::finish_ui_priming(self, ui)
    }
    fn broadcast_ui(&self, message: proto::Message) -> CoreEffects {
        SessionEngine::broadcast_ui(self, message)
    }
    fn broadcast_git_turn(&self, event: GitTurnNotification) -> CoreEffects {
        SessionEngine::broadcast_git_turn(self, event)
    }
    fn authorize_ui_work(&self, ui: UiBinding) -> Result<Box<dyn AcceptedUiWork>, SessionError> {
        SessionEngine::authorize_ui_work(self, ui)
    }
    fn drain_ui_work(&self, ui: UiBinding) -> CoreFuture<'_, ()> {
        SessionEngine::drain_ui_work(self, ui)
    }
    fn claim_ui_session(
        &self,
        ui: UiBinding,
        id: LiveSessionId,
        size: Option<TerminalSize>,
        now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        SessionEngine::claim_ui_session(self, ui, id, size, now)
    }
    fn consume_approval(
        &self,
        ui: UiBinding,
        message: proto::Message,
        now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        SessionEngine::consume_approval(self, ui, message, now)
    }
    fn resync_approval(
        &self,
        ui: UiBinding,
        id: LiveSessionId,
        now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        SessionEngine::resync_approval(self, ui, id, now)
    }
    fn detach_ui(&self, ui: UiBinding) -> CoreEffects {
        SessionEngine::detach_ui(self, ui)
    }
    fn invalidate_all_ui(&self) -> CoreEffects {
        SessionEngine::invalidate_all_ui(self)
    }
    fn subscribe(&self) -> Box<dyn CoreEventSubscription> {
        SessionEngine::subscribe(self)
    }
}
