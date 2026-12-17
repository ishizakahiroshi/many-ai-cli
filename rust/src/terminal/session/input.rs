use super::super::input::{InputGuard, split_bracketed_paste_submit};
use super::*;
use crate::approval::{identity, marker, record::confirmed_turn_text};
pub(super) struct SendResult {
    pub sequences: Vec<InputSeq>,
    pub remainder: Vec<u8>,
    pub submit: SubmitReceipt,
    pub error: Option<SessionError>,
}
/// The mark a frame written with `authority` keeps through the reconnect queues
/// (audit C21): its resend passes that authority's check again.
fn input_guard_of(authority: &InputAuthority) -> InputGuard {
    match authority {
        InputAuthority::GuardedInternal => InputGuard::Guarded,
        InputAuthority::InitialPrompt => InputGuard::InitialPrompt,
        _ => InputGuard::Plain,
    }
}
fn authority_of_guard(guard: InputGuard) -> InputAuthority {
    match guard {
        InputGuard::Plain => InputAuthority::Internal,
        InputGuard::Guarded => InputAuthority::GuardedInternal,
        InputGuard::InitialPrompt => InputAuthority::InitialPrompt,
    }
}
struct FrameReservationGuard<'a> {
    engine: &'a SessionEngine,
    reservation: Option<InputReservation>,
}
/// Why a session of `provider` refuses input of this origin, and whether the
/// provider is reached over ACP. A provider that only a person drives takes
/// input from the authenticated dashboard only (typing, an approval button,
/// the person's own approval answer). A `human_only` terminal session also
/// takes its first prompt (`InitialPrompt`): it can only have been started
/// from the signed-in dashboard, so that prompt is what the person typed in
/// the start form. ACP takes none. `None` for every other provider.
fn human_only_input_refusal(
    provider: &str,
    authority: &InputAuthority,
) -> Option<(&'static str, bool)> {
    if matches!(
        authority,
        InputAuthority::Ui(_)
            | InputAuthority::UiApproval { .. }
            | InputAuthority::NativeApproval(_)
    ) {
        return None;
    }
    let (reason, acp) = crate::profile::declared::with_declared(provider, |d| {
        crate::profile::declared::human_only_reason(d)
            .map(|reason| (reason, crate::profile::declared::connects_over_acp(d)))
    })
    .flatten()?;
    (acp || !matches!(authority, InputAuthority::InitialPrompt)).then_some((reason, acp))
}
impl Session {
    fn ui_approval_matches(&self, identity: &CandidateIdentity) -> bool {
        !identity.key.is_empty()
            && identity.source_epoch.0 != 0
            && self
                .approval
                .record()
                .is_some_and(|record| record.data().candidate.same_candidate(identity))
            && !self
                .approval
                .consumed()
                .is_some_and(|answered| answered.same_candidate(identity))
    }
    /// Why `GuardedInternal` input (relay and orchestration text) cannot be
    /// written now, if it cannot (audit U27). An open approval would take its
    /// Enter as the answer. During startup, queued input or a reconnect it would
    /// have to wait in the reconnect queue, which replays without this check.
    ///
    /// Audit N03: a prompt on the screen counts without a record. After the Hub
    /// answers one prompt, the next that reads the same (same question and
    /// options) gets no record, yet it would take the Enter all the same.
    pub(super) fn guarded_input_block(&self) -> Option<&'static str> {
        if let Some(detail) = self.approval_input_block() {
            Some(detail)
        } else if !self.connected
            || self.input.initial_prompt_phase()
            || self.input.pending_len() != 0
            || self.input.resend_len() != 0
        {
            Some(INPUT_NOT_READY)
        } else {
            None
        }
    }
    /// The approval half of `guarded_input_block`: an open approval (with or
    /// without a record) would take the Hub's Enter as its answer. The first
    /// instruction (`InitialPrompt`) checks only this half, because it is the
    /// input the startup gate is waiting for. Audit K14: it skipped the check,
    /// so its paste and Enter could confirm a startup prompt such as a
    /// folder-trust question.
    pub(super) fn approval_input_block(&self) -> Option<&'static str> {
        (self.approval.record().is_some()
            || self.native_prompt_visible
            || self.snapshot.activity.awaiting_approval
            || self.snapshot.activity.awaiting_user)
            .then_some(INPUT_BLOCKED_BY_APPROVAL)
    }
}
impl Drop for FrameReservationGuard<'_> {
    fn drop(&mut self) {
        if let Some(reservation) = self.reservation.take() {
            self.engine.release_frame(reservation);
        }
    }
}
impl SessionEngine {
    /// Why text the Hub types on its own (`GuardedInternal`) would not be
    /// written to this session now: `INPUT_BLOCKED_BY_APPROVAL`,
    /// `INPUT_NOT_READY`, or `None`. For answering a caller before the write is
    /// started; the write itself checks again under the lock.
    pub fn guarded_input_block(&self, binding: SessionBinding) -> Option<&'static str> {
        let mut state = lock(&self.state);
        match state.session(binding) {
            Ok(session) => {
                self.read_unsettled_screen(session);
                session.guarded_input_block()
            }
            Err(_) => Some(INPUT_NOT_READY),
        }
    }
    /// `INPUT_BLOCKED_BY_APPROVAL` while this session shows an approval that
    /// the first instruction's Enter would answer, else `None`. For the
    /// driver's decision before it types; the write checks again under the lock.
    pub fn approval_input_block(&self, binding: SessionBinding) -> Option<&'static str> {
        let mut state = lock(&self.state);
        state.session(binding).ok().and_then(|session| {
            self.read_unsettled_screen(session);
            session.approval_input_block()
        })
    }
    /// Reads a marked, not yet settled screen before the Hub's own text or the
    /// first instruction is checked (audit N1; `Session::read_unsettled_screen`).
    pub(super) fn read_unsettled_screen(&self, session: &mut Session) {
        if session.native_scan_pending && !session.native_prompt_visible {
            let phrases = self.approval_phrases_for(&session.snapshot.provider);
            session.read_unsettled_screen(&phrases);
        }
    }
    pub(super) fn input_ticket(
        &self,
        binding: SessionBinding,
    ) -> Result<lane::Ticket, SessionError> {
        let mut state = lock(&self.state);
        let s = state.session(binding)?;
        Ok(s.input_lane.reserve())
    }
    fn input_valid(
        &self,
        binding: SessionBinding,
        authority: &InputAuthority,
    ) -> Result<(), SessionError> {
        let mut state = lock(&self.state);
        if let InputAuthority::Ui(ui) = authority
            && !state.authorized(*ui)
        {
            return Err(SessionError::AuthenticationExpired);
        }
        let s = state.session(binding)?;
        // A session of a provider reached over ACP takes input only from the
        // authenticated dashboard (a person); never from the Hub's own paths.
        // A `human_only` terminal session is refused its Hub input where it
        // enters (`submit`, by origin), because the dashboard's own typing and
        // the queue it waits in are delivered here as `Internal`; only the
        // Hub's guarded text, which never comes from a person, is refused here
        // as well.
        if let Some((reason, acp)) = human_only_input_refusal(&s.snapshot.provider, authority)
            && (acp || matches!(authority, InputAuthority::GuardedInternal))
        {
            return Err(SessionError::InvalidRequest(reason.into()));
        }
        if !s.connected {
            return Err(SessionError::Transport("wrapper not connected".into()));
        }
        // UiApproval holds an accepted UI-work lease over delivery. Membership
        // may detach while that lease drains; the approval identity must remain
        // valid even for an already accepted, delayed Enter.
        if let InputAuthority::UiApproval { identity, .. } = authority
            && !s.ui_approval_matches(identity)
        {
            return Err(SessionError::StaleBinding);
        }
        if let InputAuthority::NativeApproval(action) = authority
            && !s.approval_action_matches(action)
        {
            return Err(SessionError::StaleBinding);
        }
        if matches!(
            authority,
            InputAuthority::GuardedInternal | InputAuthority::InitialPrompt
        ) {
            self.read_unsettled_screen(s);
        }
        if matches!(authority, InputAuthority::GuardedInternal)
            && let Some(detail) = s.guarded_input_block()
        {
            return Err(SessionError::InvalidRequest(detail.into()));
        }
        if matches!(authority, InputAuthority::InitialPrompt)
            && let Some(detail) = s.approval_input_block()
        {
            return Err(SessionError::InvalidRequest(detail.into()));
        }
        Ok(())
    }
    /// The first instruction's frames (paste, Enter and the extra Enter) are
    /// re-checked under the state lock through the synchronous dispatch, so an
    /// approval that appeared after the driver looked still stops them (K14).
    fn dispatch_initial_prompt(
        &self,
        binding: SessionBinding,
        dispatch: &mut dyn FnMut() -> Result<(), SessionError>,
    ) -> Result<(), SessionError> {
        let mut state = lock(&self.state);
        let session = state.session(binding)?;
        self.read_unsettled_screen(session);
        if let Some(detail) = session.approval_input_block() {
            return Err(SessionError::InvalidRequest(detail.into()));
        }
        let result = dispatch();
        drop(state);
        result
    }
    /// Re-checks under the state lock through the synchronous dispatch, so an
    /// approval recorded meanwhile stops the frame (paste, Enter or its resend).
    fn dispatch_guarded_internal(
        &self,
        binding: SessionBinding,
        dispatch: &mut dyn FnMut() -> Result<(), SessionError>,
    ) -> Result<(), SessionError> {
        let mut state = lock(&self.state);
        let session = state.session(binding)?;
        self.read_unsettled_screen(session);
        if let Some(detail) = session.guarded_input_block() {
            return Err(SessionError::InvalidRequest(detail.into()));
        }
        let result = dispatch();
        drop(state);
        result
    }
    fn dispatch_ui_approval(
        &self,
        binding: SessionBinding,
        authority: &InputAuthority,
        dispatch: &mut dyn FnMut() -> Result<(), SessionError>,
    ) -> Result<(), SessionError> {
        let InputAuthority::UiApproval { identity, .. } = authority else {
            return Err(SessionError::InvalidRequest(
                "missing approval input identity".into(),
            ));
        };
        let mut state = lock(&self.state);
        let session = state.session(binding)?;
        if !session.connected || !session.ui_approval_matches(identity) {
            return Err(SessionError::StaleBinding);
        }
        // Keep this guard through synchronous start_send. Another runtime
        // thread cannot replace the approval between validation and dispatch.
        let result = dispatch();
        drop(state);
        result
    }
    /// Leaves the way to tell the sender of the first instruction that the kept
    /// frame was dropped on a reconnect (audit C21). Called by the delivery driver
    /// once it has returned with the frame still queued.
    pub fn set_initial_prompt_drop_notice(
        &self,
        binding: SessionBinding,
        notice: super::super::input::InitialDropNotice,
    ) {
        let mut state = lock(&self.state);
        if let Ok(s) = state.session(binding) {
            s.input.set_initial_drop_notice(notice);
        }
    }
    fn tell_initial_prompt_dropped(&self, binding: SessionBinding, guard: InputGuard) {
        if guard != InputGuard::InitialPrompt {
            return;
        }
        let notice = {
            let mut state = lock(&self.state);
            state
                .sessions
                .get_mut(&binding.session)
                .filter(|s| s.binding.incarnation == binding.incarnation)
                .and_then(|s| s.input.take_initial_drop_notice())
        };
        if let Some(notice) = notice {
            notice(
                "the first instruction was dropped: an approval prompt was on the screen when the wrapper reconnected"
                    .into(),
            );
        }
    }
    pub(super) async fn write_frame(
        &self,
        binding: SessionBinding,
        bytes: Vec<u8>,
        sequence: Option<InputSeq>,
        authority: &InputAuthority,
    ) -> Result<InputSeq, SessionError> {
        self.input_valid(binding, authority)?;
        let (reservation, frame) = if let Some(seq) = sequence {
            let mut state = lock(&self.state);
            let s = state.session(binding)?;
            let frame = InputFrame { seq, bytes };
            let admitted = s
                .input
                .readmit_with(binding.wrapper, &frame, input_guard_of(authority));
            if !admitted {
                return Err(SessionError::InvalidRequest(
                    "invalid replayed input sequence".into(),
                ));
            }
            (
                InputReservation {
                    binding,
                    sequence: seq,
                },
                frame,
            )
        } else if let InputAuthority::UiApproval { identity, .. } = authority {
            // Validate and reserve the exact frame under the same state lock.
            let mut state = lock(&self.state);
            let s = state.session(binding)?;
            if !s.connected || !s.ui_approval_matches(identity) {
                return Err(SessionError::StaleBinding);
            }
            let frame = s.input.reserve(binding.wrapper, bytes);
            // Approval consent is never replayed without its identity after a
            // disconnect. Keep the sequence/ACK protocol, but do not retain a
            // raw-byte inflight entry that reattach could resend as Internal.
            s.input.release(binding.wrapper, frame.seq);
            (
                InputReservation {
                    binding,
                    sequence: frame.seq,
                },
                frame,
            )
        } else if matches!(
            authority,
            InputAuthority::GuardedInternal | InputAuthority::InitialPrompt
        ) {
            // Kept for resend like any frame, but marked: a resend after a
            // reconnect goes through the same check again (audit N03, and C21
            // for the first instruction, whose Enter must not answer a prompt).
            let mut state = lock(&self.state);
            let s = state.session(binding)?;
            if !s.connected {
                return Err(SessionError::StaleBinding);
            }
            let frame = s
                .input
                .reserve_with(binding.wrapper, bytes, input_guard_of(authority));
            (
                InputReservation {
                    binding,
                    sequence: frame.seq,
                },
                frame,
            )
        } else {
            self.reserve_frame(binding, bytes)?
        };
        let mut guard = FrameReservationGuard {
            engine: self,
            reservation: Some(reservation),
        };
        let message = proto::Message {
            r#type: "pty_input".into(),
            session_id: binding.session.0,
            data: frame.bytes,
            input_seq: frame.seq.0,
            ..Default::default()
        };
        let result = if matches!(authority, InputAuthority::UiApproval { .. }) {
            self.transport
                .send_guarded(
                    binding,
                    message,
                    Box::new(move |dispatch| {
                        self.dispatch_ui_approval(binding, authority, dispatch)
                    }),
                )
                .await
        } else if matches!(authority, InputAuthority::GuardedInternal) {
            self.transport
                .send_guarded(
                    binding,
                    message,
                    Box::new(move |dispatch| self.dispatch_guarded_internal(binding, dispatch)),
                )
                .await
        } else if matches!(authority, InputAuthority::InitialPrompt) {
            self.transport
                .send_guarded(
                    binding,
                    message,
                    Box::new(move |dispatch| self.dispatch_initial_prompt(binding, dispatch)),
                )
                .await
        } else {
            self.transport.send(binding, message).await
        };
        result?;
        guard.reservation = None;
        Ok(frame.seq)
    }
    async fn settle(
        &self,
        binding: SessionBinding,
        authority: &InputAuthority,
        cancel: &TaskCancellation,
    ) -> Result<(), SessionError> {
        let provider = {
            let mut state = lock(&self.state);
            state.session(binding)?.snapshot.provider.clone()
        };
        let t = self.options.submit_timing;
        let minimum = if crate::profile::declared::slow_paste(&provider) {
            t.slow_minimum
        } else {
            t.minimum
        };
        let start = tokio::time::Instant::now();
        loop {
            self.input_valid(binding, authority)?;
            if cancel.token().is_cancelled() {
                return Err(SessionError::Cancelled);
            }
            let elapsed = start.elapsed();
            if elapsed >= t.maximum {
                return Ok(());
            }
            let quiet = {
                let mut state = lock(&self.state);
                state.session(binding)?.last_output.is_none_or(|at| {
                    Timestamp::now().duration_since(at).unwrap_or_default() >= t.idle_settle
                })
            };
            if elapsed >= minimum && quiet {
                return Ok(());
            }
            tokio::select! {biased;_=cancel.token().cancelled()=>return Err(SessionError::Cancelled),_=tokio::time::sleep(t.poll.max(Duration::from_millis(1)))=>{}}
        }
    }
    async fn output_after(
        &self,
        binding: SessionBinding,
        generation: u64,
        authority: &InputAuthority,
        cancel: &TaskCancellation,
    ) -> Result<bool, SessionError> {
        let until = tokio::time::Instant::now() + self.options.submit_timing.confirm_window;
        loop {
            self.input_valid(binding, authority)?;
            if cancel.token().is_cancelled() {
                return Err(SessionError::Cancelled);
            }
            if lock(&self.state)
                .sessions
                .get(&binding.session)
                .is_some_and(|s| s.output_generation != generation)
            {
                return Ok(true);
            }
            if tokio::time::Instant::now() >= until {
                return Ok(false);
            }
            tokio::select! {biased;_=cancel.token().cancelled()=>return Err(SessionError::Cancelled),_=tokio::time::sleep(self.options.submit_timing.poll.max(Duration::from_millis(1)))=>{}}
        }
    }
    fn restore_awaiting_submit_enter(&self, binding: SessionBinding) {
        let mut state = lock(&self.state);
        if let Some(session) = state
            .sessions
            .get_mut(&binding.session)
            .filter(|session| session.binding.incarnation == binding.incarnation)
        {
            session.awaiting_submit_enter = true;
        }
    }
    pub(super) async fn send_combined(
        &self,
        binding: SessionBinding,
        bytes: Vec<u8>,
        authority: &InputAuthority,
        cancel: &TaskCancellation,
    ) -> SendResult {
        let mut result = SendResult {
            sequences: Vec::new(),
            remainder: bytes.clone(),
            submit: SubmitReceipt::NotRequested,
            error: None,
        };
        let (first, delayed) = split_bracketed_paste_submit(&bytes);
        let awaiting = {
            let mut state = lock(&self.state);
            match state.session(binding) {
                Ok(s) => std::mem::take(&mut s.awaiting_submit_enter),
                Err(e) => {
                    result.error = Some(e);
                    return result;
                }
            }
        };
        let split_enter = awaiting && delayed.is_empty() && first == b"\r";
        if split_enter && let Err(e) = self.settle(binding, authority, cancel).await {
            self.restore_awaiting_submit_enter(binding);
            result.error = Some(e);
            return result;
        }
        if cancel.token().is_cancelled() {
            if split_enter {
                self.restore_awaiting_submit_enter(binding);
            }
            result.error = Some(SessionError::Cancelled);
            return result;
        }
        match self
            .write_frame(binding, first.to_vec(), None, authority)
            .await
        {
            Ok(seq) => result.sequences.push(seq),
            Err(e) => {
                if split_enter {
                    self.restore_awaiting_submit_enter(binding);
                }
                result.error = Some(e);
                return result;
            }
        }
        result.remainder = delayed.to_vec();
        if delayed.is_empty() && !split_enter {
            if first.ends_with(b"\x1b[201~") {
                let mut state = lock(&self.state);
                if let Ok(s) = state.session(binding) {
                    s.awaiting_submit_enter = true;
                }
                result.submit = SubmitReceipt::PendingEnter;
            }
            return result;
        }
        if !delayed.is_empty() {
            if let Err(e) = self.settle(binding, authority, cancel).await {
                result.error = Some(e);
                return result;
            }
            match self
                .write_frame(binding, delayed.to_vec(), None, authority)
                .await
            {
                Ok(seq) => result.sequences.push(seq),
                Err(e) => {
                    result.error = Some(e);
                    return result;
                }
            }
        }
        result.remainder.clear();
        result.submit = SubmitReceipt::EnterWritten;
        // Only a complete lack of newer output permits one extra Enter. Never
        // resend the pasted body and never redirect to a replacement wrapper.
        let generation = lock(&self.state)
            .sessions
            .get(&binding.session)
            .map(|s| s.output_generation)
            .unwrap_or(0);
        match self
            .output_after(binding, generation, authority, cancel)
            .await
        {
            Ok(true) => {
                result.submit = SubmitReceipt::OutputObserved;
                return result;
            }
            Err(e) => {
                result.error = Some(e);
                return result;
            }
            Ok(false) => {}
        }
        match self
            .write_frame(binding, b"\r".to_vec(), None, authority)
            .await
        {
            Ok(seq) => result.sequences.push(seq),
            Err(e) => {
                result.error = Some(e);
                return result;
            }
        }
        let generation = lock(&self.state)
            .sessions
            .get(&binding.session)
            .map(|s| s.output_generation)
            .unwrap_or(0);
        result.submit = match self
            .output_after(binding, generation, authority, cancel)
            .await
        {
            Ok(true) => SubmitReceipt::OutputObserved,
            Ok(false) => SubmitReceipt::UnconfirmedAfterRetry,
            Err(e) => {
                result.error = Some(e);
                SubmitReceipt::EnterWritten
            }
        };
        result
    }
    fn submitted_effects(
        &self,
        binding: SessionBinding,
        request: &InputRequest,
        now: Timestamp,
    ) -> Result<(CoreEffects, CoreEffects), SessionError> {
        let mut state = lock(&self.state);
        let s = state.session(binding)?;
        // Checked under the same lock that would close an open approval as a new
        // turn below: orchestration text must neither answer nor dismiss it.
        if matches!(
            request.authority,
            InputAuthority::GuardedInternal | InputAuthority::InitialPrompt
        ) {
            self.read_unsettled_screen(s);
        }
        if matches!(request.authority, InputAuthority::GuardedInternal)
            && let Some(detail) = s.guarded_input_block()
        {
            return Err(SessionError::InvalidRequest(detail.into()));
        }
        // The first instruction must not close an open approval as a new turn
        // either (K14); only the approval half applies to it.
        if matches!(request.authority, InputAuthority::InitialPrompt)
            && let Some(detail) = s.approval_input_block()
        {
            return Err(SessionError::InvalidRequest(detail.into()));
        }
        let mut effects = CoreEffects::default();
        let mut post = CoreEffects::default();
        let mut summary_update = None;
        let mut title_meta = None;
        // A person may already be typing an answer, including an incomplete
        // one. Never append a remote answer to those bytes.
        if request.authority.ui_binding().is_some() && !request.bytes.is_empty() {
            s.retire_iris_confirmation();
        }
        let raw = proto::wire::go_utf8_lossy(&request.bytes);
        if let Some(text) = confirmed_turn_text(&raw) {
            if request.authority.ui_binding().is_some() {
                s.completion.discard_text_question();
                if starts_another_conversation(&text) {
                    s.marker_source.conversation_switched();
                }
                if text == "/clear" {
                    s.snapshot.first_message.clear();
                    s.snapshot.last_message.clear();
                } else {
                    s.completion.user_turn();
                    if s.subagents
                        .as_ref()
                        .is_none_or(|tree| !tree.nodes.iter().any(|n| n.state == "running"))
                    {
                        s.observer_turn_started_at = now;
                    }
                    let latest = marker::extract_vt(&s.vt).map(|m| {
                        identity::marker_candidate(
                            &s.snapshot.provider,
                            &m.block,
                            s.approval.epoch(),
                        )
                    });
                    s.approval.user_turn_boundary(latest.as_ref());
                    let masked = mask_secrets(&text);
                    if s.snapshot.first_message.is_empty() {
                        s.snapshot.first_message = masked.clone();
                        if s.snapshot.auto_title.is_empty() {
                            s.snapshot.auto_title = auto_title(&masked);
                            title_meta = Some(s.card_meta());
                        }
                    }
                    if !text.bytes().all(|b| b.is_ascii_digit()) {
                        s.snapshot.last_message = masked;
                    }
                    s.replay.append(USER_TURN_MARKER);
                    effects
                        .0
                        .push(CoreEffect::Notify(CoreEvent::GitTurnCapture {
                            binding,
                            started_at: timestamp(now)?,
                            ended_at: None,
                        }));
                    effects.0.push(CoreEffect::Broadcast(proto::Message {
                        r#type: "pty_data".into(),
                        session_id: binding.session.0,
                        data: USER_TURN_MARKER.into(),
                        ..Default::default()
                    }));
                    effects.0.push(CoreEffect::Broadcast(proto::Message {
                        r#type: "user_turn_started".into(),
                        session_id: binding.session.0,
                        approval_source_epoch: s.approval.epoch().0,
                        ..Default::default()
                    }));
                }
                summary_update = Some(if text == "/clear" {
                    s.short_update()
                } else {
                    s.summary_update(true)
                });
            }
            if !matches!(
                request.authority,
                InputAuthority::NativeApproval(_) | InputAuthority::UiApproval { .. }
            ) {
                let closure = s.approval.submitted_turn(&text, now);
                if !closure.0.is_empty() {
                    effects.0.extend(closure.0);
                    if let Some(update) = s.refresh_approval_activity(now) {
                        effects.0.push(CoreEffect::Broadcast(update));
                    }
                }
            }
        }
        if request.authority.ui_binding().is_some() {
            post.0.push(history(
                binding.session,
                now,
                "user_input",
                object(serde_json::json!({"text":mask_secrets(&raw)})),
            )?);
        }
        if let Some(update) = summary_update {
            post.0.push(CoreEffect::Broadcast(update));
        }
        if let Some(meta) = title_meta {
            post.0
                .push(CoreEffect::Persist(PersistenceEffect::CardMetaBestEffort {
                    session: binding.session,
                    meta,
                }));
        }
        Ok((state.route(effects), post))
    }
    async fn finish_submitted_effects(&self, binding: SessionBinding, effects: CoreEffects) {
        let effects = {
            let mut state = lock(&self.state);
            if state
                .sessions
                .get(&binding.session)
                .is_none_or(|s| s.binding.incarnation != binding.incarnation)
            {
                return;
            }
            state.route(effects)
        };
        if let Err(error) = self.apply_effects(effects).await {
            self.warn("post-input effects", &error);
        }
    }
    fn finish_ui_approval(
        &self,
        binding: SessionBinding,
        identity: &CandidateIdentity,
        text: &str,
        now: Timestamp,
    ) -> CoreEffects {
        let mut state = lock(&self.state);
        let Ok(s) = state.session(binding) else {
            return CoreEffects::default();
        };
        if !s.ui_approval_matches(identity) {
            return CoreEffects::default();
        }
        let consumed = s
            .approval
            .record()
            .expect("checked approval record")
            .data()
            .candidate
            .clone();
        s.approval.mark_consumed(consumed);
        // Audit C27: the transcript read belonged to the prompt just answered.
        s.pending_shell = None;
        // Match the UI consume policy, including its bounded answer text;
        // native action commits have a separate untruncated-answer contract.
        let mut effects = s.approval.close(ApprovalCloseReason::Answered, text, now);
        if let Some(update) = s.refresh_approval_activity(now) {
            effects.0.push(CoreEffect::Broadcast(update));
        }
        state.route(effects)
    }
    /// Read the canonical input gate for this exact wrapper incarnation.
    /// Observing an expired gate does not clear or otherwise mutate it.
    pub fn initial_gate_pending(
        &self,
        binding: SessionBinding,
        now: Timestamp,
    ) -> Result<bool, SessionError> {
        timestamp(now)?;
        let state = lock(&self.state);
        let session = state
            .sessions
            .get(&binding.session)
            .ok_or(SessionError::NotFound(binding.session))?;
        if session.binding != binding || !session.connected {
            return Err(SessionError::StaleBinding);
        }
        Ok(session.input.gated(now))
    }
    pub fn set_initial_gate(
        &self,
        binding: SessionBinding,
        now: Timestamp,
    ) -> Result<(), SessionError> {
        lock(&self.state)
            .session(binding)?
            .input
            .set_initial_gate(now);
        Ok(())
    }
}
impl InputQueue for SessionEngine {
    fn submit<'a>(
        &'a self,
        binding: SessionBinding,
        request: InputRequest,
        now: Timestamp,
        cancel: &'a TaskCancellation,
    ) -> CoreFuture<'a, InputReceipt> {
        // Reserve at invocation, not first poll (the transport may spawn futures).
        let enqueued_at = tokio::time::Instant::now();
        let ticket = self.input_ticket(binding);
        Box::pin(async move {
            let mut receipt = InputReceipt {
                binding,
                disposition: InputDisposition::StaleBinding,
                submit: SubmitReceipt::NotRequested,
            };
            let ticket = match ticket {
                Ok(t) => t,
                Err(SessionError::NotFound(_)) => {
                    receipt.disposition = InputDisposition::MissingSession;
                    return receipt;
                }
                Err(_) => return receipt,
            };
            if !ticket.wait(cancel).await {
                receipt.disposition = InputDisposition::Failed {
                    unsent_remainder: request.bytes,
                    detail: "cancelled".into(),
                };
                return receipt;
            }
            // A `human_only` terminal session takes no input from the Hub's own
            // paths. Refused here, by the input's origin, before it could touch
            // the session's turn state, wait in its queue or be held for a
            // retry (the dashboard's typing is delivered onward as `Internal`,
            // so the delivery check cannot tell the two apart). An ACP session
            // keeps its check at delivery (`input_valid`), as before.
            let provider = lock(&self.state)
                .sessions
                .get(&binding.session)
                .filter(|s| s.binding == binding)
                .map(|s| s.snapshot.provider.clone());
            if let Some((reason, false)) = provider
                .as_deref()
                .and_then(|provider| human_only_input_refusal(provider, &request.authority))
            {
                receipt.disposition = InputDisposition::Failed {
                    unsent_remainder: request.bytes,
                    detail: reason.into(),
                };
                return receipt;
            }
            let now = now.checked_add(enqueued_at.elapsed()).unwrap_or(now);
            // Go holds an authorization read guard over accepted handleInput,
            // including persistence/Git capture and deferred Enter. Revocation
            // removes membership immediately but drains this guard before ACK.
            let _accepted_ui = if let Some(ui) = request.authority.ui_binding() {
                match self.authorize_ui_work(ui) {
                    Ok(guard) => Some(guard),
                    Err(_) => {
                        receipt.disposition = InputDisposition::AuthenticationExpired;
                        return receipt;
                    }
                }
            } else {
                None
            };
            // The ticket may have waited while a different UI answered or
            // replaced the approval. Reject before applying user-turn effects.
            if let InputAuthority::UiApproval { .. } = &request.authority {
                if self.input_valid(binding, &request.authority).is_err() {
                    return receipt;
                }
                let mut state = lock(&self.state);
                let Ok(s) = state.session(binding) else {
                    return receipt;
                };
                // Deferred byte queues do not carry approval identities. A
                // guarded answer must never be replayed later as free text.
                if s.input.gated(now) || s.input.pending_len() > 0 {
                    return receipt;
                }
            }
            let delivery_authority = if matches!(request.authority, InputAuthority::Ui(_)) {
                InputAuthority::Internal
            } else {
                request.authority.clone()
            };
            let (effects, post_effects) = match self.submitted_effects(binding, &request, now) {
                Ok(e) => e,
                Err(SessionError::AuthenticationExpired) => {
                    receipt.disposition = InputDisposition::AuthenticationExpired;
                    return receipt;
                }
                Err(SessionError::InvalidRequest(detail)) if guarded_input_held(&detail) => {
                    receipt.disposition = InputDisposition::Failed {
                        unsent_remainder: request.bytes,
                        detail,
                    };
                    return receipt;
                }
                Err(_) => return receipt,
            };
            if let Err(error) = self.apply_effects(effects).await {
                receipt.disposition = InputDisposition::Failed {
                    unsent_remainder: request.bytes,
                    detail: format!("input effects failed: {error:?}"),
                };
                return receipt;
            }
            let deferred = {
                let mut state = lock(&self.state);
                let s = match state.session(binding) {
                    Ok(s) => s,
                    Err(_) => return receipt,
                };
                let bypass = matches!(request.authority, InputAuthority::InitialPrompt);
                if (!bypass && (s.input.gated(now) || s.input.pending_len() > 0)) || !s.connected {
                    if matches!(request.authority, InputAuthority::UiApproval { .. }) {
                        return receipt;
                    }
                    // Checked above; a reconnect since then must not queue it.
                    if matches!(request.authority, InputAuthority::GuardedInternal) {
                        receipt.disposition = InputDisposition::Failed {
                            unsent_remainder: request.bytes.clone(),
                            detail: INPUT_NOT_READY.into(),
                        };
                        return receipt;
                    }
                    let reason = if s.input.initial_prompt_phase() {
                        DeferredReason::InitialPrompt
                    } else {
                        DeferredReason::Wrapper
                    };
                    // The mark stays with the bytes: the flush after a reconnect
                    // sends the first instruction only through its own check (C21).
                    let dropped_oldest = s
                        .input
                        .enqueue_with(request.bytes.clone(), input_guard_of(&request.authority));
                    Some((reason, dropped_oldest))
                } else {
                    None
                }
            };
            if let Some((reason, dropped_oldest)) = deferred {
                receipt.disposition = InputDisposition::Deferred {
                    reason,
                    dropped_oldest,
                };
                let effects = self.broadcast_ui(deferred_message(binding.session, reason));
                if let Err(e) = self.apply_effects(effects).await {
                    self.warn("deferred input notice", &e);
                }
                self.finish_submitted_effects(binding, post_effects).await;
                return receipt;
            }
            let result = self
                .send_combined(binding, request.bytes.clone(), &delivery_authority, cancel)
                .await;
            if result.error.is_none()
                && result.remainder.is_empty()
                && !result.sequences.is_empty()
                && !request.bytes.ends_with(b"\x1b[201~")
                && let InputAuthority::UiApproval {
                    identity, answer, ..
                } = &request.authority
            {
                // A bracketed body keeps its record until the guarded Enter.
                // The frontend sends no separate approval_consumed for these
                // inputs, so it cannot close its own record ahead of delivery.
                let effects = self.finish_ui_approval(binding, identity, answer, now);
                if let Err(error) = self.apply_effects(effects).await {
                    self.warn("approval input completion", &error);
                }
            }
            receipt.submit = result.submit;
            if matches!(request.authority, InputAuthority::UiApproval { .. })
                && matches!(result.error, Some(SessionError::StaleBinding))
                && let Ok(session) = lock(&self.state).session(binding)
            {
                session.awaiting_submit_enter = false;
            }
            if !result.remainder.is_empty() {
                let held = match &result.error {
                    Some(SessionError::InvalidRequest(detail)) if guarded_input_held(detail) => {
                        Some(detail.clone())
                    }
                    _ => None,
                };
                // Revoked/cancelled work is never silently resurrected on reconnect,
                // and orchestration text or a first instruction stopped by an
                // approval is never replayed later without that check (the
                // caller retries or reports instead; K14).
                if !matches!(
                    request.authority,
                    InputAuthority::UiApproval { .. } | InputAuthority::GuardedInternal
                ) && !matches!(
                    result.error,
                    Some(SessionError::AuthenticationExpired | SessionError::Cancelled)
                ) && held.is_none()
                {
                    let mut state = lock(&self.state);
                    if let Some(s) = state
                        .sessions
                        .get_mut(&binding.session)
                        .filter(|s| s.binding.incarnation == binding.incarnation)
                    {
                        if matches!(request.authority, InputAuthority::InitialPrompt) {
                            s.input.requeue_front_marked([(
                                result.remainder.clone(),
                                InputGuard::InitialPrompt,
                            )]);
                        } else {
                            s.input.enqueue(result.remainder.clone());
                        }
                    }
                }
                let queued = held.is_none();
                receipt.disposition = InputDisposition::Failed {
                    unsent_remainder: result.remainder,
                    detail: held.unwrap_or_else(|| format!("{:?}", result.error)),
                };
                // Guarded text and held input are never queued, so there is no
                // "deferred" notice.
                if !matches!(request.authority, InputAuthority::GuardedInternal) && queued {
                    let effects = self
                        .broadcast_ui(deferred_message(binding.session, DeferredReason::Wrapper));
                    if let Err(e) = self.apply_effects(effects).await {
                        self.warn("deferred input notice", &e);
                    }
                }
            } else {
                receipt.disposition = InputDisposition::TransportWritten {
                    sequences: result.sequences,
                };
            }
            self.finish_submitted_effects(binding, post_effects).await;
            receipt
        })
    }
    fn reserve_frame(
        &self,
        binding: SessionBinding,
        bytes: Vec<u8>,
    ) -> Result<(InputReservation, InputFrame), SessionError> {
        let mut state = lock(&self.state);
        let s = state.session(binding)?;
        if !s.connected {
            return Err(SessionError::StaleBinding);
        }
        let frame = s.input.reserve(binding.wrapper, bytes);
        Ok((
            InputReservation {
                binding,
                sequence: frame.seq,
            },
            frame,
        ))
    }
    fn release_frame(&self, reservation: InputReservation) {
        let mut state = lock(&self.state);
        if let Some(s) = state
            .sessions
            .get_mut(&reservation.binding.session)
            .filter(|s| s.binding.incarnation == reservation.binding.incarnation)
        {
            s.input
                .release(reservation.binding.wrapper, reservation.sequence);
        }
    }
    fn acknowledge(&self, binding: SessionBinding, seq: InputSeq) -> AckDisposition {
        let mut state = lock(&self.state);
        let Some(s) = state
            .sessions
            .get_mut(&binding.session)
            .filter(|s| s.binding.incarnation == binding.incarnation)
        else {
            return AckDisposition::MissingSession;
        };
        if s.binding == binding
            && s.iris_ack.as_ref().is_some_and(|(sent, _)| *sent == seq)
            && let Some((_, ack)) = s.iris_ack.take()
        {
            let _ = ack.send(());
        }
        s.input.acknowledge(binding.wrapper, seq)
    }
    fn transport_failed(&self, binding: SessionBinding, now: Timestamp) -> CoreEffects {
        self.disconnected(binding, now).unwrap_or_default()
    }
    fn flush<'a>(
        &'a self,
        binding: SessionBinding,
        cancel: &'a TaskCancellation,
    ) -> CoreFuture<'a, CoreEffects> {
        let ticket = self.input_ticket(binding);
        Box::pin(async move {
            let Ok(ticket) = ticket else {
                return CoreEffects::default();
            };
            if !ticket.wait(cancel).await {
                return CoreEffects::default();
            }
            let (pending, resend) = {
                let mut state = lock(&self.state);
                let Ok(s) = state.session(binding) else {
                    return CoreEffects::default();
                };
                if !s.connected || s.input.gated(Timestamp::now()) {
                    return CoreEffects::default();
                }
                (s.input.take_pending_marked(), s.input.take_resend_with())
            };
            for (i, (frame, guard)) in resend.iter().enumerate() {
                // Text the Hub typed on its own (`GuardedInternal`) and the first
                // instruction (`InitialPrompt`) are resent only through their own
                // check: an approval that appeared while the wrapper was away
                // must not take their Enter (audit N03, C21).
                let marked = *guard != InputGuard::Plain;
                let authority = authority_of_guard(*guard);
                let written = if cancel.token().is_cancelled() {
                    Err(SessionError::Cancelled)
                } else {
                    self.write_frame(binding, frame.bytes.clone(), Some(frame.seq), &authority)
                        .await
                };
                match written {
                    Ok(_) => {}
                    // A prompt on the screen: dropped, not held. Holding it
                    // would keep every later guarded input and this queue
                    // waiting for another reconnect, and the prompt may never
                    // go. Its sender already took it as written and has no
                    // way to hear of this, so the warning is the only trace.
                    // Not ready yet (e.g. the initial prompt still running) is
                    // kept with its mark below: the flush after that phase
                    // sends it.
                    Err(SessionError::InvalidRequest(detail))
                        if marked && detail == INPUT_BLOCKED_BY_APPROVAL =>
                    {
                        self.warn(
                            "guarded input resend",
                            &SessionError::InvalidRequest(detail),
                        );
                        self.tell_initial_prompt_dropped(binding, *guard);
                    }
                    Err(_) => {
                        let mut state = lock(&self.state);
                        if let Some(s) = state
                            .sessions
                            .get_mut(&binding.session)
                            .filter(|s| s.binding.incarnation == binding.incarnation)
                        {
                            s.input.requeue_resend_with(resend[i..].iter().cloned());
                            s.input.requeue_front_marked(pending);
                        }
                        return CoreEffects::default();
                    }
                }
            }
            for (i, (bytes, guard)) in pending.iter().enumerate() {
                let result = self
                    .send_combined(binding, bytes.clone(), &authority_of_guard(*guard), cancel)
                    .await;
                if !result.remainder.is_empty() {
                    // The first instruction stopped by a prompt on the screen is
                    // dropped, as a guarded resend is (it would otherwise hold
                    // every later input behind it); anything else is kept, with
                    // its mark.
                    let blocked = matches!(
                        &result.error,
                        Some(SessionError::InvalidRequest(detail))
                            if *guard != InputGuard::Plain && detail == INPUT_BLOCKED_BY_APPROVAL
                    );
                    if blocked {
                        self.warn(
                            "guarded input resend",
                            &SessionError::InvalidRequest(INPUT_BLOCKED_BY_APPROVAL.into()),
                        );
                        self.tell_initial_prompt_dropped(binding, *guard);
                    }
                    let mut state = lock(&self.state);
                    if let Some(s) = state
                        .sessions
                        .get_mut(&binding.session)
                        .filter(|s| s.binding.incarnation == binding.incarnation)
                    {
                        let rest = pending[i + 1..].iter().cloned();
                        if blocked {
                            s.input.requeue_front_marked(rest);
                        } else {
                            s.input.requeue_front_marked(
                                std::iter::once((result.remainder, *guard)).chain(rest),
                            );
                        }
                    }
                    break;
                }
            }
            CoreEffects::default()
        })
    }
    fn clear_initial_gate(&self, id: LiveSessionId) -> CoreEffects {
        let mut state = lock(&self.state);
        if let Some(s) = state.sessions.get_mut(&id) {
            s.input.clear_initial_gate();
        }
        CoreEffects::default()
    }
}
fn deferred_message(id: LiveSessionId, reason: DeferredReason) -> proto::Message {
    proto::Message {
        r#type: "input_deferred".into(),
        session_id: id.0,
        reason: match reason {
            DeferredReason::InitialPrompt => "initial_prompt",
            DeferredReason::Wrapper => "wrapper",
        }
        .into(),
        ..Default::default()
    }
}
/// The commands with which the person starts or picks another conversation in
/// the same CLI (R5): the transcript followed so far stops being the source.
fn starts_another_conversation(text: &str) -> bool {
    matches!(
        text.split_whitespace().next(),
        Some("/clear" | "/new" | "/resume")
    )
}
fn auto_title(text: &str) -> String {
    use regex::Regex;
    use std::sync::LazyLock;
    static PATTERNS: LazyLock<[Regex; 5]> = LazyLock::new(|| {
        [
            r"^```(?:[A-Za-z0-9_+#.-]+)?(?-u:\s)*",
            r"^[A-Za-z]:[\\/][^\t\n\f\r ]+",
            r"^/(?:[^/\t\n\f\r ]+/)+[^/\t\n\f\r ]*",
            r"(?i)^https?://[^\t\n\f\r ]+",
            r"^@[^\t\n\f\r ]+",
        ]
        .map(|s| Regex::new(s).expect("baseline auto title regex"))
    });
    let normalized = text
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let mut candidate = normalized.clone();
    loop {
        candidate = candidate.trim().into();
        let Some((i, m)) = PATTERNS
            .iter()
            .enumerate()
            .find_map(|(i, r)| r.find(&candidate).map(|m| (i, m)))
        else {
            break;
        };
        let matched = m.as_str().to_owned();
        let rest = candidate[m.end()..].trim();
        candidate = if matches!(i, 1 | 2) && !rest.is_empty() {
            format!(
                "{} {}",
                matched.rsplit(['/', '\\']).next().unwrap_or_default(),
                rest
            )
        } else {
            rest.into()
        };
    }
    candidate = candidate.trim_end_matches("```").trim().into();
    if candidate.is_empty() {
        candidate = normalized;
    }
    candidate.chars().take(40).collect()
}
