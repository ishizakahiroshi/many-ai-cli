use super::*;
use crate::approval::{identity, marker};
impl SessionEngine {
    pub fn observe_output(
        &self,
        binding: SessionBinding,
        chunk: OutputChunk,
        now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        let stamp = timestamp(now)?;
        let mut state = lock(&self.state);
        let s = state.session(binding)?;
        if !s.connected {
            return Err(SessionError::StaleBinding);
        }
        let mut effects = CoreEffects::default();
        let mut marker_warning = None;
        let mut unverified_done = false;
        let model_clean = identity::strip_ansi(&proto::wire::go_utf8_lossy(&chunk.bytes));
        let model_change = crate::application::output_model::change(
            &s.snapshot.provider,
            &chunk.bytes,
            &model_clean,
        );
        // PTY output is deliberately not journaled: the masked `.log` is the only
        // record, and per-read masking here missed secrets split across reads.
        s.replay.append(&chunk.bytes);
        s.pty_bytes_seen = s.pty_bytes_seen.saturating_add(chunk.bytes.len() as i64);
        s.vt.write(&chunk.bytes);
        let cross_message =
            if s.snapshot.provider == "claude" && !s.snapshot.orchestration_id.0.is_empty() {
                let candidate =
                    crate::application::session_observations::cross_message::detect(&s.vt.lines());
                let signature = candidate
                    .as_ref()
                    .map(|v| v.signature.as_str())
                    .unwrap_or("");
                if signature != s.cross_message_screen_signature {
                    s.cross_message_screen_signature = signature.into();
                    candidate
                } else {
                    None
                }
            } else {
                None
            };
        let initial_model = if !s.initial_model_scan_done
            && s.snapshot.model.is_empty()
            && crate::application::output_model::initial_provider(&s.snapshot.provider)
        {
            s.initial_model_scan_bytes =
                s.initial_model_scan_bytes.saturating_add(chunk.bytes.len());
            if s.initial_model_scan_bytes > crate::application::output_model::INITIAL_SCAN_MAX_BYTES
            {
                s.initial_model_scan_done = true;
                None
            } else {
                Some(crate::application::output_model::banner(
                    &s.snapshot.provider,
                    &s.snapshot.cwd,
                    &s.vt.lines(),
                ))
            }
        } else {
            None
        };
        s.output_generation = s.output_generation.wrapping_add(1);
        s.last_output = Some(now);
        s.snapshot.last_output_at = stamp;
        if !s.usage_probe {
            let clean = identity::strip_ansi(&proto::wire::go_utf8_lossy(&chunk.bytes));
            let unverified_before = s.completion.unverified_done;
            effects.0.extend(s.scan_completion(&clean, now)?.0);
            unverified_done = s.completion.unverified_done != unverified_before;
            effects
                .0
                .push(CoreEffect::Notify(CoreEvent::OutputObserved {
                    binding,
                    clean,
                    at: now,
                }));
        }
        // Custom providers are detected too (the frozen Go build did the same:
        // `isAIProvider || customProviderSession`); only probes and shells are not.
        if s.approval.record().is_some_and(|record| {
            let data = record.data();
            data.source == "go_vt"
                && data.origin == "marker"
                && !s.iris_vt_marker_visible(&data.block)
        }) {
            s.retire_iris_confirmation();
        }
        let eligible = s.native_detection_eligible(now);
        let read_each_chunk = self.options.native_settle.is_zero() && eligible;
        if read_each_chunk {
            let (marker_effects, warning) = s.scan_vt_marker(now)?;
            effects.0.extend(marker_effects.0);
            marker_warning = warning;
        }
        effects.0.push(CoreEffect::Broadcast(proto::Message {
            r#type: "pty_data".into(),
            session_id: binding.session.0,
            data: chunk.bytes,
            ..Default::default()
        }));
        // The screen is not read here, for markers or native prompts. A CLI
        // that redraws its history (after a resize, a card switch or its own
        // refresh; Antigravity repaints the whole conversation) passes old
        // prompts and old markers through the visible screen while it streams,
        // and each one read mid-redraw became a new record at the current
        // epoch: answered questions came back as fresh popups, and a folded
        // popup reopened. `evaluate_idle` reads the screen once it has been
        // quiet for `NATIVE_SETTLE`.
        if !s.usage_probe && s.snapshot.provider != "shell" {
            s.native_scan_pending = true;
            if read_each_chunk {
                s.native_scan_pending = false;
                let phrases = self.approval_phrases_for(&s.snapshot.provider);
                effects.0.extend(s.scan_native_prompt(&phrases, now).0);
            }
        }
        if !terminal(&s.snapshot.state) {
            let before = s.snapshot.activity.clone();
            let old = s.snapshot.state.clone();
            s.refresh_awaiting();
            s.snapshot.activity.output_idle = false;
            s.snapshot.activity.workflow_active = !s.snapshot.activity.awaiting_user;
            s.snapshot.activity.normalize();
            s.snapshot.state = s.snapshot.activity.display_state().into();
            s.restart_stall_clock(&old, now);
            if s.snapshot.activity != before || s.snapshot.state != old {
                effects.0.push(CoreEffect::Broadcast(s.push_grew(now)));
                effects.0.push(CoreEffect::Notify(CoreEvent::SessionState {
                    binding,
                    activity: s.snapshot.activity.clone(),
                    display_state: s.snapshot.state.clone(),
                }));
            }
            effects
                .0
                .push(CoreEffect::Persist(PersistenceEffect::SessionState {
                    session: binding.session,
                    state: s.snapshot.state.clone(),
                    last_output_at: s.snapshot.last_output_at.clone(),
                }));
        }
        let model_generation = s.output_generation;
        let model_revision = s.model_revision;
        let model_provider = s.snapshot.provider.clone();
        if let Some(candidate) = cross_message {
            effects.0.extend(
                state
                    .record_cross_message(binding, &candidate.sender, &candidate.line, now)?
                    .0,
            );
        }
        let mut effects = state.route(effects);
        drop(state);
        // Config publication may take the core lock while ConfigStore is held.
        // Route lookup therefore runs outside this lock, followed by exact
        // binding/generation admission so a later output cannot be overwritten.
        let mut candidates = Vec::new();
        if let Some(detected) = model_change {
            let route = (self.options.model_route)(&model_provider, &detected.model);
            candidates.push((detected, false, route));
        }
        if let Some(detected) = initial_model
            && !detected.model.is_empty()
        {
            let route = (self.options.model_route)(&model_provider, &detected.model);
            candidates.push((detected, true, route));
        }
        if !candidates.is_empty() {
            let mut state = lock(&self.state);
            let mut model_effects = CoreEffects::default();
            if let Ok(session) = state.session(binding)
                && session.connected
                && session.output_generation == model_generation
                && session.model_revision == model_revision
            {
                for (detected, initial, route) in candidates {
                    session.apply_detected_model(detected, initial, &route, &mut model_effects);
                }
            }
            effects.0.extend(state.route(model_effects).0);
        }
        if let Some(warning) = marker_warning {
            self.warn("approval marker suppressed: corrupt block", &warning);
        }
        if unverified_done {
            self.warn(
                "completion marker not confirmed by the transcript",
                &SessionError::InvalidRequest(
                    "a DONE block in terminal output only finishes nothing until the assistant transcript carries it; it was shown, not recorded as a completion"
                        .into(),
                ),
            );
        }
        Ok(effects)
    }
    /// The transcript worker supplies its detected marker through the same
    /// Session-owned admission path as VT. Binding validation precedes state or
    /// effects; the caller applies returned effects after this lock is released.
    pub fn observe_transcript_marker(
        &self,
        binding: SessionBinding,
        marker: Option<marker::Marker>,
        now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        timestamp(now)?;
        let mut state = lock(&self.state);
        let session = state.session(binding)?;
        let (effects, warning) = session.observe_marker(marker, "transcript", now)?;
        let effects = state.route(effects);
        drop(state);
        if let Some(warning) = warning {
            self.warn("approval marker suppressed: corrupt block", &warning);
        }
        Ok(effects)
    }
    pub fn apply_observation(
        &self,
        binding: SessionBinding,
        observation: SessionObservation,
        now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        self.apply_observation_guarded(binding, None, observation, now)
    }
    pub fn apply_observation_for_turn(
        &self,
        binding: SessionBinding,
        expected_turn: u64,
        observation: SessionObservation,
        now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        self.apply_observation_guarded(binding, Some(expected_turn), observation, now)
    }
    fn apply_observation_guarded(
        &self,
        binding: SessionBinding,
        expected_turn: Option<u64>,
        observation: SessionObservation,
        now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        timestamp(now)?;
        let mut state = lock(&self.state);
        let s = state.session(binding)?;
        if expected_turn.is_some_and(|turn| {
            turn != s.completion.confirmed_turn || !s.connected || s.ended.is_some()
        }) {
            return Err(SessionError::StaleBinding);
        }
        if let SessionObservation::CrossSessionMessage(message) = &observation {
            let candidate = crate::application::session_observations::cross_message::detect(
                std::slice::from_ref(&message.text),
            );
            let effects = match candidate {
                Some(v) => state.record_cross_message(binding, &v.sender, &v.line, now)?,
                None => CoreEffects::default(),
            };
            return Ok(state.route(effects));
        }
        let id = binding.session;
        let mut effects = CoreEffects::default();
        match observation {
            SessionObservation::Messages { first, last } => {
                s.snapshot.first_message = first.clone();
                s.snapshot.last_message = last.clone();
                effects
                    .0
                    .push(CoreEffect::Persist(PersistenceEffect::SessionMessages {
                        session: id,
                        first: first.clone(),
                        last: last.clone(),
                    }));
                effects.0.push(CoreEffect::Notify(CoreEvent::UserMessage {
                    binding,
                    first,
                    last,
                }));
                effects.0.push(CoreEffect::Broadcast(s.update_message()));
            }
            observation @ SessionObservation::Branch { .. } => {
                if s.apply_branch_observation(&observation) {
                    effects
                        .0
                        .push(CoreEffect::Broadcast(s.branch_update_message()));
                }
            }
            SessionObservation::Model { model, effort } => {
                if (!model.is_empty() && s.snapshot.model != model)
                    || (!effort.is_empty() && s.snapshot.effort != effort)
                {
                    s.model_revision = s.model_revision.wrapping_add(1);
                }
                if !model.is_empty() {
                    s.snapshot.model = model;
                }
                if !effort.is_empty() {
                    s.snapshot.effort = effort;
                }
                effects.0.push(CoreEffect::Broadcast(s.update_message()));
            }
            SessionObservation::Transcript {
                path,
                agent_session_id,
                safe_offset,
                grew_at,
            } => {
                if safe_offset < 0 {
                    return Err(SessionError::InvalidRequest(
                        "negative transcript offset".into(),
                    ));
                }
                let prev_offset = s.transcript_offset;
                let same_path = !s.transcript.native_log_path.is_empty()
                    && s.transcript.native_log_path == path.to_string_lossy();
                s.transcript.native_log_path = path.to_string_lossy().into_owned();
                s.transcript.agent_session_id = agent_session_id;
                // The conversation this session follows now goes on its row,
                // so it can be opened again after the session stops: the id
                // the transcript file is named after (Claude, Codex), else the
                // one the session holds. Written again only when it changes
                // (Claude `/resume` or `/clear`, a new Codex thread).
                let conversation =
                    crate::core_provider_session::conversation_id_in_file_name(&path)
                        .unwrap_or_else(|| s.transcript.agent_session_id.trim().to_owned());
                if !s.usage_probe
                    && crate::core_provider_session::conversation_id_shape(&conversation)
                    && conversation != s.saved_conversation_id
                {
                    s.saved_conversation_id = conversation.clone();
                    effects
                        .0
                        .push(CoreEffect::Persist(PersistenceEffect::AgentSession {
                            session: id,
                            agent_session_id: conversation,
                        }));
                }
                s.transcript_offset = safe_offset;
                if s.snapshot.state == "running"
                    && same_path
                    && safe_offset > prev_offset
                    && prev_offset > 0
                {
                    s.live_transcript_grew_at = Some(now);
                }
                if !s.marker_source.resolved_path.as_os_str().is_empty()
                    && s.marker_source.resolved_path != path
                {
                    s.retire_iris_confirmation();
                }
                s.marker_source.resolved(path.clone());
                let push = s.note_growth(grew_at.clone(), now);
                effects
                    .0
                    .push(CoreEffect::Notify(CoreEvent::TranscriptChanged {
                        binding,
                        path,
                        safe_offset,
                        grew_at,
                    }));
                effects.0.extend(push.map(CoreEffect::Broadcast));
            }
            SessionObservation::SubagentActivity { latest } => {
                // Only a running turn is being timed; the sender probes nothing else.
                if s.snapshot.state == "running"
                    && s.subagent_activity_at.is_none_or(|m| latest > m)
                {
                    s.subagent_activity_at = Some(latest);
                    s.subagent_activity_observed_at = Some(now);
                    let push = s.note_growth(timestamp(now)?, now);
                    effects.0.extend(push.map(CoreEffect::Broadcast));
                }
            }
            SessionObservation::Workflow(progress) => {
                let before = s.snapshot.activity.clone();
                let old = s.snapshot.state.clone();
                s.workflow = Some(progress.clone());
                effects.0.push(CoreEffect::Broadcast(proto::Message {
                    r#type: "workflow_progress".into(),
                    session_id: id.0,
                    workflow_progress: Some(progress.clone()),
                    ..Default::default()
                }));
                effects
                    .0
                    .push(CoreEffect::Notify(CoreEvent::WorkflowChanged {
                        binding,
                        progress,
                    }));
                if !terminal(&s.snapshot.state) {
                    s.refresh_awaiting();
                    s.recompute_workflow_active(now);
                    s.snapshot.activity.normalize();
                    s.snapshot.state = s.snapshot.activity.display_state().into();
                    s.restart_stall_clock(&old, now);
                    if old == "running"
                        && s.snapshot.state == "standby"
                        && let Ok(end) = s.schedule_fallback(now)
                    {
                        effects.0.extend(end.0);
                    }
                    if before != s.snapshot.activity || old != s.snapshot.state {
                        effects.0.push(CoreEffect::Broadcast(s.activity_update()));
                        effects.0.push(CoreEffect::Notify(CoreEvent::SessionState {
                            binding,
                            activity: s.snapshot.activity.clone(),
                            display_state: s.snapshot.state.clone(),
                        }));
                    }
                }
            }
            SessionObservation::Subagents(tree) => {
                let before = s.snapshot.activity.clone();
                let old = s.snapshot.state.clone();
                s.subagents = (!tree.nodes.is_empty()).then(|| tree.clone());
                effects.0.push(CoreEffect::Broadcast(proto::Message {
                    r#type: "subagent_tree".into(),
                    session_id: id.0,
                    subagent_tree: Some(tree.clone()),
                    ..Default::default()
                }));
                effects
                    .0
                    .push(CoreEffect::Notify(CoreEvent::SubagentsChanged {
                        binding,
                        tree,
                    }));
                if !terminal(&s.snapshot.state) {
                    s.refresh_awaiting();
                    s.recompute_workflow_active(now);
                    s.snapshot.activity.normalize();
                    s.snapshot.state = s.snapshot.activity.display_state().into();
                    s.restart_stall_clock(&old, now);
                    if old == "running"
                        && s.snapshot.state == "standby"
                        && let Ok(end) = s.schedule_fallback(now)
                    {
                        effects.0.extend(end.0);
                    }
                    if before != s.snapshot.activity || old != s.snapshot.state {
                        effects.0.push(CoreEffect::Broadcast(s.activity_update()));
                        effects.0.push(CoreEffect::Notify(CoreEvent::SessionState {
                            binding,
                            activity: s.snapshot.activity.clone(),
                            display_state: s.snapshot.state.clone(),
                        }));
                    }
                }
            }
            SessionObservation::Done(summary) => {
                effects
                    .0
                    .extend(s.publish_completion(summary, true, now)?.0);
            }
            SessionObservation::CrossSessionMessage(_) => {
                unreachable!("handled before receiver borrow")
            }
            SessionObservation::Relays(relays) => {
                s.snapshot.relays = relays.into_iter().map(Some).collect();
                effects.0.push(CoreEffect::Broadcast(s.update_message()));
            }
            SessionObservation::BoardNotifyPending(pending) => {
                s.snapshot.board_notify_pending = pending;
                effects.0.push(CoreEffect::Broadcast(s.update_message()));
            }
        }
        Ok(state.route(effects))
    }
    pub fn reset_history(
        &self,
        id: LiveSessionId,
        now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        self.reset_history_authorized(None, id, now)
    }
    pub fn reset_history_from_ui(
        &self,
        ui: UiBinding,
        id: LiveSessionId,
        now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        self.reset_history_authorized(Some(ui), id, now)
    }
    fn reset_history_authorized(
        &self,
        ui: Option<UiBinding>,
        id: LiveSessionId,
        now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        timestamp(now)?;
        let mut state = lock(&self.state);
        if ui.is_some_and(|ui| !state.authorized(ui)) {
            return Err(SessionError::AuthenticationExpired);
        }
        let ids: Vec<_> = if id.0 > 0 {
            if !state.sessions.contains_key(&id) {
                return Err(SessionError::NotFound(id));
            }
            vec![id]
        } else {
            state.sessions.keys().copied().collect()
        };
        let mut effects = CoreEffects::default();
        let mut updates = Vec::new();
        for id in ids {
            let s = state.sessions.get_mut(&id).expect("selected session");
            s.replay.reset();
            s.vt.reset();
            s.snapshot.first_message.clear();
            s.snapshot.last_message.clear();
            s.native_scan_pending = false;
            s.native_prompt_visible = false;
            s.approval_reservation = None;
            s.marker_suppression.reset_history();
            effects.0.extend(s.approval.reset_history(now).0);
            if let Some(update) = s.refresh_approval_activity(now) {
                effects.0.push(CoreEffect::Broadcast(update));
            }
            effects
                .0
                .push(CoreEffect::Persist(PersistenceEffect::ClearSessionHistory(
                    id,
                )));
            effects.0.push(history(
                id,
                now,
                "session_history_reset",
                JsonObject::new(),
            )?);
            updates.push(s.update_message());
            effects
                .0
                .push(CoreEffect::Notify(CoreEvent::HistoryReset(id)));
        }
        effects.0.push(CoreEffect::Broadcast(proto::Message {
            r#type: "session_history_reset".into(),
            session_id: id.0,
            ..Default::default()
        }));
        effects
            .0
            .extend(updates.into_iter().map(CoreEffect::Broadcast));
        Ok(state.route(effects))
    }
    /// Atomic source PATCH semantics, including the inherited invalid-color
    /// partial-memory update. No callback, persistence or UI publication under State.
    pub fn patch_card_meta(
        &self,
        id: LiveSessionId,
        patch: SessionCardMetaPatch,
    ) -> Result<SessionCardMetaUpdate, SessionError> {
        if patch.label.is_none()
            && patch.pinned.is_none()
            && patch.color.is_none()
            && patch.note.is_none()
        {
            return Err(SessionError::InvalidRequest(
                "at least one meta field is required".into(),
            ));
        }
        let normalize = |text: &str, cap: usize| -> String {
            text.chars()
                .filter(|c| !c.is_control())
                .collect::<String>()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(cap)
                .collect()
        };
        let mut state = lock(&self.state);
        let session = state
            .sessions
            .get_mut(&id)
            .ok_or(SessionError::NotFound(id))?;
        if let Some(label) = patch.label {
            session.snapshot.label = normalize(&label, 120);
        }
        if let Some(pinned) = patch.pinned {
            session.snapshot.pinned = pinned;
        }
        if let Some(color) = patch.color {
            let color = color.trim().to_lowercase();
            if !matches!(
                color.as_str(),
                "" | "blue" | "green" | "orange" | "red" | "purple"
            ) {
                return Err(SessionError::InvalidRequest("invalid session color".into()));
            }
            session.snapshot.color = color;
        }
        if let Some(note) = patch.note {
            session.snapshot.note = normalize(&note, 160);
        }
        let meta = session.card_meta();
        let notification = session.card_update();
        let effects = state.route(CoreEffects(vec![CoreEffect::Persist(
            PersistenceEffect::CardMeta {
                session: id,
                meta: meta.clone(),
            },
        )]));
        Ok(SessionCardMetaUpdate {
            meta,
            effects,
            notification,
        })
    }
    pub fn update_card_meta(
        &self,
        id: LiveSessionId,
        meta: SessionCardMeta,
    ) -> Result<CoreEffects, SessionError> {
        let mut state = lock(&self.state);
        let s = state
            .sessions
            .get_mut(&id)
            .ok_or(SessionError::NotFound(id))?;
        s.snapshot.label = meta.label.clone();
        s.snapshot.pinned = meta.pinned;
        s.snapshot.color = meta.color.clone();
        s.snapshot.note = meta.note.clone();
        s.snapshot.auto_title = meta.auto_title.clone();
        let effects = CoreEffects(vec![
            CoreEffect::Persist(PersistenceEffect::CardMeta { session: id, meta }),
            CoreEffect::Broadcast(s.card_update()),
        ]);
        Ok(state.route(effects))
    }
    pub fn evaluate_idle(&self, now: Timestamp) -> CoreEffects {
        let mut questions = self.open_idle_text_questions(now);
        let mut state = lock(&self.state);
        let mut effects = CoreEffects::default();
        let mut marker_warnings = Vec::new();
        for s in state.sessions.values_mut() {
            if terminal(&s.snapshot.state) {
                continue;
            }
            let before = s.snapshot.activity.clone();
            let old = s.snapshot.state.clone();
            if s.native_scan_pending
                && s.last_output.is_none_or(|at| {
                    now.duration_since(at).unwrap_or_default() >= self.options.native_settle
                })
                && s.native_detection_eligible(now)
            {
                s.native_scan_pending = false;
                // Marker first, as `observe_output` reads it when the settle
                // window is zero: an open native record still blocks a VT marker.
                match s.scan_vt_marker(now) {
                    Ok((marker_effects, warning)) => {
                        effects.0.extend(marker_effects.0);
                        marker_warnings.extend(warning);
                    }
                    Err(error) => self.warn("approval marker scan failed", &error),
                }
                let phrases = self.approval_phrases_for(&s.snapshot.provider);
                effects.0.extend(s.scan_native_prompt(&phrases, now).0);
            }
            s.snapshot.activity.output_idle = s.last_output.is_none_or(|at| {
                now.duration_since(at).unwrap_or_default() >= self.options.idle_after
            });
            s.refresh_awaiting();
            s.recompute_workflow_active(now);
            s.snapshot.activity.normalize();
            s.snapshot.state = s.snapshot.activity.display_state().into();
            s.restart_stall_clock(&old, now);
            if old == "running" && s.snapshot.state == "standby" {
                match s.schedule_fallback(now) {
                    Ok(end) => effects.0.extend(end.0),
                    Err(error) => self.warn("completion fallback scheduling failed", &error),
                }
            }
            if old != s.snapshot.state || before != s.snapshot.activity {
                effects.0.push(CoreEffect::Broadcast(s.push_grew(now)));
                effects.0.push(CoreEffect::Notify(CoreEvent::SessionState {
                    binding: s.binding,
                    activity: s.snapshot.activity.clone(),
                    display_state: s.snapshot.state.clone(),
                }));
            } else if s.transcript_grew_pending && s.grew_push_due(now) {
                // Growth that arrived inside the interval: deliver it now, once.
                effects.0.push(CoreEffect::Broadcast(s.push_grew(now)));
            }
        }
        questions.0.extend(state.route(effects).0);
        drop(state);
        for warning in marker_warnings {
            self.warn("approval marker suppressed: corrupt block", &warning);
        }
        questions
    }
}
impl State {
    fn record_cross_message(
        &mut self,
        binding: SessionBinding,
        sender: &str,
        line: &str,
        now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        let receiver = self.session(binding)?;
        if receiver.snapshot.orchestration_id.0.is_empty() {
            return Ok(CoreEffects::default());
        }
        let receiver_id = receiver.snapshot.id;
        let receiver_role = receiver.snapshot.role.clone();
        let conductor_id = if receiver.snapshot.parent_session_id.0 != 0 {
            receiver.snapshot.parent_session_id
        } else {
            receiver_id
        };
        let Some(conductor) = self.sessions.get_mut(&conductor_id) else {
            return Ok(CoreEffects::default());
        };
        if conductor.snapshot.orchestration_id.0.is_empty() {
            return Ok(CoreEffects::default());
        }
        let sender = mask_secrets(sender);
        let text = mask_secrets(line);
        if conductor
            .snapshot
            .cross_session_messages
            .last()
            .is_some_and(|last| {
                last.receiver_session_id == receiver_id.0
                    && last.sender == sender
                    && last.text == text
            })
        {
            return Ok(CoreEffects::default());
        }
        let message = proto::CrossSessionMessage {
            at: proto::time::format_rfc3339(now).map_err(|_| {
                SessionError::InvalidRequest("timestamp outside RFC3339 range".into())
            })?,
            receiver_session_id: receiver_id.0,
            receiver_role,
            sender,
            text,
        };
        let messages = &mut conductor.snapshot.cross_session_messages;
        messages.push(message.clone());
        if messages.len() > 50 {
            messages.drain(..messages.len() - 50);
        }
        Ok(CoreEffects(vec![
            CoreEffect::Broadcast(conductor.update_message()),
            CoreEffect::Notify(CoreEvent::CrossSessionMessage {
                binding: conductor.binding,
                message,
            }),
        ]))
    }
}
/// "No response" clock = `snapshot.transcript_grew_at`. Growth is pushed to the UI
/// (it once rode only on state changes, so long turns showed a stale count), at
/// most every 10 s. Sub-agent logs count as growth too: Claude writes nothing to
/// the parent transcript while one runs. A new turn restarts the clock; a
/// reattach keeps it (lifecycle.rs).
const GROW_PUSH_INTERVAL: Duration = Duration::from_secs(10);
/// How long the screen must stay quiet before it is read for a native prompt.
/// The Hub's session ticker calls `evaluate_idle` every 200 ms
/// (`session_workers.rs`), so a prompt opens 300-500 ms after its last byte:
/// short enough that claude / codex still feel immediate, longer than the gap
/// between the chunks of one redraw. It also covers the 200 ms the resize
/// debounce used to hold the screen back, but that debounce stays (completion
/// and the claude workflow scan read it too).
pub(super) const NATIVE_SETTLE: Duration = Duration::from_millis(300);
/// Settled screens without the prompt that close an open native record.
const NATIVE_VANISH_MISSES: usize = 2;
impl Session {
    /// Reads the settled screen: opens or replaces the native record for the
    /// prompt waiting at its bottom, or counts a settled screen without it.
    fn scan_native_prompt(&mut self, phrases: &[String], now: Timestamp) -> CoreEffects {
        let mut effects = CoreEffects::default();
        let lines = self.vt.tail_lines(90);
        let native = self.detect_native(&lines, phrases);
        // Kept apart from the record: `observe` below opens none for a
        // prompt it takes for the one just answered (audit N03).
        self.native_prompt_visible = native.is_some();
        if let Some(native) = native {
            // The record shows the whole command when the transcript
            // confirms it, and never a low risk for an unconfirmed one.
            let (native, authority) = self.authorize_native(native);
            // Audit C27: a prompt that is not a shell command's takes no part in
            // the transcript read kept from an earlier one.
            if authority == crate::approval::shell_authority::CommandAuthority::NotHeading {
                self.pending_shell = None;
            }
            let candidate = identity::candidate(
                &self.snapshot.provider,
                &native.kind,
                &native.question,
                &native.context,
                &native.options,
                self.approval.epoch(),
            );
            effects.0.extend(
                self.approval
                    .observe(
                        ApprovalRecordData {
                            candidate,
                            sig: native.sig,
                            origin: "native".into(),
                            source: "go_vt".into(),
                            kind: native.kind,
                            block: String::new(),
                            question: native.question,
                            context: native.context,
                            options: native.options,
                            summary: native.summary,
                            detected_at: now,
                        },
                        None,
                        now,
                    )
                    .0,
            );
        } else if self
            .approval
            .record()
            .is_some_and(|r| r.data().origin == "native")
        {
            self.approval.note_native_seen(false);
            if self.approval.native_clear_misses() >= NATIVE_VANISH_MISSES {
                effects.0.extend(
                    self.approval
                        .close(ApprovalCloseReason::Vanished, "", now)
                        .0,
                );
            }
        }
        effects
    }
    /// Reads the screen (and its scrollback tail) for an approval marker, unless
    /// the CLI transcript is this session's marker source. Called only for a
    /// settled screen, or for every chunk when the settle window is zero.
    fn scan_vt_marker(
        &mut self,
        now: Timestamp,
    ) -> Result<(CoreEffects, Option<SessionError>), SessionError> {
        if self.marker_source.is_transcript(&self.snapshot.provider) {
            return Ok((CoreEffects::default(), None));
        }
        let Some(marker) = marker::extract_vt(&self.vt) else {
            return Ok((CoreEffects::default(), None));
        };
        self.observe_marker(Some(marker), "go_vt", now)
    }
    /// Whether the screen is read for approvals (markers and native prompts).
    pub(super) fn native_detection_eligible(&self, now: Timestamp) -> bool {
        !self.usage_probe
            && self.snapshot.provider != "shell"
            && !terminal(&self.snapshot.state)
            && self.resize_debounce.is_none_or(|until| now > until)
    }
    /// Reads the screen a reconnect rebuilt (the old screen plus the gap, or
    /// the replay) for a native prompt, so a prompt that appeared while the
    /// wrapper was away holds guarded input from the first resend on (audit
    /// N03). The reconnect output never passes `observe_output`, and the record
    /// was closed on the disconnect. Opens no record; the next output still
    /// marks the screen for a settled read, which opens one.
    pub(super) fn rescan_native_prompt(&mut self, phrases: &[String], now: Timestamp) {
        self.native_prompt_visible = self.native_detection_eligible(now)
            && self
                .detect_native(&self.vt.tail_lines(90), phrases)
                .is_some();
    }
    /// Reads a screen that output has marked but that has not settled yet,
    /// before the Hub's own text or the first instruction is checked (audit N1,
    /// 2026-12-16). The settled read waits `NATIVE_SETTLE` after the last byte,
    /// so a prompt drawn inside that window is on the screen but not counted,
    /// and the input's Enter would answer it. This only ever raises
    /// `native_prompt_visible` and opens no record: the settled read in
    /// `evaluate_idle` still decides, so an old prompt passing through a redraw
    /// holds the input at most until then (it is resent, never dropped).
    /// The resize debounce is not waited for here, for the same reason.
    pub(super) fn read_unsettled_screen(&mut self, phrases: &[String]) {
        if self.native_scan_pending
            && !self.native_prompt_visible
            && !self.usage_probe
            && self.snapshot.provider != "shell"
            && !terminal(&self.snapshot.state)
        {
            self.native_prompt_visible = self
                .detect_native(&self.vt.tail_lines(90), phrases)
                .is_some();
        }
    }
    /// Record growth and return the frame to push when one is due; otherwise the
    /// value waits for `evaluate_idle` (so it is at most one interval late).
    fn note_growth(&mut self, grew_at: String, now: Timestamp) -> Option<proto::Message> {
        self.snapshot.transcript_grew_at = grew_at;
        if self.grew_push_due(now) {
            Some(self.push_grew(now))
        } else {
            self.transcript_grew_pending = true;
            None
        }
    }
    fn grew_push_due(&self, now: Timestamp) -> bool {
        self.transcript_grew_sent_at.is_none_or(|sent| {
            now.duration_since(sent)
                .map_or(true, |elapsed| elapsed >= GROW_PUSH_INTERVAL)
        })
    }
    /// The activity frame carries `transcript_grew_at`; building it is the push.
    fn push_grew(&mut self, now: Timestamp) -> proto::Message {
        self.transcript_grew_sent_at = Some(now);
        self.transcript_grew_pending = false;
        self.activity_update()
    }
    /// Leaving standby/waiting for running starts a new turn: the idle time before
    /// it must not count as a stall. The caller broadcasts the new value.
    pub(super) fn restart_stall_clock(&mut self, previous: &str, now: Timestamp) -> bool {
        if previous == "running" || self.snapshot.state != "running" {
            return false;
        }
        let Ok(at) = proto::time::format_rfc3339(now) else {
            return false;
        };
        self.snapshot.transcript_grew_at = at;
        self.subagent_activity_at = None;
        self.subagent_activity_observed_at = None;
        self.live_transcript_grew_at = None;
        self.transcript_grew_sent_at = Some(now);
        self.transcript_grew_pending = false;
        true
    }
    pub(super) fn with_stall_clock(
        &self,
        mut message: proto::Message,
        restarted: bool,
    ) -> proto::Message {
        if restarted {
            message.transcript_grew_at = self.snapshot.transcript_grew_at.clone();
        }
        message
    }
    pub(super) fn observe_marker(
        &mut self,
        marker: Option<marker::Marker>,
        source: &str,
        now: Timestamp,
    ) -> Result<(CoreEffects, Option<SessionError>), SessionError> {
        let mut effects = CoreEffects::default();
        if self.approval.record().is_some_and(|record| {
            let data = record.data();
            data.origin == "marker"
                && data.source == source
                && marker
                    .as_ref()
                    .is_none_or(|latest| latest.block != data.block)
        }) {
            self.retire_iris_confirmation();
        }
        match self.marker_suppression.evaluate(marker.as_ref(), now) {
            MarkerSuppressionDecision::Empty => Ok((effects, None)),
            MarkerSuppressionDecision::Valid => {
                let marker = marker.expect("valid admission requires a marker");
                // A marker without choices is not a broken choice screen: a bare
                // question gets the fixed Yes/No, a bare report gets no record.
                let (kind, question, options) =
                    match crate::approval::text_question::marker_form(&marker.block) {
                        crate::approval::text_question::MarkerForm::Choice => {
                            ("marker", String::new(), Vec::new())
                        }
                        crate::approval::text_question::MarkerForm::Question {
                            question,
                            options,
                        } => ("plain_yes_no", question, options),
                        crate::approval::text_question::MarkerForm::Report => {
                            return Ok((effects, None));
                        }
                    };
                let candidate = identity::marker_candidate(
                    &self.snapshot.provider,
                    &marker.block,
                    self.approval.epoch(),
                );
                effects.0.extend(
                    self.approval
                        .observe(
                            ApprovalRecordData {
                                candidate,
                                sig: marker.sig,
                                origin: "marker".into(),
                                source: source.into(),
                                kind: kind.into(),
                                block: marker.block,
                                question,
                                context: String::new(),
                                options,
                                summary: Default::default(),
                                detected_at: now,
                            },
                            None,
                            now,
                        )
                        .0,
                );
                Ok((effects, None))
            }
            MarkerSuppressionDecision::Suppressed {
                reason,
                new_signature,
                notify,
                lines,
            } => {
                let marker = marker.expect("suppressed admission requires a marker");
                let warning = new_signature.then(|| {
                    let short_sig: String = marker.sig.chars().take(10).collect();
                    SessionError::InvalidRequest(format!(
                        "session_id={} provider={} reason={reason} sig={short_sig} lines={lines}",
                        self.binding.session.0, self.snapshot.provider
                    ))
                });
                if notify {
                    effects.0.push(CoreEffect::Broadcast(proto::Message {
                        r#type: "approval_marker_suppressed".into(),
                        session_id: self.binding.session.0,
                        provider: self.snapshot.provider.clone(),
                        approval_sig: marker.sig,
                        approval_source: source.into(),
                        reason: reason.into(),
                        detected_at: proto::time::format_rfc3339(now).map_err(|_| {
                            SessionError::InvalidRequest("invalid suppression timestamp".into())
                        })?,
                        ..Default::default()
                    }));
                }
                Ok((effects, warning))
            }
        }
    }
    pub(super) fn has_active_workflow(&self) -> bool {
        self.workflow.as_ref().is_some_and(|w| {
            w.detected
                && !w.settled
                && (w.running > 0
                    || w.pending > 0
                    || w.waiting_dynamic > 0
                    || (w.total > 0 && w.done < w.total))
        })
    }
    pub(super) fn has_running_subagents(&self) -> bool {
        self.subagents
            .as_ref()
            .is_some_and(|t| t.nodes.iter().any(|n| n.state == "running"))
    }
    pub(super) fn has_recent_subagent_activity(&self, now: Timestamp) -> bool {
        // Larger than the 10s subagent log probe interval so active subagent
        // work keeps the session running across quiet PTY stretches (A2).
        const SUBAGENT_ACTIVE_GRACE: Duration = Duration::from_secs(25);
        self.subagent_activity_observed_at.is_some_and(|at| {
            now.duration_since(at)
                .is_ok_and(|age| age < SUBAGENT_ACTIVE_GRACE)
        })
    }
    pub(super) fn has_recent_transcript_growth(&self, now: Timestamp) -> bool {
        const TRANSCRIPT_GROWTH_ACTIVE_GRACE: Duration = Duration::from_secs(15);
        self.live_transcript_grew_at.is_some_and(|at| {
            now.duration_since(at)
                .is_ok_and(|age| age < TRANSCRIPT_GROWTH_ACTIVE_GRACE)
        })
    }
    pub(super) fn recompute_workflow_active(&mut self, now: Timestamp) {
        let active_work = !self.snapshot.activity.output_idle
            || self.completion.codex_turn_active
            || self.completion.provider_open_tools
            || self.has_active_workflow()
            || self.has_running_subagents()
            || self.has_recent_subagent_activity(now)
            || self.has_recent_transcript_growth(now);
        self.snapshot.activity.workflow_active =
            active_work && !self.snapshot.activity.awaiting_user;
    }
    pub(super) fn refresh_approval_activity(&mut self, now: Timestamp) -> Option<proto::Message> {
        let before = self.snapshot.activity.clone();
        let before_state = self.snapshot.state.clone();
        self.refresh_awaiting();
        self.recompute_workflow_active(now);
        self.snapshot.activity.normalize();
        if terminal(&self.snapshot.state) {
            return None;
        }
        self.snapshot.state = self.snapshot.activity.display_state().into();
        let entered = self.restart_stall_clock(&before_state, now);
        (before != self.snapshot.activity || before_state != self.snapshot.state)
            .then(|| self.with_stall_clock(self.update_message(), entered))
    }
    pub(super) fn refresh_awaiting(&mut self) {
        let awaiting = self.approval.record().is_some();
        self.snapshot.activity.awaiting_approval = awaiting;
        self.snapshot.activity.awaiting_user = awaiting;
    }
}

