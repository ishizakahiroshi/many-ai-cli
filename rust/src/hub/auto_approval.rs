//! Read-only automatic approval status and source history simulation, and the
//! "approve all" switches (`approval::approve_all`).
use super::http::{JSON_BODY_LIMIT, Request, Response, require_method};
use crate::application::approval_rules::{ApprovalRules, Candidate};
use crate::approval::approve_all::{ABSENCE_GRACE, Scope};
use crate::approval::policy::Policy;
use serde::Deserialize;
use std::sync::Arc;
pub const STATUS: &str = "/api/auto-approval/status";
pub const SIMULATE: &str = "/api/auto-approval/simulate";
pub const APPROVE_ALL: &str = "/api/auto-approval/approve-all";
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApproveAllRequest {
    /// Absent or 0: every session (including ones started later).
    #[serde(default)]
    session_id: i64,
    on: bool,
}
pub struct AutoApprovalHttp {
    rules: Arc<ApprovalRules>,
}
impl AutoApprovalHttp {
    pub fn new(rules: Arc<ApprovalRules>) -> Self {
        Self { rules }
    }
    pub fn handle_authenticated(&self, request: &Request) -> Option<Response> {
        if !matches!(request.path.as_str(), STATUS | SIMULATE) {
            return None;
        }
        if let Err(error) = require_method(request, &["GET"]) {
            return Some(error);
        }
        let policy = self.rules.policy.snapshot();
        Some(if request.path == STATUS {
            Response::json(
                200,
                &serde_json::json!({
                    "enabled":self.rules.policy.enabled(), "path":self.rules.policy.path(),
                    "active_rules":policy.active_rules(),
                    "warnings":(!policy.warnings.is_empty()).then_some(&policy.warnings),
                }),
            )
        } else {
            simulation(&policy, self.rules.history(), &request.query("n"))
        })
    }
    /// `from_dashboard` is true only when the router verified the dashboard's
    /// proof (signed UI cookie and same-origin request); turning on also needs
    /// an attached dashboard. A request with the Hub token alone can read the switches and
    /// turn them off, but not on. The proof is not a strict barrier: a local
    /// program holding the Hub token can make it, but that token already lets
    /// it type into any session. An AI inside a session holds only its
    /// session's credential, which the router refuses before this route.
    pub fn handle_approve_all(&self, request: &Request, from_dashboard: bool) -> Response {
        if let Err(error) = require_method(request, &["GET", "POST"]) {
            return error;
        }
        if request.method == "POST" {
            let body = &request.body[..request.body.len().min(JSON_BODY_LIMIT)];
            let Ok(change) = serde_json::from_slice::<ApproveAllRequest>(body) else {
                return Response::error(400, "bad_request", "invalid json");
            };
            if change.session_id < 0 {
                return Response::error(400, "bad_request", "session_id must not be negative");
            }
            // The absence guard counts from a dashboard leaving, so a switch
            // turned on with none attached would never turn off.
            if change.on && !(from_dashboard && self.rules.dashboard_attached()) {
                return Response::error(
                    403,
                    "dashboard_required",
                    "approve all can be turned on only from the dashboard",
                );
            }
            let scope = match change.session_id {
                0 => Scope::AllSessions,
                id => Scope::Session(id),
            };
            self.rules.set_approve_all(scope, change.on);
        }
        let snapshot = self.rules.approve_all_snapshot();
        Response::json(
            200,
            &serde_json::json!({
                "ok": true,
                "all_sessions": snapshot.all_sessions,
                "sessions": snapshot.sessions,
                "absence_grace_sec": ABSENCE_GRACE.as_secs(),
            }),
        )
        .no_store()
    }
}
fn query_count(value: &str) -> isize {
    // fmt.Sscanf(...,"%d",&n) changes n only after a valid decimal prefix;
    // whitespace, a sign and trailing text preserve the source scan behavior.
    let value = value.trim_start();
    let sign = usize::from(value.starts_with(['+', '-']));
    let end = sign + value[sign..].bytes().take_while(u8::is_ascii_digit).count();
    value
        .get(..end)
        .and_then(|part| part.parse().ok())
        .unwrap_or(100)
}
fn simulation(policy: &Policy, mut items: Vec<Candidate>, count: &str) -> Response {
    let count = query_count(count);
    if count > 0 && (count as usize) < items.len() {
        items.drain(..items.len() - count as usize);
    }
    let mut matched = 0;
    for item in &mut items {
        item.decision = policy.evaluate(&item.summary.command, &item.cwd, &item.summary.risk);
        matched += usize::from(item.decision.allowed);
    }
    Response::json(
        200,
        &serde_json::json!({"total":items.len(),"matched":matched,"items":(!items.is_empty()).then_some(items)}),
    )
}
#[cfg(test)]
mod tests;
