//! Actionable board notices keep their own FIFO remainder. They never enter
//! reconnect input queues, which cannot recheck approval or composer readiness.
//! A notice carries its own Enter, so it is written as `GuardedInternal` and is
//! held while a prompt is on the screen, recorded or not (audit N03).
use super::*;

pub enum BoardEventWrite {
    Written,
    Blocked,
    BlockedByApproval,
    Failed {
        remainder: Vec<u8>,
        error: SessionError,
    },
}
impl SessionEngine {
    /// Routes a non-blocking session notice to attached UI clients so held or
    /// dropped automated input never disappears into stderr logs alone (A1).
    pub fn broadcast_session_notice(
        &self,
        session: LiveSessionId,
        reason: &str,
        text: String,
    ) -> CoreEffects {
        let mut state = lock(&self.state);
        state.route(CoreEffects(vec![CoreEffect::Broadcast(proto::Message {
            r#type: "session_notice".into(),
            session_id: session.0,
            reason: reason.into(),
            text,
            ..Default::default()
        })]))
    }
    pub fn board_notice_output_idle(&self, binding: SessionBinding) -> Result<bool, SessionError> {
        let mut state = lock(&self.state);
        let session = state.session(binding)?;
        Ok(session.snapshot.parent_session_id.0 == 0
            && !session.snapshot.orchestration_id.0.is_empty()
            && !session.input.initial_prompt_phase()
            && !session.snapshot.activity.awaiting_user
            && session.snapshot.activity.is_idle())
    }
    pub fn mark_orchestration_child_state(
        &self,
        binding: SessionBinding,
        declared: &str,
        now: Timestamp,
    ) -> Result<CoreEffects, SessionError> {
        let mut state = lock(&self.state);
        let session = state.session(binding)?;
        if session.snapshot.state == declared {
            return Ok(CoreEffects::default());
        }
        session.snapshot.state = declared.to_owned();
        let effects = CoreEffects(vec![
            CoreEffect::Broadcast(session.update_message()),
            CoreEffect::Persist(PersistenceEffect::SessionState {
                session: binding.session,
                state: declared.to_owned(),
                last_output_at: session.snapshot.last_output_at.clone(),
            }),
        ]);
        let _ = now;
        Ok(state.route(effects))
    }
    pub fn deliver_board_event<'a>(
        &'a self,
        binding: SessionBinding,
        orchestration: &'a OrchestrationId,
        bytes: Vec<u8>,
        cancel: &'a TaskCancellation,
    ) -> CoreFuture<'a, BoardEventWrite> {
        let ticket = self.input_ticket(binding);
        Box::pin(async move {
            let ticket = match ticket {
                Ok(ticket) => ticket,
                Err(error) => {
                    return BoardEventWrite::Failed {
                        remainder: bytes,
                        error,
                    };
                }
            };
            if !ticket.wait(cancel).await {
                return BoardEventWrite::Failed {
                    remainder: bytes,
                    error: SessionError::Cancelled,
                };
            }
            {
                let mut state = lock(&self.state);
                let session = match state.session(binding) {
                    Ok(session) => session,
                    Err(error) => {
                        return BoardEventWrite::Failed {
                            remainder: bytes,
                            error,
                        };
                    }
                };
                // `guarded_input_block` also counts a prompt on the screen that
                // has no record (audit N03): the notice's Enter would answer it.
                // A screen not yet settled is read first (audit N1).
                self.read_unsettled_screen(session);
                if session.snapshot.parent_session_id.0 != 0
                    || session.snapshot.orchestration_id != *orchestration
                {
                    return BoardEventWrite::Blocked;
                }
                if let Some(block_reason) = session.guarded_input_block() {
                    return if block_reason == INPUT_BLOCKED_BY_APPROVAL {
                        BoardEventWrite::BlockedByApproval
                    } else {
                        BoardEventWrite::Blocked
                    };
                }
                if session.input.gated(Timestamp::now()) || !session.snapshot.activity.is_idle() {
                    return BoardEventWrite::Blocked;
                }
                if session.snapshot.provider == "codex" {
                    let lines = session.vt.lines();
                    let screen: String = lines
                        .concat()
                        .chars()
                        .filter(|c| !c.is_whitespace())
                        .collect();
                    if screen.contains("Sidefrommainthread")
                        || crate::orchestration::initial_prompt::screen_blocker(
                            &crate::orchestration::initial_prompt::ScreenSignals::builtin("codex"),
                            &lines,
                        )
                        .is_some()
                        || !screen.contains("AskCodextodoanything")
                    {
                        return BoardEventWrite::Blocked;
                    }
                }
            }
            // Go sends this one already framed <=4096-byte notice together;
            // unlike user submits it does not settle/retry a second Enter.
            // GuardedInternal checks again under the lock at dispatch, so a
            // prompt drawn since the checks above holds the whole frame.
            match self
                .write_frame(
                    binding,
                    bytes.clone(),
                    None,
                    &InputAuthority::GuardedInternal,
                )
                .await
            {
                Ok(_) => BoardEventWrite::Written,
                Err(SessionError::InvalidRequest(detail)) if guarded_input_held(&detail) => {
                    if detail == INPUT_BLOCKED_BY_APPROVAL {
                        BoardEventWrite::BlockedByApproval
                    } else {
                        BoardEventWrite::Blocked
                    }
                }
                Err(error) => BoardEventWrite::Failed {
                    remainder: bytes,
                    error,
                },
            }
        })
    }
}