impl Session {
    fn apply_detected_model(
        &mut self,
        detected: crate::application::output_model::DetectedModel,
        only_if_empty: bool,
        route: &str,
        effects: &mut CoreEffects,
    ) {
        if only_if_empty && !self.snapshot.model.is_empty() {
            return;
        }
        let mut changed = false;
        if self.snapshot.model != detected.model {
            self.snapshot.route = route.to_owned();
            self.snapshot.model = detected.model;
            changed = true;
        }
        if !detected.effort.is_empty() && self.snapshot.effort != detected.effort {
            self.snapshot.effort = detected.effort;
            changed = true;
        }
        if changed {
            self.model_revision = self.model_revision.wrapping_add(1);
            self.initial_model_scan_done = true;
            effects.0.push(CoreEffect::Broadcast(self.model_update()));
        }
    }
}
#[cfg(test)]
#[path = "acp_gate_tests.rs"]
mod acp_gate_tests;
#[cfg(test)]
#[path = "human_only_gate_tests.rs"]
mod human_only_gate_tests;
#[cfg(test)]
#[path = "numbering_tests.rs"]
mod numbering_tests;
#[cfg(test)]
#[path = "observer_tests.rs"]
mod observer_tests;
#[cfg(test)]
#[path = "output_model_tests.rs"]
mod output_model_tests;
#[cfg(test)]
#[path = "stall_tests.rs"]
mod stall_tests;
