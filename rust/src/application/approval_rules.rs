//! Source automatic approval runtime, sharing the persisted policy with batch HTTP.
use super::event_observer::EventWarning;
use crate::{
    approval::{
        approve_all::{self, ApproveAll},
        policy::{Decision, PolicyStore},
        shell_authority::CommandAuthority,
    },
    config::{ConfigStore, RuntimePaths},
    hub::task_owner::HubTaskHandle,
    proto::{
        self,
        core::*,
        time::{Timestamp, format_go_rfc3339_layout},
    },
    storage::mask_secrets,
    terminal::session::{LiveApproveAll, SessionEngine},
};
use serde::Serialize;
use std::{
    collections::VecDeque,
    io,
    sync::{Arc, Mutex, OnceLock, Weak},
};

#[derive(Clone, Serialize)]
pub struct Candidate {
    pub at: String,
    pub session_id: i64,
    pub provider: String,
    pub cwd: String,
    pub summary: proto::ApprovalSummary,
    pub decision: Decision,
}
#[cfg(test)]
mod tests;
#[derive(Serialize)]
pub struct AuditRecord {
    pub timestamp: String,
    pub session_id: i64,
    pub provider: String,
    pub rule_id: String,
    pub command: String,
    pub risk: String,
}
/// A real rotating writer is required; absence must never discard the audit.
pub type AuditWriter = Arc<dyn Fn(&AuditRecord) -> io::Result<()> + Send + Sync>;
/// Broadcast when an "approve all" switch changes; dashboards read the state again.
pub const APPROVE_ALL_CHANGED: &str = "approve_all_changed";
fn approve_all_decision(summary: &proto::ApprovalSummary, unbacked: bool) -> Decision {
    let (allowed, reason) = if summary.risk == "high" {
        (false, "危険度が high の確認は、全部承認でも人が答えます")
    } else if unbacked {
        // Audit N2a (2026-12-16): numbered options drawn by text on the
        // screen (the model's words, a file being shown) are not the CLI's.
        (
            false,
            "AI CLI の記録に答えを待つ呼び出しが無いため、全部承認でも人が答えます",
        )
    } else {
        (true, "全部承認がオンです")
    };
    Decision {
        allowed,
        rule_id: approve_all::RULE_ID.into(),
        reason: reason.into(),
    }
}
struct Owners {
    core: Weak<SessionEngine>,
    effects: Weak<dyn CoreEffectSink>,
}
pub struct ApprovalRules {
    pub policy: Arc<PolicyStore>,
    approve_all: Arc<ApproveAll>,
    history: Mutex<VecDeque<Candidate>>,
    owners: OnceLock<Owners>,
    tasks: HubTaskHandle,
    warning: EventWarning,
    audit: AuditWriter,
}
impl ApprovalRules {
    pub fn new(
        config: Arc<ConfigStore>,
        paths: RuntimePaths,
        tasks: HubTaskHandle,
        warning: EventWarning,
        audit: AuditWriter,
    ) -> Arc<Self> {
        let (policy, error) = PolicyStore::open(
            paths,
            Arc::new(move || {
                config
                    .snapshot()
                    .is_ok_and(|s| s.config.user_prefs.approval.auto_approval_enabled)
            }),
        );
        if error.is_some() {
            warning(
                "automatic approval policy load",
                &SessionError::InvalidRequest(
                    "policy file unavailable; automatic authorization disabled".into(),
                ),
            );
        }
        Arc::new(Self {
            policy,
            approve_all: Arc::default(),
            history: Mutex::new(VecDeque::new()),
            owners: OnceLock::new(),
            tasks,
            warning,
            audit,
        })
    }
    pub fn bind(
        &self,
        core: Weak<SessionEngine>,
        effects: Weak<dyn CoreEffectSink>,
    ) -> Result<(), SessionError> {
        self.owners.set(Owners { core, effects }).map_err(|_| {
            SessionError::InvalidRequest("automatic approval owners already bound".into())
        })
    }
    /// The engine's send-time recheck for `NativeActionOrigin::ApproveAll`.
    pub fn approve_all_check(&self) -> LiveApproveAll {
        let switch = self.approve_all.clone();
        Arc::new(move |session| switch.is_active(session.0))
    }
    /// Whether a dashboard is attached now; "approve all" turns on only then.
    pub fn dashboard_attached(&self) -> bool {
        self.owners
            .get()
            .and_then(|owners| owners.core.upgrade())
            .is_some_and(|core| core.ui_attached())
    }
    pub fn approve_all_snapshot(&self) -> approve_all::Snapshot {
        self.approve_all.snapshot()
    }
    /// The caller has already decided who may turn it on (the router requires
    /// the dashboard's proof for `on`).
    pub fn set_approve_all(&self, scope: approve_all::Scope, on: bool) {
        if self.approve_all.set(scope, on) {
            self.announce_approve_all();
        }
    }
    /// Every switch off: the dashboard has been gone for the grace period.
    pub fn clear_approve_all(&self) {
        if self.approve_all.clear() {
            self.announce_approve_all();
        }
    }
    pub fn approve_all_session_ended(&self, session: LiveSessionId) {
        if self.approve_all.session_ended(session.0) {
            self.announce_approve_all();
        }
    }
    /// Tells every dashboard to read the switches again; the message carries
    /// no state of its own.
    fn announce_approve_all(&self) {
        let Some(owners) = self.owners.get() else {
            return;
        };
        let (Some(core), Some(effects)) = (owners.core.upgrade(), owners.effects.upgrade()) else {
            return;
        };
        let permit = match self.tasks.effect_permit() {
            Ok(permit) => permit,
            Err(error) => {
                (self.warning)("approve all broadcast ownership", &error);
                return;
            }
        };
        let actions = core.broadcast_ui(proto::Message {
            r#type: APPROVE_ALL_CHANGED.into(),
            ..Default::default()
        });
        let warning = self.warning.clone();
        drop(permit.start(async move {
            if let Err(failure) = effects.apply(actions).await {
                warning("approve all broadcast", &failure.error);
            }
        }));
    }
    pub fn history(&self) -> Vec<Candidate> {
        self.history
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .cloned()
            .collect()
    }
    pub fn try_apply<'a>(
        &'a self,
        session: LiveSessionId,
        record: &'a ImmutableApprovalRecord,
    ) -> CoreFuture<'a, Result<bool, SessionError>> {
        Box::pin(async move {
            let data = record.data();
            if data.origin != "native" || data.options.is_empty() {
                return Ok(false);
            }
            let owners = self.owners.get().ok_or(SessionError::Shutdown)?;
            let core = owners.core.upgrade().ok_or(SessionError::Shutdown)?;
            let effects = owners.effects.upgrade().ok_or(SessionError::Shutdown)?;
            let Some(details) = core.details(session) else {
                return Ok(false);
            };
            // The permission requests of a provider that only a person drives
            // (ACP, or declared `human_only`) are answered by a person.
            if crate::profile::declared::is_human_only(&details.snapshot.provider) {
                return Ok(false);
            }
            // Audit U23: a heading prompt is decided on its whole command, which
            // Claude writes to the transcript just before drawing the prompt.
            let (summary, authority) = authorized_summary(
                &core,
                session,
                &details.snapshot.provider,
                &data.question,
                &data.context,
            )
            .await;
            // "Approve all" is the person's standing answer for the session; it
            // does not consult the whitelist and only high risk waits for them.
            let approve_all = self.approve_all.is_active(session.0);
            // Audit N08: without a heading nothing confirms that the extracted
            // line is what this prompt approves, so no rule is consulted.
            let decision = if approve_all {
                let unbacked =
                    crate::approval::marker::transcript_approvals(&details.snapshot.provider)
                        && !core.transcript_call_pending(session);
                approve_all_decision(&summary, unbacked)
            } else if authority != CommandAuthority::Verified {
                Decision {
                    allowed: false,
                    rule_id: String::new(),
                    reason: if authority == CommandAuthority::Unverified {
                        "コマンドの全文を確かめられないため手動確認が必要です"
                    } else {
                        "シェルのコマンドの承認だと確かめられないため手動確認が必要です"
                    }
                    .into(),
                }
            } else {
                self.policy
                    .evaluate_policy(&summary.command, &details.snapshot.cwd, &summary.risk)
            };
            {
                let mut history = self.history.lock().unwrap_or_else(|p| p.into_inner());
                history.push_back(Candidate {
                    at: format_go_rfc3339_layout(
                        Timestamp::now(),
                        crate::proto::time::local_offset_seconds(Timestamp::now()),
                        true,
                    )
                    .map_err(|_| SessionError::InvalidRequest("invalid audit time".into()))?,
                    session_id: session.0,
                    provider: details.snapshot.provider.clone(),
                    cwd: details.snapshot.cwd.clone(),
                    summary: summary.clone(),
                    decision: decision.clone(),
                });
                while history.len() > 100 {
                    history.pop_front();
                }
            }
            if !decision.allowed || (!approve_all && !self.policy.enabled()) {
                return Ok(false);
            }
            let origin = if approve_all {
                NativeActionOrigin::ApproveAll
            } else {
                NativeActionOrigin::Automatic {
                    rule_id: decision.rule_id.clone(),
                }
            };
            // Reserve retained effect ownership before any irreversible send.
            let audit_timestamp = format_go_rfc3339_layout(
                Timestamp::now(),
                crate::proto::time::local_offset_seconds(Timestamp::now()),
                false,
            )
            .map_err(|_| SessionError::InvalidRequest("invalid audit time".into()))?;
            let permit = self.tasks.effect_permit()?;
            let action = match core
                .prepare_and_send(
                    NativeActionRequest {
                        binding: ApprovalActionBinding {
                            session: details.binding,
                            candidate_key: data.candidate.key.clone(),
                            source_epoch: data.candidate.source_epoch,
                            sig: data.sig.clone(),
                        },
                        selection: NativeActionSelection::ApproveOnce,
                        origin,
                    },
                    &permit.cancellation(),
                )
                .await
            {
                Ok(action) => action,
                Err(_) => {
                    (self.warning)(
                        "automatic approval skipped",
                        &SessionError::InvalidRequest(
                            "candidate, input or live policy changed".into(),
                        ),
                    );
                    return Ok(false);
                }
            };
            let audit = self.audit.clone();
            let warning = self.warning.clone();
            let audit_record = AuditRecord {
                timestamp: audit_timestamp,
                session_id: session.0,
                provider: details.snapshot.provider.clone(),
                rule_id: decision.rule_id.clone(),
                command: mask_secrets(&summary.command),
                risk: summary.risk.clone(),
            };
            let notification = proto::Message {
                r#type: "auto_approval_applied".into(),
                session_id: session.0,
                provider: details.snapshot.provider,
                approval_sig: data.sig.clone(),
                approval_summary: Some(summary.clone()),
                text: decision.rule_id,
                ..Default::default()
            };
            // Commit is synchronous; neither HTTP cancellation nor observer drop
            // can leave accepted input without owned closure effects.
            let release = ReservedApprovalAction {
                reservation: action.reservation,
                binding: action.binding.clone(),
                selected_text: action.selected_text.clone(),
                origin: action.origin.clone(),
            };
            let actions = match core.commit(action, Timestamp::now()) {
                Ok(actions) => actions,
                Err(_) => {
                    core.release(release);
                    // The answer already reached the CLI (audit U3-B2): it is
                    // audited, and the warning does not call it skipped.
                    (self.warning)(
                        "automatic approval sent",
                        &SessionError::InvalidRequest(
                            "approval changed after the answer was sent".into(),
                        ),
                    );
                    if (self.audit)(&audit_record).is_err() {
                        (self.warning)(
                            "automatic approval audit write",
                            &SessionError::InvalidRequest("audit write unavailable".into()),
                        );
                    }
                    return Ok(false);
                }
            };
            let waiter = permit.start(async move {
                if let Err(failure) = effects.apply(actions).await {
                    warning("automatic approval closure", &failure.error);
                }
                if audit(&audit_record).is_err() {
                    warning(
                        "automatic approval audit write",
                        &SessionError::InvalidRequest("audit write unavailable".into()),
                    );
                }
                if let Err(failure) = effects.apply(core.broadcast_ui(notification)).await {
                    warning("automatic approval broadcast", &failure.error);
                }
            });
            // The enclosing detection batch still owns earlier persistence
            // tickets. Waiting here would prevent that batch from dropping its
            // suppressed detection ticket and deadlock the committed closure.
            // Hub shutdown drains the retained task, independently of this
            // observer's completion or cancellation.
            drop(waiter);
            Ok(true)
        })
    }
}

/// The record's terminal-text summary checked against the transcript. Claude
/// writes the tool call before drawing the prompt, so a miss is retried a few
/// times for a line still being written; a Codex rollout is read the same way
/// for the call "approve all" requires (audit N2a). Other providers have no
/// source.
async fn authorized_summary(
    core: &SessionEngine,
    session: LiveSessionId,
    provider: &str,
    question: &str,
    context: &str,
) -> (proto::ApprovalSummary, CommandAuthority) {
    if !crate::approval::marker::transcript_approvals(provider) {
        return core.authorize_approval(session, question, context);
    }
    // Audit C27: never decide on the transcript read kept from an earlier
    // prompt. A call already answered, or a read from before this prompt's own
    // tool call was written, would let a prompt of another kind borrow its
    // `Verified`. Read the transcript again for every decision.
    let mut result = (
        proto::ApprovalSummary::default(),
        CommandAuthority::Unverified,
    );
    for attempt in 0..3 {
        if attempt > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        core.refresh_pending_shell(session).await;
        result = core.authorize_approval(session, question, context);
        if result.1 != CommandAuthority::Unverified && core.transcript_call_pending(session) {
            break;
        }
    }
    result
}
