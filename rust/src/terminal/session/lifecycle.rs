use super::*;
use crate::orchestration::handoff::RecordKey;
/// The `registered` ACK's Rust-only `data`: the headless run ID the Hub issued
/// and, only for a spawn a person confirmed with API key billing, that
/// selection (no recipe). Empty when there is neither.
fn registration_data(
    progress: Option<&crate::orchestration::headless_progress::HeadlessProgress>,
    billing: Option<&crate::config::headless_billing::ResolvedBilling>,
) -> Vec<u8> {
    let mut data = serde_json::Map::new();
    if let Some(progress) = progress {
        data.insert("headless_run_id".into(), progress.run_id.clone().into());
    }
    if let Some(billing) = billing.filter(|billing| billing.is_api()) {
        data.insert(
            "headless_billing".into(),
            serde_json::json!({
                "mode": billing.mode,
                "profile_id": billing.profile_id,
                "revision": billing.revision,
                "max_budget_usd": billing.max_budget_usd,
            }),
        );
    }
    if data.is_empty() {
        return Vec::new();
    }
    serde_json::to_vec(&data).expect("fixed headless registration JSON")
}
impl Session {
    fn spawn_correlation(&self, hub_instance: &str) -> Option<SpawnCorrelationNotification> {
        if self.snapshot.client_request_id.is_empty() || self.usage_probe {
            return None;
        }
        Some(SpawnCorrelationNotification {
            hub_instance: hub_instance.into(),
            session_id: self.binding.session.0,
            started_at: self.snapshot.started_at.clone(),
            client_request_id: self.snapshot.client_request_id.clone(),
            ..Default::default()
        })
    }

