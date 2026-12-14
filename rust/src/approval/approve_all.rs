//! "Approve all": while a person sits at the dashboard, the Hub answers every
//! approval prompt of the sessions they chose (or of all sessions) with
//! "approve once" (decided 2026-12-01).
//!
//! The boundaries are the feature; keep them in one place:
//! - Only a dashboard operation turns it on (the router requires the UI proof
//!   and an attached dashboard); any authenticated caller may turn it off. The
//!   proof is not a strict barrier: a local program holding the Hub token can
//!   make it, but that token already lets it type into any session. An AI
//!   inside a session holds only its session's credential, which never
//!   reaches the route.
//! - It lives in Hub memory only. A Hub restart turns it off.
//! - With no dashboard attached for [`ABSENCE_GRACE`], everything turns off:
//!   the person has left the desk, and answering for nobody is not the purpose.
//!   Any attached dashboard counts, so one left open elsewhere (a phone) keeps
//!   it on.
//! - A high-risk prompt still waits for a person (the engine refuses "approve
//!   once" for `risk == "high"` whoever asks).
//! - Providers that only a person drives (ACP, or declared `human_only`) are
//!   never answered automatically (the engine's HumanOnly).
//! - Only "approve once" is sent, never a persistent "don't ask again".
use serde::Serialize;
use std::{collections::BTreeSet, sync::Mutex, time::Duration};

/// How long the dashboard may be gone (a reload, a flaky connection) before
/// every switch turns off.
pub const ABSENCE_GRACE: Duration = Duration::from_secs(60);
/// The rule id written to the audit log and the UI notification.
pub const RULE_ID: &str = "approve-all";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Snapshot {
    /// Every session, including those started while it is on.
    pub all_sessions: bool,
    /// Sessions switched on one by one, in ascending order.
    pub sessions: Vec<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    AllSessions,
    Session(i64),
}

#[derive(Default)]
struct State {
    all_sessions: bool,
    sessions: BTreeSet<i64>,
}

#[derive(Default)]
pub struct ApproveAll {
    state: Mutex<State>,
}

impl ApproveAll {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }
    pub fn is_active(&self, session: i64) -> bool {
        let state = self.state();
        state.all_sessions || state.sessions.contains(&session)
    }
    /// Returns whether anything changed.
    pub fn set(&self, scope: Scope, on: bool) -> bool {
        let mut state = self.state();
        match scope {
            Scope::AllSessions => std::mem::replace(&mut state.all_sessions, on) != on,
            Scope::Session(id) if on => state.sessions.insert(id),
            Scope::Session(id) => state.sessions.remove(&id),
        }
    }
    /// Turns every switch off. Returns whether anything was on.
    pub fn clear(&self) -> bool {
        let mut state = self.state();
        let was_on = state.all_sessions || !state.sessions.is_empty();
        state.all_sessions = false;
        state.sessions.clear();
        was_on
    }
    /// A finished session's number can be given to a new session (the day's
    /// count starts again at 1), so its switch must not outlive it.
    pub fn session_ended(&self, session: i64) -> bool {
        self.state().sessions.remove(&session)
    }
    pub fn snapshot(&self) -> Snapshot {
        let state = self.state();
        Snapshot {
            all_sessions: state.all_sessions,
            sessions: state.sessions.iter().copied().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_by_default() {
        let switch = ApproveAll::default();
        assert!(!switch.is_active(1));
        assert_eq!(switch.snapshot(), Snapshot::default());
    }

    #[test]
    fn a_session_switch_covers_only_that_session() {
        let switch = ApproveAll::default();
        assert!(switch.set(Scope::Session(3), true));
        assert!(!switch.set(Scope::Session(3), true));
        assert!(switch.is_active(3));
        assert!(!switch.is_active(4));
        assert!(switch.set(Scope::Session(3), false));
        assert!(!switch.is_active(3));
    }

    #[test]
    fn all_sessions_covers_sessions_started_later_and_keeps_session_switches() {
        let switch = ApproveAll::default();
        switch.set(Scope::Session(2), true);
        assert!(switch.set(Scope::AllSessions, true));
        assert!(switch.is_active(99));
        assert!(switch.set(Scope::AllSessions, false));
        assert!(!switch.is_active(99));
        assert!(switch.is_active(2));
        assert_eq!(
            switch.snapshot(),
            Snapshot {
                all_sessions: false,
                sessions: vec![2]
            }
        );
    }

    #[test]
    fn clear_turns_everything_off_and_reports_whether_anything_was_on() {
        let switch = ApproveAll::default();
        assert!(!switch.clear());
        switch.set(Scope::Session(5), true);
        switch.set(Scope::AllSessions, true);
        assert!(switch.clear());
        assert!(!switch.is_active(5));
        assert_eq!(switch.snapshot(), Snapshot::default());
    }

    #[test]
    fn an_ended_session_does_not_hand_its_switch_to_a_new_session_with_the_same_number() {
        let switch = ApproveAll::default();
        switch.set(Scope::Session(1), true);
        assert!(switch.session_ended(1));
        assert!(!switch.is_active(1));
        assert!(!switch.session_ended(1));
    }
}