    /// Go finalizeWorkflowOnSessionEnd publishes the timeout frame while
    /// deliberately consuming completion without sending a completion push.
    fn finalize_workflow(&mut self, effects: &mut CoreEffects) {
        let Some(progress) = self.workflow.as_mut().filter(|progress| {
            !progress.settled
                || progress.running != 0
                || progress.pending != 0
                || progress.waiting_dynamic != 0
        }) else {
            return;
        };
        progress.running = 0;
        progress.pending = 0;
        progress.waiting_dynamic = 0;
        if !progress.settled {
            progress.settled = true;
            progress.settled_by = "timeout".into();
        }
        effects.0.push(CoreEffect::Broadcast(proto::Message {
            r#type: "workflow_progress".into(),
            session_id: self.binding.session.0,
            workflow_progress: Some(progress.clone()),
            ..Default::default()
        }));
    }
}
/// The recorded launch of a terminal AI only a person starts, taken back when
/// the registration that wrote it does not go through.
pub(super) struct LaunchRow {
    pub(super) index: Arc<dyn SessionRecordIndex>,
    pub(super) day: String,
    pub(super) number: i64,
    pub(super) kept: bool,
}
impl Drop for LaunchRow {
    fn drop(&mut self) {
        if !self.kept {
            let _ = self.index.end_launch(&self.day, self.number);
        }
    }
}
impl SessionEngine {
    pub async fn register(
        &self,
        request: RegisterRequest,
        connection: WrapperConnectionId,
        now: Timestamp,
    ) -> Result<Registration, SessionError> {
        // A provider reached over ACP is never a terminal session (it has its
        // own `/api/acp` route), so it cannot register one.
        if crate::profile::declared::is_acp(&request.message.provider) {
            return Err(SessionError::InvalidRequest(
                crate::profile::declared::ACP_HUMAN_ONLY.into(),
            ));
        }
        // A terminal provider declared `human_only` starts only from the
        // signed-in dashboard, whose start issues the one-use proof for that
        // provider. A terminal that runs `many-ai-cli wrap` directly has none.
        if request.spawn_proof.is_none()
            && crate::profile::declared::is_human_only_terminal(&request.message.provider)
        {
            return Err(SessionError::InvalidRequest(
                crate::profile::declared::HUMAN_ONLY_DASHBOARD.into(),
            ));
        }
        // Like Go registration, resolve the initial branch before publishing the
        // card, without holding the session-state or admission locks.
        let branch = (self.options.branch_lookup)(request.message.cwd.clone()).await;
        let _registration = self.registration.lock().await;
        let persistence_order = { lock(&self.state).persistence_lane.reserve() };
        persistence_order.wait_ordered().await;
        let m = request.message;
        // Native startup ownership matches the actual owned PID; ordinary
        // manual registrations retain Go's signed wire PID compatibility.
        let startup_pid = if request.spawn_proof.is_some() {
            Some(
                u32::try_from(m.pid)
                    .ok()
                    .filter(|pid| *pid != 0)
                    .ok_or_else(|| {
                        SessionError::InvalidRequest("invalid startup process identity".into())
                    })?,
            )
        } else {
            None
        };
        let started = timestamp(now)?;
        // The number is the day's running count, and the handoff records are
        // named by that day and number (#44).
        let day = crate::orchestration::handoff::record_day(&started).unwrap_or_default();
        let floor = self.numbering_floor(&day)?;
        let proof_hash = request
            .spawn_proof
            .as_deref()
            .map(crate::approval::identity::digest);
        let (next_id, next_incarnation) = {
            let mut state = lock(&self.state);
            state.enter_numbering_day(&day, floor);
            // Allocation failure must neither consume a one-use proof nor leave
            // a newly acquired provider-spawn lease behind.
            let next_id = state
                .next_free_number()
                .ok_or_else(|| SessionError::InvalidRequest("session identity exhausted".into()))?
                .0;
            let next_incarnation = state.next_incarnation.checked_add(1).ok_or_else(|| {
                SessionError::InvalidRequest("session incarnation exhausted".into())
            })?;
            if let Some(hash) = &proof_hash
                && state
                    .spawn_proofs
                    .get(hash)
                    .is_none_or(|pending| pending.lease.provider != m.provider)
            {
                return Err(SessionError::InvalidRequest(
                    "invalid registration proof".into(),
                ));
            }
            (next_id, next_incarnation)
        };
        self.save_number(&day, next_id)?;
        // A terminal AI only a person starts: keep the launch where a wrapper
        // that comes back after a Hub restart can be matched to it (whether or
        // not handoff recording is on).
        let mut launch_row = None;
        if request.spawn_proof.is_some()
            && crate::profile::declared::is_human_only_terminal(&m.provider)
            && let Some(index) = &self.options.record_index
        {
            index.save_launch(&day, next_id, &m.provider).map_err(|_| {
                SessionError::Storage(StorageError {
                    kind: StorageErrorKind::Write,
                    detail: "could not record the launch".into(),
                })
            })?;
            // Removed again unless the registration goes through.
            launch_row = Some(LaunchRow {
                index: index.clone(),
                day: day.clone(),
                number: next_id,
                kept: false,
            });
        }
        let (binding, size, lease, metadata) = {
            let mut state = lock(&self.state);
            let pending = if let Some(hash) = proof_hash {
                // Cancellation can revoke the proof while the counter is being saved.
                state.spawn_proofs.remove(&hash).ok_or_else(|| {
                    SessionError::InvalidRequest("invalid registration proof".into())
                })?
            } else {
                PendingSpawn {
                    lease: state
                        .admission
                        .begin_provider_spawn(&m.provider)
                        .map_err(|_| SessionError::ProviderUpdating(m.provider.clone()))?,
                    metadata: SpawnRegistrationMetadata::default(),
                }
            };
            state.next_id = next_id;
            state.next_incarnation = next_incarnation;
            let size = if usable(state.last_ui_size) {
                state.last_ui_size
            } else if usable(TerminalSize {
                cols: m.cols,
                rows: m.rows,
            }) {
                TerminalSize {
                    cols: m.cols,
                    rows: m.rows,
                }
            } else {
                TerminalSize {
                    cols: 200,
                    rows: 50,
                }
            };
            (
                SessionBinding {
                    session: LiveSessionId(state.next_id),
                    incarnation: SessionIncarnation(state.next_incarnation),
                    wrapper: connection,
                },
                size,
                pending.lease,
                pending.metadata,
            )
        };
        let mut session =
            match self.initialize(binding, &m, &branch, size, &started, now, false, &metadata) {
                Ok(session) => session,
                Err(error) => {
                    lock(&self.state).admission.end_provider_spawn(&lease);
                    return Err(error);
                }
            };
        session.snapshot.record_key = RecordKey::dated(&day, binding.session.0)
            .map(|key| key.to_string())
            .unwrap_or_default();
        let snapshot = session.snapshot.clone();
        let registered = proto::Message {
            r#type: "registered".into(),
            session_id: binding.session.0,
            cols: size.cols,
            rows: size.rows,
            started_at: started,
            log_path: snapshot.log_path.clone(),
            jsonl_path: snapshot.jsonl_path.clone(),
            token_statusbar: self.options.token_statusbar || m.usage_probe,
            orchestration_id: metadata.orchestration.0.clone(),
            auto: metadata.auto,
            board_path: metadata.board_path.clone(),
            // The wrapper may only report progress for the run the Hub issued,
            // and may only use API key billing a person confirmed for this
            // spawn attempt (Issue #14). A manual `wrap` has neither.
            data: registration_data(
                snapshot.headless_progress.as_ref(),
                metadata.headless_billing.as_ref(),
            ),
            ..Default::default()
        };
        let mut effects = CoreEffects::default();
        let mut announce = session.update_message();
        announce.shell = m.shell.clone();
        announce.log_path = snapshot.log_path.clone();
        announce.jsonl_path = snapshot.jsonl_path.clone();
        effects.0.push(CoreEffect::Broadcast(announce));
        if let Some(progress) = &session.snapshot.headless_progress {
            effects.0.push(CoreEffect::BroadcastHeadlessProgress(
                HeadlessProgressNotification::new(binding.session.0, progress.clone()),
            ));
        }
        if let Some(event) = session.spawn_correlation(&self.options.hub_instance) {
            effects.0.push(CoreEffect::BroadcastSpawnCorrelation(event));
        }
        if !session.usage_probe {
            effects.0.push(history(binding.session,now,"session_start",object(serde_json::json!({"provider":m.provider,"cwd":m.cwd,"branch":session.snapshot.branch,"label":m.label,"model":m.model,"shell":m.shell,"pid":m.pid,"parent_session_id":metadata.parent.0,"role":metadata.role,"auto":metadata.auto,"orchestration_id":metadata.orchestration.0,"board_path":metadata.board_path,"subscription_profile_id":session.snapshot.subscription_profile_id})))?);
        }
        effects.0.push(CoreEffect::Notify(CoreEvent::Registered {
            binding,
            resumed: false,
        }));
        session.replay_epoch = ReplayEpoch(1);
        let mut state = lock(&self.state);
        if let Err(error) = state.admission.register_spawn(
            &lease,
            binding.session,
            session.snapshot.parent_session_id,
        ) {
            state.admission.end_provider_spawn(&lease);
            drop(state);
            self.journal.close_writer(binding.session);
            return Err(SessionError::InvalidRequest(format!(
                "registration reservation failed: {error:?}"
            )));
        }
        if let Some(row) = launch_row.as_mut() {
            row.kept = true;
        }
        state.sessions.insert(binding.session, session);
        let effects = state.route(effects);
        Ok(Registration {
            startup_receipt: startup_pid.map(|pid| {
                crate::process::wrapper_startup::SpawnRegistrationReceipt::proof_bound(
                    lease.id, binding, pid,
                )
            }),
            startup_metadata: metadata,
            binding,
            snapshot,
            registered,
            after_registered: effects,
        })
    }
    /// Optional journal/SQLite failures are observable warnings, not launch
    /// failures. This explicit initialization boundary performs all registration
    /// I/O outside State, before a wrapper ACK or any session publication.
    #[allow(clippy::too_many_arguments)]
    fn initialize(
        &self,
        binding: SessionBinding,
        m: &proto::Message,
        branch: &str,
        size: TerminalSize,
        started_text: &str,
        started: Timestamp,
        append: bool,
        metadata: &SpawnRegistrationMetadata,
    ) -> Result<Session, SessionError> {
        let paths =
            self.journal
                .paths_for_timestamp(binding.session, &m.provider, &m.cwd, started_text)?;
        // Fixed Go resolves the wrapper's actual profile ID and current display
        // name before initial or reattach publication. Missing profiles retain
        // their validated ID; invalid IDs never reach storage or the UI.
        let subscription_id = crate::config::normalize_subscription_id(&m.subscription_id);
        let (subscription_id, subscription_name) =
            if crate::config::validate_subscription_id(&subscription_id).is_ok() {
                let name = (self.options.subscription_name)(&m.provider, &subscription_id);
                (subscription_id, name)
            } else {
                (String::new(), String::new())
            };
        // The profile moved the provider's data folder for this session; its
        // history is read from there (the variable and folder, never a credential).
        let (profile_env, profile_dir) = if subscription_id.is_empty() {
            (String::new(), String::new())
        } else {
            (self.options.subscription_dir)(&m.provider, &subscription_id).unwrap_or_default()
        };
        // The conversation id the wrapper launched with (Claude's
        // `--session-id`) is the row's first one, kept only in a shape a later
        // resume argument can carry. Providers that name none get theirs from
        // the transcript file (see the transcript observation).
        // A start that continues a stopped session opens that conversation
        // again; when the wrapper names none (Claude's `--resume`, Codex), the
        // row starts with it.
        let launched_conversation = [
            m.agent_session_id.trim(),
            metadata.resumed_conversation.trim(),
        ]
        .into_iter()
        .find(|id| crate::core_provider_session::conversation_id_shape(id))
        .unwrap_or_default()
        .to_owned();
        let start = SessionStart {
            live_session_id: binding.session,
            provider: m.provider.clone(),
            display: m.display_name.clone(),
            cwd: m.cwd.clone(),
            // Go attachStore writes this before optional history delivery, even
            // when session logging is disabled (the default).
            branch: branch.to_owned(),
            label: m.label.clone(),
            model: m.model.clone(),
            route: m.route.trim().into(),
            shell: m.shell.clone(),
            state: if append { "running" } else { "standby" }.into(),
            started_at: started_text.into(),
            log_path: paths.raw.to_string_lossy().into_owned(),
            jsonl_path: paths.jsonl.to_string_lossy().into_owned(),
            subscription_id: subscription_id.clone(),
            parent_session_id: metadata.parent,
            role: metadata.role.clone(),
            auto: metadata.auto,
            depth: metadata.depth,
            orchestration_id: metadata.orchestration.clone(),
            board_path: metadata.board_path.clone(),
            worktree_branch: metadata.worktree_branch.clone(),
            agent_session_id: launched_conversation.clone(),
            launch_spec: metadata.launch_spec.clone(),
            resumed_from: metadata.resumed_from,
        };
        let (paths, db_id, card) = self.journal.attach_session(
            binding,
            start,
            SessionCardMeta {
                label: m.label.clone(),
                ..Default::default()
            },
            started_text,
            append,
            !m.usage_probe,
        )?;
        // A headless run starts with an empty progress owned by this
        // incarnation. Numbers stay unknown until the wrapper reports them.
        let headless_progress = (m.execution_mode == "headless").then(|| {
            crate::orchestration::headless_progress::HeadlessProgress::new(
                format!("{}:{}", binding.session.0, binding.incarnation.0),
                started
                    .unix_seconds()
                    .saturating_mul(1000)
                    .saturating_add(i64::from(started.subsec_nanos() / 1_000_000)),
            )
        });
        let snapshot = SessionSnapshot {
            id: binding.session,
            provider: m.provider.clone(),
            provider_revision: m.provider_revision.clone(),
            display: m.display_name.clone(),
            cwd: m.cwd.clone(),
            branch: branch.to_owned(),
            label: card.label,
            launch_label: m.label.clone(),
            pinned: card.pinned,
            color: card.color,
            note: card.note,
            auto_title: card.auto_title,
            model: m.model.clone(),
            effort: m.effort.clone(),
            execution_mode: m.execution_mode.clone(),
            headless_progress,
            permission_mode: m.permission_mode.clone(),
            route: m.route.trim().into(),
            shell: m.shell.clone(),
            activity: proto::SessionActivity {
                output_idle: true,
                ..Default::default()
            },
            state: if append { "running" } else { "standby" }.into(),
            started_at: started_text.into(),
            client_request_id: metadata.client_request_id.clone(),
            subscription_profile_id: subscription_id,
            subscription_profile_name: subscription_name,
            log_path: paths.raw.to_string_lossy().into_owned(),
            jsonl_path: paths.jsonl.to_string_lossy().into_owned(),
            parent_session_id: metadata.parent,
            handoff_from: metadata.handoff_from,
            role: metadata.role.clone(),
            auto: metadata.auto,
            depth: metadata.depth,
            orchestration_id: metadata.orchestration.clone(),
            board_path: metadata.board_path.clone(),
            worktree_branch: metadata.worktree_branch.clone(),
            normal_worktree: metadata.normal_worktree.clone(),
            worktree_cleanup: metadata.worktree_cleanup.clone(),
            ..Default::default()
        };
        let mut input = InputState::default();
        if metadata.needs_initial_gate() {
            input.set_initial_gate(started);
        }
        Ok(Session {
            binding,
            snapshot,
            connected: true,
            pid: m.pid,
            db_id,
            git_root: None,
            branch_refresh: branch::RefreshState::default(),
            transcript: TranscriptSessionIdentity {
                provider: m.provider.clone(),
                cwd: m.cwd.clone(),
                started_at: started_text.into(),
                home_dir: m.home_dir.clone(),
                codex_home: m.codex_home.clone(),
                claude_dir: m.claude_dir.clone(),
                grok_home: m.grok_home.clone(),
                // A CLI that names no conversation is read by the one this
                // session continues.
                agent_session_id: if m.agent_session_id.is_empty()
                    && crate::application::agent_history::ResumeSource::of(&m.provider).is_some()
                {
                    launched_conversation.clone()
                } else {
                    m.agent_session_id.clone()
                },
                profile_env,
                profile_dir,
                ..Default::default()
            },
            saved_conversation_id: launched_conversation,
            transcript_offset: 0,
            approval: ApprovalState::new(binding.session, m.provider.clone()),
            marker_source: TranscriptSource::default(),
            marker_suppression: MarkerSuppressionState::default(),
            approval_reservation: None,
            workflow: None,
            subagents: None,
            observer_turn_started_at: started,
            cross_message_screen_signature: String::new(),
            done: None,
            completion: Default::default(),
            replay: ReplayBuffer::default(),
            replay_epoch: ReplayEpoch(1),
            pty_bytes_seen: 0,
            vt: VtBuffer::new(size.cols.max(0) as usize, size.rows.max(0) as usize),
            size,
            resize_debounce: None,
            controlling_ui: None,
            input,
            input_lane: Arc::new(lane::InputLane::default()),
            iris_ack: None,
            iris_invalidated: None,
            awaiting_submit_enter: false,
            last_output: None,
            subagent_activity_at: None,
            subagent_activity_observed_at: None,
            live_transcript_grew_at: None,
            transcript_grew_sent_at: None,
            transcript_grew_pending: false,
            output_generation: 0,
            usage_probe: m.usage_probe,
            subscription_login: m.subscription_login,
            native_scan_pending: false,
            native_prompt_visible: false,
            pending_shell: None,
            usage: None,
            model_revision: 0,
            initial_model_scan_bytes: 0,
            initial_model_scan_done: false,
            ended: None,
        })
    }
    pub async fn reattach(
        &self,
        request: ReattachRequest,
        connection: WrapperConnectionId,
        now: Timestamp,
    ) -> Result<Reattachment, SessionError> {
        // A headless wrapper never reconnects; its progress belongs to the run
        // the Hub issued at registration, so a reattach cannot resume it.
        if request.message.execution_mode == "headless"
            || lock(&self.state)
                .sessions
                .get(&LiveSessionId(request.message.session_id))
                .is_some_and(|session| session.snapshot.execution_mode == "headless")
        {
            return Err(SessionError::InvalidRequest(
                "headless runs cannot be reattached".into(),
            ));
        }
        // An ACP provider is never a terminal session, so it cannot come back
        // as one either.
        if crate::profile::declared::is_acp(&request.message.provider) {
            return Err(SessionError::InvalidRequest(
                crate::profile::declared::ACP_HUMAN_ONLY.into(),
            ));
        }
        // Reject already-revoked immutable labels before waiting for registration
        // or ordered persistence. Terminal/skipped relays may supply no metadata.
        if lock(&self.state)
            .revoked_relay_children
            .contains(&request.message.label)
        {
            return Err(SessionError::InvalidRequest("session dismissed".into()));
        }
        let branch = (self.options.branch_lookup)(request.message.cwd.clone()).await;
        let _registration = self.registration.lock().await;
        let persistence_order = { lock(&self.state).persistence_lane.reserve() };
        persistence_order.wait_ordered().await;
        let m = request.message;
        let requested = LiveSessionId(m.session_id);
        if m.session_id <= 0 {
            return Err(SessionError::InvalidRequest("invalid session_id".into()));
        }
        // The day this launch was numbered on. A dismissal stops only the
        // launch it was made for, not the same number given out on a later
        // day (#44).
        let today = timestamp(now)
            .ok()
            .and_then(|text| crate::orchestration::handoff::record_day(&text))
            .unwrap_or_default();
        let started_day =
            crate::orchestration::handoff::record_day(&m.started_at).unwrap_or(today.clone());
        if lock(&self.state).dismissed_for(requested, &started_day) {
            return Err(SessionError::InvalidRequest("session dismissed".into()));
        }
        // A reattach carries no one-use proof, so for a terminal provider
        // declared `human_only` it is accepted only for a launch this Hub
        // already knows: the live session of that number and provider (a
        // dropped socket), or a recorded launch of it (the Hub restarted). An
        // invented number would otherwise register a `human_only` session
        // without the dashboard's start.
        if crate::profile::declared::is_human_only_terminal(&m.provider) {
            // The live session counts only when its wrapper is gone, or when
            // this is that same process coming back: a second wrapper claiming
            // the number of a connected session is not a reconnection.
            let live = lock(&self.state)
                .sessions
                .get(&requested)
                .is_some_and(|session| {
                    session.snapshot.provider == m.provider
                        && (!session.connected
                            || (m.pid > 0 && session.pid == m.pid && session.snapshot.cwd == m.cwd))
                });
            let recorded = live
                || self.options.record_index.as_ref().is_some_and(|index| {
                    index.launch_recorded(&started_day, requested.0, &m.provider)
                });
            if !recorded {
                return Err(SessionError::InvalidRequest(
                    crate::profile::declared::HUMAN_ONLY_DASHBOARD.into(),
                ));
            }
        }
        // Go's base64 decoder ignores CR/LF only.
        let encoded: Vec<u8> = m
            .replay_b64
            .bytes()
            .filter(|b| !matches!(b, b'\r' | b'\n'))
            .collect();
        let mut replay = STANDARD
            .decode(encoded)
            .map_err(|_| SessionError::InvalidRequest("invalid replay_b64".into()))?;
        if replay.len() > replay::REPLAY_LIMIT {
            replay.drain(..replay.len() - replay::REPLAY_LIMIT);
        }
        // Validate the Hub clock before acquiring a lease or rebinding the
        // journal. A valid wrapper timestamp does not validate this later clock
        // used by cold replay and the reattach history event.
        let reattached_at = timestamp(now)?;
        let (started, started_text) = match proto::time::parse_rfc3339(&m.started_at) {
            Ok(t) => (t, m.started_at.clone()),
            Err(_) => (now, reattached_at.clone()),
        };
        let floor = self.numbering_floor(&today)?;
        // A launch an earlier version recorded under the bare number keeps
        // writing there, so upgrading the Hub does not cut its handoff (#44).
        let legacy = self.options.record_index.as_ref().is_some_and(|index| {
            index.continues_legacy_launch(m.session_id, &started_text, &m.provider, &m.cwd)
        });
        let (binding, lease, record_key, number_to_save) = {
            let mut state = lock(&self.state);
            if state.dismissed_for(requested, &started_day) {
                return Err(SessionError::InvalidRequest("session dismissed".into()));
            }
            state.enter_numbering_day(&today, floor);
            let collision = state.sessions.get(&requested).is_some_and(|s| {
                s.connected
                    && !(m.pid > 0
                        && s.pid == m.pid
                        && s.snapshot.provider == m.provider
                        && s.snapshot.cwd == m.cwd)
            });
            // A session only a person starts is never renumbered into a second
            // copy: that would mint one without the dashboard's start.
            if collision && crate::profile::declared::is_human_only_terminal(&m.provider) {
                return Err(SessionError::InvalidRequest(
                    crate::profile::declared::HUMAN_ONLY_DASHBOARD.into(),
                ));
            }
            let (id, record_key) = if collision {
                // Renumbered: a new launch of today, with records of its own.
                let id = state.next_free_number().ok_or_else(|| {
                    SessionError::InvalidRequest("session identity exhausted".into())
                })?;
                (id, RecordKey::dated(&today, id.0))
            } else if legacy {
                (requested, Some(RecordKey::legacy(requested.0)))
            } else {
                // Only a number of today moves today's count; one from an
                // earlier day is skipped while it is in use, not counted past.
                (requested, RecordKey::dated(&started_day, requested.0))
            };
            let record_key = state
                .sessions
                .get(&id)
                .map(|old| old.snapshot.record_key.clone())
                .filter(|key| !key.is_empty())
                .or_else(|| record_key.map(|key| key.to_string()))
                .unwrap_or_default();
            let incarnation = if let Some(s) = state.sessions.get(&id) {
                s.binding.incarnation
            } else {
                state.next_incarnation =
                    state.next_incarnation.checked_add(1).ok_or_else(|| {
                        SessionError::InvalidRequest("session incarnation exhausted".into())
                    })?;
                SessionIncarnation(state.next_incarnation)
            };
            let lease = state
                .admission
                .begin_provider_spawn(&m.provider)
                .map_err(|_| SessionError::ProviderUpdating(m.provider.clone()))?;
            (
                SessionBinding {
                    session: id,
                    incarnation,
                    wrapper: connection,
                },
                lease,
                record_key,
                (collision || (!legacy && started_day == today)).then_some(state.next_id.max(id.0)),
            )
        };
        let saved = (|| {
            // Record both claims when an older cold wrapper collides and is
            // renumbered today. The original date can be revisited later.
            if !legacy && started_day != today {
                let floor = self.numbering_floor(&started_day)?;
                if requested.0 > floor.unwrap_or(0) {
                    self.save_number(&started_day, requested.0)?;
                }
            }
            if let Some(number) = number_to_save {
                self.save_number(&today, number)?;
                lock(&self.state).next_id = number;
            }
            Ok(())
        })();
        if let Err(error) = saved {
            lock(&self.state).admission.end_provider_spawn(&lease);
            return Err(error);
        }
        let size = TerminalSize {
            cols: m.cols,
            rows: m.rows,
        };
        // Preserve server-owned warm metadata before the storage upsert. Cold
        // metadata is supplied only by the relay identity resolver, not JSON.
        let metadata = {
            let state = lock(&self.state);
            state
                .sessions
                .get(&binding.session)
                .map(|old| SpawnRegistrationMetadata {
                    client_request_id: old.snapshot.client_request_id.clone(),
                    parent: old.snapshot.parent_session_id,
                    role: old.snapshot.role.clone(),
                    auto: old.snapshot.auto,
                    depth: old.snapshot.depth,
                    orchestration: old.snapshot.orchestration_id.clone(),
                    board_path: old.snapshot.board_path.clone(),
                    worktree_branch: old.snapshot.worktree_branch.clone(),
                    normal_worktree: old.snapshot.normal_worktree.clone(),
                    worktree_cleanup: old.snapshot.worktree_cleanup.clone(),
                    ..Default::default()
                })
                .or(request.restored_metadata)
                .unwrap_or_default()
        };
        {
            let mut state = lock(&self.state);
            if state.revoked_relay_children.contains(&m.label) {
                state.admission.end_provider_spawn(&lease);
                return Err(SessionError::InvalidRequest("session dismissed".into()));
            }
        }
        let initialized = self.initialize(
            binding,
            &m,
            &branch,
            size,
            &started_text,
            started,
            true,
            &metadata,
        );
        let mut session = match initialized {
            Ok(s) => s,
            Err(e) => {
                lock(&self.state).admission.end_provider_spawn(&lease);
                return Err(e);
            }
        };
        session.snapshot.record_key = record_key;
        let mut state = lock(&self.state);
        if state.dismissed_for(requested, &started_day)
            || state.revoked_relay_children.contains(&m.label)
        {
            state.admission.end_provider_spawn(&lease);
            drop(state);
            self.journal.close_writer(binding.session);
            return Err(SessionError::InvalidRequest("session dismissed".into()));
        }
        // The private pending lease blocks provider updates and cannot be
        // consumed elsewhere. Still handle admission errors before taking the
        // retained session; everything after this point is infallible.
        let parent = state
            .sessions
            .get(&binding.session)
            .map_or(session.snapshot.parent_session_id, |old| {
                old.snapshot.parent_session_id
            });
        if let Err(error) = state
            .admission
            .register_spawn(&lease, binding.session, parent)
        {
            state.admission.end_provider_spawn(&lease);
            return Err(SessionError::InvalidRequest(format!(
                "reattach reservation failed: {error:?}"
            )));
        }
        let mut effects = CoreEffects::default();
        let mut gap = replay.clone();
        if let Some(mut old) = state.sessions.remove(&binding.session) {
            gap = reattach_gap(&replay, m.pty_bytes, old.pty_bytes_seen).to_vec();
            old.input.disconnected(old.binding.wrapper, false);
            if old.connected {
                effects.0.push(CoreEffect::CloseWrapper {
                    binding: old.binding,
                });
            }
            old.replay.append(&gap);
            session.replay = old.replay;
            session.pty_bytes_seen = if m.pty_bytes > 0 {
                m.pty_bytes
            } else {
                old.pty_bytes_seen.saturating_add(gap.len() as i64)
            };
            session.replay_epoch = replay::next_replay_epoch(old.replay_epoch);
            if old.size == size {
                session.vt = old.vt;
                session.vt.write(&gap);
            } else {
                if old.vt.alt_screen() {
                    session.vt.write(replay::ALT_SCREEN_ENTER);
                }
                session.vt.write(&replay);
            }
            session.approval = old.approval;
            session.iris_invalidated = old.iris_invalidated;
            session.marker_source = old.marker_source;
            session.marker_suppression = old.marker_suppression;
            session.input = old.input;
            session.input_lane = old.input_lane;
            session.awaiting_submit_enter = old.awaiting_submit_enter;
            session.transcript.native_log_path = old.transcript.native_log_path;
            session.transcript_offset = old.transcript_offset;
            session.git_root = old.git_root;
            session.branch_refresh = old.branch_refresh;
            session.workflow = old.workflow;
            session.subagents = old.subagents;
            session.observer_turn_started_at = old.observer_turn_started_at;
            session.cross_message_screen_signature = old.cross_message_screen_signature;
            session.done = old.done;
            session.completion = old.completion;
            session.last_output = old.last_output;
            // A socket replacement is not a new turn: keep the "no response" clock whole.
            session.subagent_activity_at = old.subagent_activity_at;
            session.subagent_activity_observed_at = old.subagent_activity_observed_at;
            session.live_transcript_grew_at = old.live_transcript_grew_at;
            session.transcript_grew_sent_at = old.transcript_grew_sent_at;
            session.transcript_grew_pending = old.transcript_grew_pending;
            preserve_warm_conversation(&mut session.snapshot, &old.snapshot);
            session.snapshot.effort = old.snapshot.effort;
            session.snapshot.execution_mode = old.snapshot.execution_mode;
            session.snapshot.permission_mode = old.snapshot.permission_mode;
            if !old.snapshot.provider_revision.is_empty() {
                session.snapshot.provider_revision = old.snapshot.provider_revision;
            }
        } else {
            session.replay.append(&replay);
            session.pty_bytes_seen = replay.len() as i64;
            session.vt.write(&replay);
            session.snapshot.activity.output_idle = replay.is_empty();
            session.snapshot.activity.workflow_active = !replay.is_empty();
            if !replay.is_empty() {
                session.last_output = Some(now);
                session.snapshot.last_output_at = reattached_at.clone();
            }
        }
        // The resend flush starts right after `reattach_ack`, before the CLI
        // has to draw anything: a prompt shown while away must already count.
        let phrases = self.approval_phrases_for(&session.snapshot.provider);
        session.rescan_native_prompt(&phrases, now);
        // Go reattach restarts the two-second timer while retaining warm
        // project/stats latches, including a same-ID replacement's saved state.
        session.branch_refresh.checked_at = Some(now);
        session
            .input
            .observe_high_watermark(InputSeq(m.input_seq_high_watermark));
        let snapshot = session.snapshot.clone();
        let reattached = proto::Message {
            r#type: "reattach_ack".into(),
            session_id: binding.session.0,
            ..Default::default()
        };
        let mut announce = session.update_message();
        announce.shell = m.shell.clone();
        announce.log_path = snapshot.log_path.clone();
        announce.jsonl_path = snapshot.jsonl_path.clone();
        effects.0.push(CoreEffect::Broadcast(announce));
        if let Some(event) = session.spawn_correlation(&self.options.hub_instance) {
            effects.0.push(CoreEffect::BroadcastSpawnCorrelation(event));
        }
        if !gap.is_empty() {
            effects.0.push(CoreEffect::Broadcast(proto::Message {
                r#type: "pty_data".into(),
                session_id: binding.session.0,
                data: gap,
                replay: true,
                replay_epoch: session.replay_epoch.0,
                approval_source_epoch: session.approval.epoch().0,
                ..Default::default()
            }));
        }
        effects.0.push(CoreEffect::Broadcast(session.replay_done()));
        if !m.usage_probe {
            effects.0.push(history_at(binding.session,reattached_at,"session_reattach",object(serde_json::json!({"old_session_id":requested.0,"provider":m.provider,"cwd":m.cwd,"branch":session.snapshot.branch,"label":m.label,"model":m.model,"shell":m.shell,"pid":m.pid,"renumbered":binding.session!=requested}))));
        }
        effects.0.push(CoreEffect::Notify(CoreEvent::Registered {
            binding,
            resumed: binding.session == requested,
        }));
        state.sessions.insert(binding.session, session);
        effects
            .0
            .push(CoreEffect::Notify(CoreEvent::Reattached(binding)));
        Ok(Reattachment {
            binding,
            snapshot,
            reattached,
            after_reattached: state.route(effects),
        })
    }
    pub fn observe_end(
        &self,
        binding: SessionBinding,
        end: SessionEnd,
        now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        let mut state = lock(&self.state);
        let s = state.session(binding)?;
        if s.ended.is_some() {
            return Ok(CoreEffects::default());
        }
        let code = end.exit_code;
        let mut body = object(serde_json::json!({"state":end.declared_state,"exit_code":code}));
        if !end.reason.is_empty() {
            body.insert("reason".into(), end.reason.clone().into());
        }
        let mut effects = CoreEffects(vec![history(binding.session, now, "session_end", body)?]);
        if matches!(end.declared_state.as_str(), "completed" | "error") {
            s.snapshot.state = end.declared_state.clone();
            if !end.reason.is_empty() {
                s.snapshot.end_reason = end.reason.clone();
            }
        }
        s.finalize_headless(false, Some(&end), &mut effects);
        s.ended = Some(end.clone());
        s.finalize_workflow(&mut effects);
        effects
            .0
            .push(CoreEffect::Notify(CoreEvent::Ended { binding, end }));
        let launch = crate::profile::declared::is_human_only_terminal(&s.snapshot.provider)
            .then(|| crate::orchestration::handoff::RecordKey::parse(&s.snapshot.record_key))
            .flatten();
        let routed = state.route(effects);
        drop(state);
        // The launch has ended: it can no longer be re-attached.
        if let (Some(key), Some(index)) = (launch, &self.options.record_index) {
            let _ = index.end_launch(key.day().unwrap_or_default(), key.number());
        }
        Ok(routed)
    }
    pub fn disconnected(
        &self,
        binding: SessionBinding,
        now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        let mut state = lock(&self.state);
        let Some(s) = state.sessions.get_mut(&binding.session) else {
            return Ok(CoreEffects::default());
        };
        if s.binding != binding {
            if s.binding.incarnation == binding.incarnation {
                s.input.disconnected(binding.wrapper, false);
            }
            return Ok(CoreEffects::default());
        }
        if !s.connected {
            return Ok(CoreEffects::default());
        }
        s.connected = false;
        s.usage = None;
        s.input.disconnected(binding.wrapper, false);
        if !s.input.ack_capable() {
            s.input.take_pending();
        }
        if !terminal(&s.snapshot.state) {
            s.snapshot.state = "disconnected".into();
        }
        let mut effects = s.approval.close(ApprovalCloseReason::SessionEnd, "", now);
        s.finalize_workflow(&mut effects);
        s.finalize_headless(true, None, &mut effects);
        s.approval_reservation = None;
        effects
            .0
            .push(CoreEffect::Persist(PersistenceEffect::EndSession {
                binding,
                state: s.snapshot.state.clone(),
                reason: s.snapshot.end_reason.clone(),
                ended_at: now,
            }));
        effects.0.push(CoreEffect::Broadcast(proto::Message {
            r#type: "session_end".into(),
            session_id: binding.session.0,
            state: s.snapshot.state.clone(),
            reason: s.snapshot.end_reason.clone(),
            ..Default::default()
        }));
        if s.ended.is_none() {
            effects.0.push(CoreEffect::Notify(CoreEvent::Ended {
                binding,
                end: SessionEnd {
                    declared_state: s.snapshot.state.clone(),
                    exit_code: 0,
                    reason: s.snapshot.end_reason.clone(),
                },
            }));
        }
        // A completed headless card stays on screen with its final progress,
        // but its provider process is gone and it can never be reattached.
        // It must not keep a child/total slot or block a provider update
        // while it waits for the UI's dismissal.
        let release = s.snapshot.execution_mode == "headless" && s.snapshot.state == "completed";
        if release {
            state.admission.dismiss_session(binding.session);
        }
        Ok(state.route(effects))
    }
    /// Source orchestration.go markConductor changes the current session card
    /// and broadcasts only; it does not persist a second session record. Parent
    /// lifetime is session+incarnation, so a warm wrapper reconnect is permitted.
    pub fn mark_conductor(
        &self,
        binding: SessionBinding,
        orchestration: OrchestrationId,
        board_path: String,
    ) -> Result<CoreEffects, SessionError> {
        self.mark_conductor_with_previous(binding, orchestration, board_path)
            .map(|(effects, _)| effects)
    }
    /// Capture the replaced card metadata under the same lock as the write.
    /// Startup compensation must use this receipt, rather than an earlier snapshot.
    pub fn mark_conductor_with_previous(
        &self,
        binding: SessionBinding,
        orchestration: OrchestrationId,
        board_path: String,
    ) -> Result<(CoreEffects, (OrchestrationId, String)), SessionError> {
        let mut state = lock(&self.state);
        let session = state
            .sessions
            .get_mut(&binding.session)
            .ok_or(SessionError::NotFound(binding.session))?;
        if session.binding.incarnation != binding.incarnation {
            return Err(SessionError::StaleBinding);
        }
        let previous = (
            session.snapshot.orchestration_id.clone(),
            session.snapshot.board_path.clone(),
        );
        if session.snapshot.orchestration_id == orchestration
            && session.snapshot.board_path == board_path
        {
            return Ok((CoreEffects::default(), previous));
        }
        session.snapshot.orchestration_id = orchestration;
        session.snapshot.board_path = board_path;
        let message = session.update_message();
        Ok((
            state.route(CoreEffects(vec![CoreEffect::Broadcast(message)])),
            previous,
        ))
    }
    /// A failed startup may restore its parent card only while the exact
    /// session incarnation and relay identity still match. A warm reconnect
    /// retains that owner; a newer incarnation or relay is left untouched.
    pub fn restore_conductor_if_matches(
        &self,
        binding: SessionBinding,
        expected_id: &OrchestrationId,
        expected_path: &str,
        previous_id: OrchestrationId,
        previous_path: String,
    ) -> Result<CoreEffects, SessionError> {
        let mut state = lock(&self.state);
        let Some(session) = state.sessions.get_mut(&binding.session) else {
            return Ok(CoreEffects::default());
        };
        if session.binding.incarnation != binding.incarnation
            || session.snapshot.orchestration_id != *expected_id
            || session.snapshot.board_path != expected_path
            || (session.snapshot.orchestration_id == previous_id
                && session.snapshot.board_path == previous_path)
        {
            return Ok(CoreEffects::default());
        }
        session.snapshot.orchestration_id = previous_id;
        session.snapshot.board_path = previous_path;
        let message = session.update_message();
        Ok(state.route(CoreEffects(vec![CoreEffect::Broadcast(message)])))
    }
    pub fn dismiss(&self, id: LiveSessionId, now: Timestamp) -> Result<CoreEffects, SessionError> {
        self.dismiss_authorized(None, None, id, now)
    }
    pub(crate) fn dismiss_bound(
        &self,
        binding: SessionBinding,
        now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        self.dismiss_authorized(None, Some(binding), binding.session, now)
    }
    pub fn dismiss_from_ui(
        &self,
        ui: UiBinding,
        id: LiveSessionId,
        now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        self.dismiss_authorized(Some(ui), None, id, now)
    }
    fn dismiss_authorized(
        &self,
        ui: Option<UiBinding>,
        expected: Option<SessionBinding>,
        id: LiveSessionId,
        now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        let mut state = lock(&self.state);
        if ui.is_some_and(|ui| !state.authorized(ui)) {
            return Err(SessionError::AuthenticationExpired);
        }
        if expected.is_some_and(|binding| {
            state
                .sessions
                .get(&id)
                .is_none_or(|session| session.binding != binding)
        }) {
            return Err(SessionError::StaleBinding);
        }
        if state.confirmations.values().any(|c| c.pending.parent == id) {
            return Ok(
                state.route(CoreEffects(vec![CoreEffect::Broadcast(proto::Message {
                    r#type: "session_dismiss_refused".into(),
                    session_id: id.0,
                    ..Default::default()
                })])),
            );
        }
        let mut effects = CoreEffects::default();
        let mut ended_launch = None;
        if let Some(mut s) = state.sessions.remove(&id) {
            // A terminal AI only a person starts is marked dismissed even while
            // connected (its wrapper's later end notice finds no session), and
            // its recorded launch ends with it: neither lets it be reattached.
            let human_only = crate::profile::declared::is_human_only_terminal(&s.snapshot.provider);
            if !s.connected || human_only {
                state.mark_dismissed(id, &s.snapshot.started_at);
            }
            if human_only {
                ended_launch =
                    crate::orchestration::handoff::RecordKey::parse(&s.snapshot.record_key);
            }
            effects
                .0
                .extend(s.approval.close(ApprovalCloseReason::SessionEnd, "", now).0);
            effects
                .0
                .push(CoreEffect::Persist(PersistenceEffect::EndSession {
                    binding: s.binding,
                    state: "dismissed".into(),
                    reason: String::new(),
                    ended_at: now,
                }));
            if s.connected {
                effects.0.push(CoreEffect::CancelSession {
                    binding: s.binding,
                    reason: StopReason::Dismissed,
                });
            }
        } else {
            state.mark_dismissed(id, "");
        }
        state.admission.dismiss_session(id);
        state.admission.release_parent(id);
        effects.0.push(CoreEffect::Broadcast(proto::Message {
            r#type: "session_removed".into(),
            session_id: id.0,
            ..Default::default()
        }));
        effects.0.push(CoreEffect::Notify(CoreEvent::Dismissed(id)));
        let routed = state.route(effects);
        drop(state);
        if let (Some(key), Some(index)) = (ended_launch, &self.options.record_index) {
            let _ = index.end_launch(key.day().unwrap_or_default(), key.number());
        }
        Ok(routed)
    }
    /// ［すべて終了］ (`/api/kill-all`) writes `END_REASON_USER_EXIT_ALL` on the
    /// session's open row before it is stopped with `StopReason::KillAll`. The
    /// row stays open until the session ends; that end (with no reason of its
    /// own) and the next Hub start (`hub_restart`) keep the mark. A session
    /// that already ended, or a usage probe (no row), gets none.
    pub fn mark_exit_all(&self, id: LiveSessionId) -> Result<CoreEffects, SessionError> {
        let mut state = lock(&self.state);
        let s = state.sessions.get(&id).ok_or(SessionError::NotFound(id))?;
        if s.usage_probe || s.ended.is_some() || terminal(&s.snapshot.state) {
            return Ok(CoreEffects::default());
        }
        Ok(state.route(CoreEffects(vec![CoreEffect::Persist(
            PersistenceEffect::EndReasonMark {
                session: id,
                reason: END_REASON_USER_EXIT_ALL.into(),
            },
        )])))
    }
    pub fn stop(
        &self,
        id: LiveSessionId,
        reason: StopReason,
        _now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        let state = lock(&self.state);
        let s = state.sessions.get(&id).ok_or(SessionError::NotFound(id))?;
        Ok(CoreEffects(vec![CoreEffect::CancelSession {
            binding: s.binding,
            reason,
        }]))
    }
}
fn usable(size: TerminalSize) -> bool {
    size.cols >= 80 && size.rows >= 20
}
fn reattach_gap(replay: &[u8], total: i64, seen: i64) -> &[u8] {
    if replay.is_empty() || total <= 0 {
        return &[];
    }
    let missing = total.saturating_sub(seen);
    if missing <= 0 {
        &[]
    } else if missing >= replay.len() as i64 {
        replay
    } else {
        &replay[replay.len() - missing as usize..]
    }
}

/// Go reattach_state.go:252–283 keeps conversation metadata and orthogonal
/// activity across a socket replacement. The constructor's running connection
/// state and freshly resolved wire metadata are deliberately left alone.
fn preserve_warm_conversation(dst: &mut SessionSnapshot, old: &SessionSnapshot) {
    dst.client_request_id.clone_from(&old.client_request_id);
    dst.parent_session_id = old.parent_session_id;
    dst.handoff_from = old.handoff_from;
    dst.project_id.clone_from(&old.project_id);
    dst.role.clone_from(&old.role);
    dst.auto = old.auto;
    dst.depth = old.depth;
    dst.orchestration_id.clone_from(&old.orchestration_id);
    dst.board_path.clone_from(&old.board_path);
    dst.worktree_branch.clone_from(&old.worktree_branch);
    dst.normal_worktree.clone_from(&old.normal_worktree);
    dst.worktree_cleanup.clone_from(&old.worktree_cleanup);
    dst.board_notify_pending = old.board_notify_pending;
    dst.cross_session_messages
        .clone_from(&old.cross_session_messages);
    dst.activity.clone_from(&old.activity);
    dst.last_output_at.clone_from(&old.last_output_at);
    dst.transcript_grew_at.clone_from(&old.transcript_grew_at);
    if !old.started_at.is_empty() {
        dst.started_at.clone_from(&old.started_at);
    }
    dst.first_message.clone_from(&old.first_message);
    dst.last_message.clone_from(&old.last_message);
    dst.end_reason.clone_from(&old.end_reason);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warm_conversation_preserves_project_and_board_but_not_connection_metadata() {
        let old = SessionSnapshot {
            project_id: "existing-project".into(),
            board_notify_pending: true,
            state: "completed".into(),
            provider: "previous-provider".into(),
            label: "previous-card-label".into(),
            started_at: String::new(),
            ..Default::default()
        };
        let mut current = SessionSnapshot {
            state: "running".into(),
            provider: "wire-provider".into(),
            label: "restored-card-label".into(),
            started_at: "2026-01-02T03:04:05Z".into(),
            ..Default::default()
        };
        preserve_warm_conversation(&mut current, &old);
        assert_eq!(current.project_id, "existing-project");
        assert!(current.board_notify_pending);
        assert_eq!(current.state, "running");
        assert_eq!(current.provider, "wire-provider");
        assert_eq!(current.label, "restored-card-label");
        assert_eq!(current.started_at, "2026-01-02T03:04:05Z");
    }

    #[test]
    fn only_a_confirmed_api_key_spawn_puts_billing_into_the_registration_ack() {
        use crate::config::headless_billing::{API_KEY, ResolvedBilling};
        let progress =
            crate::orchestration::headless_progress::HeadlessProgress::new("4:2".into(), 0);
        // A manual registration has no spawn metadata, so no billing.
        assert_eq!(
            registration_data(Some(&progress), None),
            br#"{"headless_run_id":"4:2"}"#.to_vec()
        );
        assert!(registration_data(None, None).is_empty());
        // Plan login adds nothing either.
        assert_eq!(
            registration_data(Some(&progress), Some(&ResolvedBilling::default())),
            br#"{"headless_run_id":"4:2"}"#.to_vec()
        );
        let api = ResolvedBilling {
            mode: API_KEY.into(),
            profile_id: "synthetic".into(),
            display_name: "Synthetic display".into(),
            provider: "claude".into(),
            revision: "a".repeat(64),
            max_budget_usd: Some(0.5),
        };
        let data: serde_json::Value =
            serde_json::from_slice(&registration_data(Some(&progress), Some(&api))).unwrap();
        assert_eq!(
            data,
            serde_json::json!({
                "headless_run_id": "4:2",
                "headless_billing": {
                    "mode": "api-key",
                    "profile_id": "synthetic",
                    "revision": "a".repeat(64),
                    "max_budget_usd": 0.5,
                },
            })
        );
    }
}
