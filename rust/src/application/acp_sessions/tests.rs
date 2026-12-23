//! ACP session tests over the scripted agent (`crate::acp::mock_agent`). Synthetic
//! provider ids and folders only; no real agent, no sign-in.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use super::*;
use crate::acp::mock_agent::{MockConfig, MockHandle, connect};
use crate::profile::registry::Registry;
use crate::proto::core::{AuthEpoch, VerifiedUiOrigin};
use crate::proto::provider::{Definition, LaunchDefinition, Layers};

const WAIT: Duration = Duration::from_secs(20);

pub(crate) fn human() -> VerifiedUiOrigin {
    VerifiedUiOrigin::after_server_verification(AuthEpoch(1))
}

pub(crate) fn acp_registry() -> Registry {
    let definition = Definition {
        schema_version: 1,
        id: "synthetic-acp".into(),
        display_name: "Synthetic ACP".into(),
        connection: "acp".into(),
        launch: Some(LaunchDefinition {
            executable: "synthetic-acp-bin".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    Registry::build(
        Layers {
            embedded: Some(crate::profile::registry::embedded_definitions().unwrap()),
            user: Some(vec![definition]),
            ..Default::default()
        },
        &crate::profile::registry::default_adapters(),
    )
}

pub(crate) struct Fixture {
    pub sessions: AcpSessions,
    pub handles: Arc<Mutex<Vec<MockHandle>>>,
    pub connects: Arc<AtomicUsize>,
    _registry: declared::TestRegistryGuard,
    pub provider: &'static str,
    pub folder: tempfile::TempDir,
    pub logs: tempfile::TempDir,
}

pub(crate) fn fixture(config: MockConfig) -> Fixture {
    fixture_for(acp_registry(), "synthetic-acp", config)
}

pub(crate) fn fixture_for(
    registry: Registry,
    provider: &'static str,
    config: MockConfig,
) -> Fixture {
    let registry = declared::install_test_registry(registry);
    let handles: Arc<Mutex<Vec<MockHandle>>> = Arc::default();
    let connects = Arc::new(AtomicUsize::new(0));
    let connector: Connector = {
        let handles = handles.clone();
        let connects = connects.clone();
        Arc::new(move |_provider, _cwd| {
            connects.fetch_add(1, Ordering::SeqCst);
            let (client, events, handle) = connect(config.clone());
            handles.lock().unwrap().push(handle);
            Ok((client, events))
        })
    };
    let logs = tempfile::tempdir().unwrap();
    Fixture {
        sessions: AcpSessions::new(connector, Some(logs.path()), None),
        handles,
        connects,
        _registry: registry,
        provider,
        folder: tempfile::tempdir().unwrap(),
        logs,
    }
}

impl Fixture {
    pub async fn open(&self) -> SessionView {
        self.open_with(false).await
    }
    pub async fn open_with(&self, bypass_permissions: bool) -> SessionView {
        self.sessions
            .open(
                &human(),
                self.provider,
                self.folder.path().to_str().unwrap(),
                None,
                bypass_permissions,
            )
            .await
            .expect("open")
    }
    pub fn mock(&self, index: usize) -> MockHandle {
        self.handles.lock().unwrap()[index].clone()
    }
    /// Polls until `done` holds for the events seen so far.
    pub async fn until(&self, id: u64, done: impl Fn(&EventsView) -> bool) -> EventsView {
        let mut after = 0;
        let mut all: Option<EventsView> = None;
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let view = self
                .sessions
                .events(&human(), id, after, Duration::from_millis(200))
                .await
                .unwrap();
            after = view.last_seq;
            match &mut all {
                None => all = Some(view),
                Some(seen) => {
                    seen.events.extend(view.events);
                    seen.pending_permissions = view.pending_permissions;
                    seen.session = view.session;
                    seen.last_seq = view.last_seq;
                }
            }
            if done(all.as_ref().unwrap()) {
                return all.unwrap();
            }
            assert!(tokio::time::Instant::now() < deadline, "timed out");
        }
    }
}

fn kinds(view: &EventsView) -> Vec<&'static str> {
    view.events.iter().map(|e| e.kind).collect()
}

fn has_kind(view: &EventsView, kind: &str) -> bool {
    view.events.iter().any(|e| e.kind == kind)
}

#[tokio::test]
async fn a_session_starts_prompts_and_records_the_turn_in_order() {
    let f = fixture(MockConfig::default());
    let session = f.open().await;
    assert_eq!(session.provider, "synthetic-acp");
    assert_eq!(session.phase, Phase::Idle);
    f.sessions
        .prompt(&human(), session.id, "plain")
        .await
        .unwrap();
    let view = f.until(session.id, |v| has_kind(v, "turn_end")).await;
    let order = kinds(&view);
    assert_eq!(order.first(), Some(&"meta"));
    // Both chunks are recorded before the end of the turn, never after it.
    let end = order.iter().position(|k| *k == "turn_end").unwrap();
    assert_eq!(order.iter().filter(|k| **k == "update").count(), 2);
    assert_eq!(order[..end].iter().filter(|k| **k == "update").count(), 2);
    assert_eq!(view.session.phase, Phase::Idle);
    assert_eq!(
        f.mock(0).methods(),
        ["initialize", "session/new", "session/prompt"]
    );
}

#[tokio::test]
async fn the_session_is_saved_to_a_log_without_secrets() {
    let f = fixture(MockConfig::default());
    let session = f.open().await;
    // The scripted agent answers an unknown prompt with an error; the turn still
    // ends, and the log holds what the person sent, masked.
    f.sessions
        .prompt(
            &human(),
            session.id,
            "Bearer abcdefghijklmnopqrstuvwxyz0123456789",
        )
        .await
        .unwrap();
    f.until(session.id, |v| has_kind(v, "turn_error")).await;
    let name = session.log_file.expect("log file");
    assert!(name.starts_with("acp_synthetic-acp_") && name.ends_with(".jsonl"));
    let text = std::fs::read_to_string(f.logs.path().join("sessions").join(&name)).unwrap();
    assert!(text.lines().next().unwrap().contains("\"kind\":\"meta\""));
    assert!(text.contains("user_prompt"));
    assert!(!text.contains("abcdefghijklmnopqrstuvwxyz0123456789"));
    for line in text.lines() {
        serde_json::from_str::<Value>(line).expect("every log line is JSON");
    }
    let saved = f.sessions.saved();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].agent_session_id, "sess_mock_1");
    assert_eq!(saved[0].provider, "synthetic-acp");
}

#[tokio::test]
async fn a_permission_request_waits_for_a_person_and_is_never_answered_by_the_hub() {
    let f = fixture(MockConfig::default());
    let session = f.open().await;
    f.sessions
        .prompt(&human(), session.id, "permission")
        .await
        .unwrap();
    let view = f
        .until(session.id, |v| !v.pending_permissions.is_empty())
        .await;
    let pending = view.pending_permissions[0].clone();
    assert_eq!(pending.options.len(), 2);
    // Give an automatic answer every chance to happen.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        f.mock(0).find(|m| m["id"] == 900).is_none(),
        "the Hub must not answer a permission request by itself"
    );
    // The person answers from the dashboard.
    f.sessions
        .answer_permission(
            &human(),
            session.id,
            pending.request_key,
            PermissionDecision::Select("allow-once".into()),
        )
        .await
        .unwrap();
    let view = f.until(session.id, |v| has_kind(v, "turn_end")).await;
    assert!(view.pending_permissions.is_empty());
    assert!(has_kind(&view, "permission_answered"));
    let answer = f.mock(0).find(|m| m["id"] == 900).expect("answer sent");
    assert_eq!(answer["result"]["outcome"]["optionId"], "allow-once");
}

#[tokio::test]
async fn a_bypass_session_answers_requests_with_the_first_allow_option_and_parks_nothing() {
    let f = fixture(MockConfig::default());
    let session = f.open_with(true).await;
    assert!(session.bypass_permissions);
    f.sessions
        .prompt(&human(), session.id, "permission")
        .await
        .unwrap();
    let view = f.until(session.id, |v| has_kind(v, "turn_end")).await;
    // Nothing is parked for the person: the request was recorded and answered
    // on their behalf, without any dashboard input.
    assert!(view.pending_permissions.is_empty());
    let request = view
        .events
        .iter()
        .find(|e| e.kind == "permission_request")
        .expect("request recorded");
    assert_eq!(request.data["bypass"], true);
    let answered = view
        .events
        .iter()
        .find(|e| e.kind == "permission_answered")
        .expect("answer recorded");
    assert_eq!(answered.data["by"], "bypass_permissions");
    assert_eq!(answered.data["answer"]["option_id"], "allow-once");
    let answer = f.mock(0).find(|m| m["id"] == 900).expect("answer sent");
    assert_eq!(answer["result"]["outcome"]["optionId"], "allow-once");
}

#[tokio::test]
async fn without_bypass_the_same_request_is_parked_for_the_person() {
    let f = fixture(MockConfig::default());
    let session = f.open_with(false).await;
    assert!(!session.bypass_permissions);
    f.sessions
        .prompt(&human(), session.id, "permission")
        .await
        .unwrap();
    let view = f
        .until(session.id, |v| !v.pending_permissions.is_empty())
        .await;
    assert_eq!(view.pending_permissions.len(), 1);
    let request = view
        .events
        .iter()
        .find(|e| e.kind == "permission_request")
        .expect("request recorded");
    assert!(request.data.get("bypass").is_none());
}

#[tokio::test]
async fn an_unknown_permission_request_is_refused() {
    let f = fixture(MockConfig::default());
    let session = f.open().await;
    let error = f
        .sessions
        .answer_permission(&human(), session.id, 99, PermissionDecision::Cancelled)
        .await
        .unwrap_err();
    assert!(matches!(error, AcpSessionError::BadRequest(_)));
}

#[tokio::test]
async fn cancel_stops_the_turn_and_closes_open_requests_without_approving() {
    let f = fixture(MockConfig::default());
    let session = f.open().await;
    f.sessions
        .prompt(&human(), session.id, "permission")
        .await
        .unwrap();
    f.until(session.id, |v| !v.pending_permissions.is_empty())
        .await;
    f.sessions.cancel(&human(), session.id).await.unwrap();
    let view = f.until(session.id, |v| has_kind(v, "turn_end")).await;
    assert!(view.pending_permissions.is_empty());
    assert!(has_kind(&view, "permission_closed"));
    let end = view.events.iter().find(|e| e.kind == "turn_end").unwrap();
    assert_eq!(end.data["stop_reason"], "cancelled");
    let answer = f.mock(0).find(|m| m["id"] == 900).unwrap();
    assert_eq!(answer["result"]["outcome"]["outcome"], "cancelled");
}

#[tokio::test]
async fn only_one_turn_runs_at_a_time() {
    let f = fixture(MockConfig::default());
    let session = f.open().await;
    f.sessions
        .prompt(&human(), session.id, "hang")
        .await
        .unwrap();
    let error = f
        .sessions
        .prompt(&human(), session.id, "plain")
        .await
        .unwrap_err();
    assert!(matches!(error, AcpSessionError::Busy));
    // The prompt is written by the turn task; cancel only after the agent has it.
    for _ in 0..200 {
        if f.mock(0).methods().contains(&"session/prompt".to_string()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    f.sessions.cancel(&human(), session.id).await.unwrap();
    f.until(session.id, |v| has_kind(v, "turn_end")).await;
    f.sessions
        .prompt(&human(), session.id, "plain")
        .await
        .unwrap();
}

#[tokio::test]
async fn a_conversation_is_resumed_through_the_agents_own_resume() {
    let f = fixture(MockConfig::default());
    let session = f
        .sessions
        .open(
            &human(),
            "synthetic-acp",
            f.folder.path().to_str().unwrap(),
            Some("sess_a"),
            false,
        )
        .await
        .unwrap();
    assert_eq!(session.agent_session_id, "sess_a");
    assert_eq!(f.mock(0).methods(), ["initialize", "session/resume"]);
    let sent = f.mock(0).find(|m| m["method"] == "session/resume").unwrap();
    assert_eq!(sent["params"]["sessionId"], "sess_a");
    // The agent's own list of conversations is available when it offers one.
    let list = f
        .sessions
        .agent_sessions(&human(), session.id, None)
        .await
        .unwrap();
    assert_eq!(list["sessions"][0]["agent_session_id"], "sess_a");
    assert_eq!(list["next_cursor"], "page2");
}

#[tokio::test]
async fn a_loaded_conversation_marks_its_history_as_replay() {
    let f = fixture(MockConfig {
        no_resume: true,
        ..Default::default()
    });
    let session = f
        .sessions
        .open(
            &human(),
            "synthetic-acp",
            f.folder.path().to_str().unwrap(),
            Some("sess_a"),
            false,
        )
        .await
        .unwrap();
    assert_eq!(f.mock(0).methods(), ["initialize", "session/load"]);
    let view = f.until(session.id, |v| has_kind(v, "update")).await;
    let history = view.events.iter().find(|e| e.kind == "update").unwrap();
    assert_eq!(history.data["replay"], true);
    // Updates after the replay are not marked.
    f.sessions
        .prompt(&human(), session.id, "plain")
        .await
        .unwrap();
    let view = f.until(session.id, |v| has_kind(v, "turn_end")).await;
    let fresh: Vec<_> = view
        .events
        .iter()
        .filter(|e| e.kind == "update" && e.data.get("replay").is_none())
        .collect();
    assert_eq!(fresh.len(), 2);
}

#[tokio::test]
async fn an_agent_without_resume_or_load_cannot_reopen_a_conversation() {
    let f = fixture(MockConfig {
        bare_capabilities: true,
        ..Default::default()
    });
    let error = f
        .sessions
        .open(
            &human(),
            "synthetic-acp",
            f.folder.path().to_str().unwrap(),
            Some("sess_a"),
            false,
        )
        .await
        .unwrap_err();
    assert!(matches!(error, AcpSessionError::Unsupported(_)));
    let session = f.open().await;
    let error = f
        .sessions
        .agent_sessions(&human(), session.id, None)
        .await
        .unwrap_err();
    assert!(matches!(error, AcpSessionError::Unsupported(_)));
    assert!(!session.can_resume && !session.can_close);
}

#[tokio::test]
async fn ending_closes_the_conversation_and_refuses_more_prompts() {
    let f = fixture(MockConfig::default());
    let session = f.open().await;
    let ended = f.sessions.end(&human(), session.id).await.unwrap();
    assert_eq!(ended.phase, Phase::Ended);
    assert!(f.mock(0).methods().contains(&"session/close".to_string()));
    let error = f
        .sessions
        .prompt(&human(), session.id, "plain")
        .await
        .unwrap_err();
    assert!(matches!(error, AcpSessionError::Ended(_)));
    // The log is kept so the conversation can be resumed later.
    assert_eq!(f.sessions.saved().len(), 1);
}

#[tokio::test]
async fn a_crash_ends_the_session_and_nothing_is_reconnected_or_resent() {
    let f = fixture(MockConfig::default());
    let session = f.open().await;
    f.sessions
        .prompt(&human(), session.id, "crash")
        .await
        .unwrap();
    let view = f
        .until(session.id, |v| v.session.phase == Phase::Ended)
        .await;
    assert!(has_kind(&view, "ended"));
    assert!(view.pending_permissions.is_empty());
    // Wait for the failed turn's report; it must not start anything new.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(f.connects.load(Ordering::SeqCst), 1, "no reconnect");
    assert_eq!(
        f.mock(0).methods(),
        ["initialize", "session/new", "session/prompt"],
        "no resend"
    );
    let error = f
        .sessions
        .prompt(&human(), session.id, "plain")
        .await
        .unwrap_err();
    assert!(matches!(error, AcpSessionError::Ended(_)));
    assert_eq!(f.connects.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn ending_with_an_open_permission_drops_the_record_unanswered() {
    let f = fixture(MockConfig::default());
    let session = f.open().await;
    f.sessions
        .prompt(&human(), session.id, "permission")
        .await
        .unwrap();
    f.until(session.id, |v| !v.pending_permissions.is_empty())
        .await;
    f.sessions.end(&human(), session.id).await.unwrap();
    let view = f
        .sessions
        .events(&human(), session.id, 0, Duration::ZERO)
        .await
        .unwrap();
    assert!(view.pending_permissions.is_empty());
    assert!(has_kind(&view, "permission_closed"));
    assert!(f.mock(0).find(|m| m["id"] == 900).is_none());
}

#[tokio::test]
async fn a_missing_sign_in_creates_no_session_and_is_not_retried() {
    let f = fixture(MockConfig {
        auth_required: true,
        ..Default::default()
    });
    let error = f
        .sessions
        .open(
            &human(),
            "synthetic-acp",
            f.folder.path().to_str().unwrap(),
            None,
            false,
        )
        .await
        .unwrap_err();
    match error {
        AcpSessionError::AuthRequired { methods, .. } => assert_eq!(methods.len(), 2),
        other => panic!("{other}"),
    }
    assert!(f.sessions.list().is_empty());
    assert_eq!(f.connects.load(Ordering::SeqCst), 1, "no retry");
    let methods = f.mock(0).methods();
    assert!(
        !methods.iter().any(|m| m.contains("auth")),
        "no authenticate"
    );
    assert_eq!(methods, ["initialize", "session/new"]);
}

#[tokio::test]
async fn only_an_acp_provider_in_an_existing_folder_opens() {
    let f = fixture(MockConfig::default());
    let folder = f.folder.path().to_str().unwrap();
    for provider in ["claude", "no-such-provider"] {
        let error = f
            .sessions
            .open(&human(), provider, folder, None, false)
            .await
            .unwrap_err();
        assert!(matches!(error, AcpSessionError::NotAcp(_)));
    }
    let error = f
        .sessions
        .open(&human(), "synthetic-acp", "relative/folder", None, false)
        .await
        .unwrap_err();
    assert!(matches!(error, AcpSessionError::BadRequest(_)));
    assert_eq!(f.connects.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn several_sessions_are_independent_and_only_as_many_as_were_opened() {
    let f = fixture(MockConfig::default());
    let first = f.open().await;
    let second = f.open().await;
    let third = f.open().await;
    assert_eq!(f.sessions.list().len(), 3);
    assert_eq!(f.connects.load(Ordering::SeqCst), 3);
    assert_ne!(first.log_file, second.log_file);
    f.sessions
        .prompt(&human(), second.id, "plain")
        .await
        .unwrap();
    f.until(second.id, |v| has_kind(v, "turn_end")).await;
    let untouched = f
        .sessions
        .events(&human(), third.id, 0, Duration::ZERO)
        .await
        .unwrap();
    assert_eq!(kinds(&untouched), ["meta"]);
    f.sessions.end(&human(), first.id).await.unwrap();
    let views = f.sessions.list();
    assert_eq!(views.iter().filter(|v| v.phase == Phase::Ended).count(), 1);
    assert_eq!(
        f.connects.load(Ordering::SeqCst),
        3,
        "nothing opened on its own"
    );
}

#[test]
fn the_manager_takes_the_dashboards_proof_and_never_signs_in() {
    let source = include_str!("../acp_sessions.rs");
    let code: String = source
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!code.contains(".authenticate("));
    assert!(!code.contains("credential"));
    for entry in [
        "pub async fn open",
        "pub async fn events",
        "pub async fn prompt",
        "pub async fn answer_permission",
        "pub async fn cancel",
        "pub async fn agent_sessions",
        "pub async fn end",
    ] {
        let at = code.find(entry).unwrap_or_else(|| panic!("{entry}"));
        assert!(
            code[at..at + 200].contains("VerifiedUiOrigin"),
            "{entry} must take the dashboard's proof"
        );
    }
}

/// The shipped sample definition for Antigravity, added the way a person (or an
/// AI they asked) adds it, then driven end to end over the scripted agent. The
/// real `agy acp` is never started and nothing is signed in.
#[tokio::test]
async fn the_antigravity_sample_runs_end_to_end_and_every_automatic_path_refuses_it() {
    use crate::orchestration::child_options::RegisteredProviders;
    use crate::profile::registry::default_adapters;
    use crate::profile::validation::validate_definition;
    use crate::proto::time::Timestamp;

    // 1. Add: the sample validates and the registry resolves it as person-only.
    let raw = include_str!("../../../../docs/samples/acp-agent-sample.json");
    let (definition, diagnostics) =
        validate_definition(raw.as_bytes(), &default_adapters()).unwrap();
    assert!(diagnostics.iter().all(|d| d.severity.as_str() != "error"));
    let id: &'static str = Box::leak(definition.id.clone().into_boxed_str());
    let registry = Registry::build(
        Layers {
            embedded: Some(crate::profile::registry::embedded_definitions().unwrap()),
            user: Some(vec![definition]),
            ..Default::default()
        },
        &default_adapters(),
    );
    let f = fixture_for(registry.clone(), id, MockConfig::default());
    assert!(declared::is_acp(id));
    assert_eq!(
        declared::automation_refusal(id),
        Some(declared::ACP_HUMAN_ONLY)
    );

    // 2. Start (a person's proof), send, stream, and a permission nobody answers
    //    for the person.
    let session = f.open().await;
    assert_eq!(session.provider, id);
    f.sessions
        .prompt(&human(), session.id, "plain")
        .await
        .unwrap();
    let view = f.until(session.id, |v| has_kind(v, "turn_end")).await;
    assert!(has_kind(&view, "update"));
    f.sessions
        .prompt(&human(), session.id, "permission")
        .await
        .unwrap();
    let view = f
        .until(session.id, |v| !v.pending_permissions.is_empty())
        .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        f.mock(0).find(|m| m["id"] == 900).is_none(),
        "nothing answers a permission request on the person's behalf"
    );
    let pending = view.pending_permissions[0].clone();

    // 3. Cancel closes the open request as cancelled, never as an approval.
    f.sessions.cancel(&human(), session.id).await.unwrap();
    let view = f
        .until(session.id, |v| v.pending_permissions.is_empty())
        .await;
    assert!(!has_kind(&view, "permission_answered"));
    if let Some(answer) = f.mock(0).find(|m| m["id"] == 900) {
        assert_eq!(answer["result"]["outcome"]["outcome"], "cancelled");
    }
    let _ = pending;

    // 4. A second, separate session resumes a saved conversation, then ends.
    let resumed = f
        .sessions
        .open(
            &human(),
            id,
            f.folder.path().to_str().unwrap(),
            Some("sess_a"),
            false,
        )
        .await
        .unwrap();
    assert_eq!(resumed.agent_session_id, "sess_a");
    f.sessions.end(&human(), resumed.id).await.unwrap();
    f.sessions.end(&human(), session.id).await.unwrap();
    assert!(
        f.sessions
            .prompt(&human(), session.id, "plain")
            .await
            .is_err(),
        "an ended session takes no more prompts"
    );

    // 5. Every automatic path refuses it.
    let registered = RegisteredProviders::from_registry(&registry);
    assert_eq!(
        registered.human_only_refusal(id),
        Some(declared::ACP_HUMAN_ONLY),
        "children and relay roles are refused"
    );
    assert!(!registered.is_valid(id));
    assert!(!declared::handoff_candidates().contains(&id.to_string()));
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir(&project).unwrap();
    let mut routine = crate::routine::model::Definition {
        name: "nightly".into(),
        cwd: project.to_string_lossy().into_owned(),
        provider: id.into(),
        prompt: "do it".into(),
        ..Default::default()
    };
    assert_eq!(
        crate::routine::validation::validate(
            &mut routine,
            &dir.path().join("home"),
            Timestamp::now()
        )
        .unwrap_err(),
        declared::ACP_HUMAN_ONLY
    );
}

fn answer_of(f: &Fixture) -> Value {
    f.mock(0).find(|m| m["id"] == 900).expect("answer sent")
}

/// A bypass session still picks only a one-time allow: an "always" option would
/// outlive the session it was chosen for.
#[tokio::test]
async fn a_bypass_session_picks_allow_once_even_when_allow_always_is_offered_first() {
    let f = fixture(MockConfig::default());
    let session = f.open_with(true).await;
    f.sessions
        .prompt(&human(), session.id, "permission-always-first")
        .await
        .unwrap();
    f.until(session.id, |v| has_kind(v, "turn_end")).await;
    let answer = answer_of(&f);
    assert_eq!(answer["result"]["outcome"]["outcome"], "selected");
    assert_eq!(answer["result"]["outcome"]["optionId"], "allow-once");
}

#[tokio::test]
async fn a_bypass_session_refuses_when_only_a_lasting_allow_is_offered() {
    let f = fixture(MockConfig::default());
    let session = f.open_with(true).await;
    f.sessions
        .prompt(&human(), session.id, "permission-always-only")
        .await
        .unwrap();
    let view = f.until(session.id, |v| has_kind(v, "turn_end")).await;
    assert_eq!(answer_of(&f)["result"]["outcome"]["outcome"], "cancelled");
    assert!(view.pending_permissions.is_empty());
}

/// A request that names another conversation is closed as cancelled in either
/// mode: bypass never answers it, and manual mode never parks it (a cancel of
/// this session would not reach it).
#[tokio::test]
async fn a_permission_request_for_another_conversation_is_cancelled_never_approved_or_parked() {
    for bypass in [true, false] {
        let f = fixture(MockConfig::default());
        let session = f.open_with(bypass).await;
        f.sessions
            .prompt(&human(), session.id, "permission-foreign")
            .await
            .unwrap();
        let view = f.until(session.id, |v| has_kind(v, "turn_end")).await;
        assert_eq!(
            answer_of(&f)["result"]["outcome"]["outcome"],
            "cancelled",
            "bypass={bypass}"
        );
        assert!(view.pending_permissions.is_empty(), "bypass={bypass}");
        assert!(!has_kind(&view, "permission_answered"), "bypass={bypass}");
        let request = view
            .events
            .iter()
            .find(|e| e.kind == "permission_request")
            .unwrap();
        assert!(request.data.get("refused").is_some());
        assert!(request.data.get("bypass").is_none());
    }
}

/// A request that arrives while a saved conversation is being loaded is part of
/// the replay: it is not answered on the person's behalf.
#[tokio::test]
async fn a_permission_request_during_a_replay_is_not_auto_approved() {
    use crate::acp::{PermissionOption, PermissionRequest};
    let f = fixture(MockConfig::default());
    let session = f.open_with(true).await;
    let live = f.sessions.get(session.id).unwrap();
    live.lock().replaying = true;
    live.handle_event(AcpEvent::PermissionRequest(PermissionRequest {
        request_key: 7,
        session_id: live.agent_session_id.clone(),
        tool_call: json!({"toolCallId": "replayed"}),
        options: vec![PermissionOption {
            option_id: "allow-once".into(),
            name: "Allow once".into(),
            kind: "allow_once".into(),
        }],
    }));
    let view = f
        .sessions
        .events(&human(), session.id, 0, Duration::from_millis(50))
        .await
        .unwrap();
    assert!(view.pending_permissions.is_empty());
    assert!(!has_kind(&view, "permission_answered"));
    let request = view
        .events
        .iter()
        .find(|e| e.kind == "permission_request")
        .unwrap();
    assert!(request.data.get("refused").is_some());
    assert!(request.data.get("bypass").is_none());
}

#[tokio::test]
async fn skipping_the_permission_check_is_for_a_new_conversation_only() {
    let f = fixture(MockConfig::default());
    let error = f
        .sessions
        .open(
            &human(),
            "synthetic-acp",
            f.folder.path().to_str().unwrap(),
            Some("sess_a"),
            true,
        )
        .await
        .unwrap_err();
    assert!(matches!(error, AcpSessionError::BadRequest(_)), "{error}");
    assert_eq!(f.connects.load(Ordering::SeqCst), 0, "no agent was started");
}

#[tokio::test]
async fn a_provider_turned_off_is_not_started() {
    let definition = Definition {
        schema_version: 1,
        id: "synthetic-off".into(),
        display_name: "Synthetic off".into(),
        connection: "acp".into(),
        enabled: Some(false),
        launch: Some(LaunchDefinition {
            executable: "synthetic-off-bin".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let registry = Registry::build(
        Layers {
            embedded: Some(crate::profile::registry::embedded_definitions().unwrap()),
            user: Some(vec![definition]),
            ..Default::default()
        },
        &crate::profile::registry::default_adapters(),
    );
    let f = fixture_for(registry, "synthetic-off", MockConfig::default());
    let error = f
        .sessions
        .open(
            &human(),
            "synthetic-off",
            f.folder.path().to_str().unwrap(),
            None,
            false,
        )
        .await
        .unwrap_err();
    assert!(matches!(error, AcpSessionError::BadRequest(_)), "{error}");
    assert_eq!(f.connects.load(Ordering::SeqCst), 0);
}

/// A folder too broad (a drive root, the person's home), or a network share,
/// is refused before any agent is started.
#[tokio::test]
async fn a_session_is_not_opened_in_a_root_the_home_or_a_network_share() {
    let f = fixture(MockConfig::default());
    let root = std::env::temp_dir()
        .ancestors()
        .last()
        .unwrap()
        .to_path_buf();
    let refused = |cwd: String| {
        let sessions = f.sessions.clone();
        let provider = f.provider;
        async move {
            sessions
                .open(&human(), provider, &cwd, None, false)
                .await
                .unwrap_err()
        }
    };
    for cwd in [
        root.to_string_lossy().into_owned(),
        r"\\synthetic-host\share\folder".to_owned(),
        "//synthetic-host/share/folder".to_owned(),
    ] {
        let error = refused(cwd.clone()).await;
        assert!(
            matches!(error, AcpSessionError::BadRequest(_)),
            "{cwd}: {error}"
        );
        // A share is refused by its spelling, before any file system call
        // (which would reach out to the other host); the root, by its size.
        let expected = if cwd == root.to_string_lossy() {
            "too broad"
        } else {
            "cwd must be a local folder"
        };
        assert!(error.to_string().contains(expected), "{cwd}: {error}");
    }
    // The person's home folder (the one given at wiring) is refused too, while
    // a project folder inside it is not.
    let home = tempfile::tempdir().unwrap();
    let project = home.path().join("project");
    std::fs::create_dir(&project).unwrap();
    let connector: Connector = Arc::new(|_, _| Err("synthetic: never started".into()));
    let sessions = AcpSessions::new(connector, None, Some(home.path()));
    let error = sessions
        .open(
            &human(),
            f.provider,
            home.path().to_str().unwrap(),
            None,
            false,
        )
        .await
        .unwrap_err();
    assert!(matches!(error, AcpSessionError::BadRequest(_)), "{error}");
    let error = sessions
        .open(&human(), f.provider, project.to_str().unwrap(), None, false)
        .await
        .unwrap_err();
    assert!(matches!(error, AcpSessionError::Launch(_)), "{error}");
    assert_eq!(f.connects.load(Ordering::SeqCst), 0);
}

/// An update that names another conversation is not recorded into this one.
#[tokio::test]
async fn an_update_for_another_conversation_is_not_recorded() {
    let f = fixture(MockConfig::default());
    let session = f.open().await;
    let live = f.sessions.get(session.id).unwrap();
    live.handle_event(AcpEvent::Update {
        session_id: "sess_other".into(),
        update: json!({"sessionUpdate": "agent_message_chunk"}),
    });
    live.handle_event(AcpEvent::Update {
        session_id: live.agent_session_id.clone(),
        update: json!({"sessionUpdate": "agent_message_chunk"}),
    });
    let view = f
        .sessions
        .events(&human(), session.id, 0, Duration::from_millis(50))
        .await
        .unwrap();
    let updates: Vec<_> = view.events.iter().filter(|e| e.kind == "update").collect();
    assert_eq!(updates.len(), 1);
    assert_eq!(
        updates[0].data["session_id"],
        live.agent_session_id.as_str()
    );
}

// ---- Board work (`open_for_board`) ----------------------------------------

pub(crate) fn board_registry(marked: bool) -> Registry {
    let definition = Definition {
        schema_version: 1,
        id: "synthetic-board".into(),
        display_name: "Synthetic board agent".into(),
        connection: "acp".into(),
        unattended_board_runs: marked,
        launch: Some(LaunchDefinition {
            executable: "synthetic-board-bin".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    Registry::build(
        Layers {
            embedded: Some(crate::profile::registry::embedded_definitions().unwrap()),
            user: Some(vec![definition]),
            ..Default::default()
        },
        &crate::profile::registry::default_adapters(),
    )
}

fn board_run() -> BoardRun {
    BoardRun::after_board_checks("synthetic-project", "backlog/1", "REQ-20260102-0a0b0c0d")
}

impl Fixture {
    async fn open_for_board(&self, prompt: &str) -> Result<SessionView, AcpSessionError> {
        self.sessions
            .open_for_board(
                &board_run(),
                self.provider,
                self.folder.path().to_str().unwrap(),
                prompt,
            )
            .await
    }
}

/// The Hub opens a marked ACP provider for board work and sends the work as
/// the first prompt, once. The record says who opened it and for which item.
#[tokio::test]
async fn the_board_opens_a_marked_provider_and_sends_its_work_once() {
    let f = fixture_for(
        board_registry(true),
        "synthetic-board",
        MockConfig::default(),
    );
    let session = f
        .open_for_board("plain")
        .await
        .expect("opened for the board");
    assert!(!session.bypass_permissions);
    let board = session.board.clone().expect("the board work is shown");
    assert_eq!(board.item_id, "backlog/1");
    assert_eq!(board.request_id, "REQ-20260102-0a0b0c0d");
    let view = f.until(session.id, |v| has_kind(v, "turn_end")).await;
    assert_eq!(
        f.mock(0).methods(),
        ["initialize", "session/new", "session/prompt"]
    );
    let meta = view.events.iter().find(|e| e.kind == "meta").unwrap();
    assert_eq!(meta.data["opened_by"], "board");
    assert_eq!(meta.data["board"]["item_id"], "backlog/1");
    assert_eq!(meta.data["bypass_permissions"], false);
    let prompts: Vec<_> = view
        .events
        .iter()
        .filter(|e| e.kind == "user_prompt")
        .collect();
    assert_eq!(prompts.len(), 1);
    assert_eq!(prompts[0].data["by"], "board");
    assert_eq!(prompts[0].data["text"], "plain");
}

/// Without the person's mark the door stays shut, and no agent is started.
#[tokio::test]
async fn the_board_cannot_open_an_unmarked_or_unknown_provider() {
    let f = fixture_for(
        board_registry(false),
        "synthetic-board",
        MockConfig::default(),
    );
    let error = f.open_for_board("plain").await.unwrap_err();
    assert!(
        matches!(
            error,
            AcpSessionError::Refused(declared::BOARD_RUN_NOT_MARKED)
        ),
        "{error}"
    );
    let error = f
        .sessions
        .open_for_board(
            &board_run(),
            "no-such-provider",
            f.folder.path().to_str().unwrap(),
            "plain",
        )
        .await
        .unwrap_err();
    assert!(matches!(error, AcpSessionError::Refused(_)), "{error}");
    assert_eq!(f.connects.load(Ordering::SeqCst), 0);
    assert!(f.sessions.list().is_empty());
}

/// Empty work is not sent, and nothing is opened for it.
#[tokio::test]
async fn the_board_does_not_open_a_conversation_for_empty_work() {
    let f = fixture_for(
        board_registry(true),
        "synthetic-board",
        MockConfig::default(),
    );
    let error = f.open_for_board("  ").await.unwrap_err();
    assert!(matches!(error, AcpSessionError::BadRequest(_)), "{error}");
    assert_eq!(f.connects.load(Ordering::SeqCst), 0);
}

/// A conversation the board opened is still the person's to answer: its
/// permission requests wait for them, never for the Hub.
#[tokio::test]
async fn a_permission_request_of_board_work_waits_for_the_person() {
    let f = fixture_for(
        board_registry(true),
        "synthetic-board",
        MockConfig::default(),
    );
    let session = f.open_for_board("permission").await.unwrap();
    let view = f
        .until(session.id, |v| !v.pending_permissions.is_empty())
        .await;
    assert_eq!(view.pending_permissions.len(), 1);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        f.mock(0).find(|m| m["id"] == 900).is_none(),
        "the Hub must not answer a permission request of board work"
    );
    // The next prompt is the person's: the turn is still running, so even the
    // person waits, and there is no other way to send one.
    let busy = f
        .sessions
        .prompt(&human(), session.id, "plain")
        .await
        .unwrap_err();
    assert!(matches!(busy, AcpSessionError::Busy), "{busy}");
}

/// The picker reads how its work went: the agent's words of the turn and how
/// the turn ended. A conversation the person opened is not readable this way.
#[tokio::test]
async fn a_board_run_reports_the_turns_words_and_end_but_a_persons_session_does_not() {
    let f = fixture_for(
        board_registry(true),
        "synthetic-board",
        MockConfig {
            reply: Some("finished the work".into()),
            ..Default::default()
        },
    );
    let session = f
        .open_for_board("the board's own words for the work")
        .await
        .unwrap();
    f.until(session.id, |v| has_kind(v, "turn_end")).await;
    let state = f.sessions.board_run_state(session.id).expect("a board run");
    assert_eq!(state.turn_text, "finished the work");
    assert_eq!(
        state.last_turn,
        Some(TurnOutcome::Ended {
            stop_reason: "end_turn".into()
        })
    );
    assert_eq!(state.phase, Phase::Idle);
    assert_eq!(state.pending_permissions, 0);
    assert_eq!(state.board.item_id, "backlog/1");
    let person = f
        .sessions
        .open(
            &human(),
            "synthetic-board",
            f.folder.path().to_str().unwrap(),
            None,
            false,
        )
        .await
        .unwrap();
    assert!(f.sessions.board_run_state(person.id).is_none());
}

#[test]
fn the_turns_words_keep_their_tail_within_the_limit() {
    let mut buffer = String::new();
    append_tail(&mut buffer, &"あ".repeat(TURN_TEXT_MAX));
    append_tail(&mut buffer, "end");
    assert!(buffer.len() <= TURN_TEXT_MAX);
    assert!(buffer.ends_with("end"));
    assert!(buffer.is_char_boundary(0));
}

/// Only the board-run check builds a `BoardRun`, after the board confirmed the
/// work. Its constructor is called from no other file, so no other path can
/// open a conversation for board work.
#[test]
fn only_the_board_run_check_builds_a_board_run() {
    const ALLOWED: &[&str] = &[
        "application/acp_sessions/tests.rs",
        "application/board_runs.rs",
        "application/board_runs/tests.rs",
    ];
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    walk(&root, &mut files);
    let callers: Vec<String> = files
        .iter()
        .filter(|path| {
            std::fs::read_to_string(path)
                .unwrap_or_default()
                .contains("BoardRun::after_board_checks(")
        })
        .map(|path| {
            path.strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    assert!(!callers.is_empty());
    for caller in &callers {
        assert!(
            ALLOWED.contains(&caller.as_str()),
            "{caller} builds a BoardRun"
        );
    }
}

/// A board run tells its notices (a permission request waits, a turn ended)
/// without its words; a conversation the person opened tells none.
#[tokio::test]
async fn a_board_run_tells_its_notices_and_a_persons_session_does_not() {
    let f = fixture_for(
        board_registry(true),
        "synthetic-board",
        MockConfig {
            reply: Some("finished".into()),
            ..Default::default()
        },
    );
    let seen: Arc<Mutex<Vec<BoardNotice>>> = Arc::default();
    let sink = seen.clone();
    f.sessions
        .set_board_notices(Arc::new(move |notice| sink.lock().unwrap().push(notice)));
    let waiting = f.open_for_board("permission").await.unwrap();
    f.until(waiting.id, |v| !v.pending_permissions.is_empty())
        .await;
    let ended = f.open_for_board("the board's own words").await.unwrap();
    f.until(ended.id, |v| has_kind(v, "turn_end")).await;
    let person = f.open().await;
    f.sessions
        .prompt(&human(), person.id, "permission")
        .await
        .unwrap();
    f.until(person.id, |v| !v.pending_permissions.is_empty())
        .await;
    let notices = seen.lock().unwrap().clone();
    assert_eq!(notices.len(), 2, "{notices:?}");
    assert!(notices.iter().any(|notice| matches!(
        notice,
        BoardNotice::PermissionWaiting { session, board, .. }
            if *session == waiting.id && board.item_id == "backlog/1"
    )));
    assert!(notices.iter().any(|notice| matches!(
        notice,
        BoardNotice::TurnEnded { session, failed: false, .. } if *session == ended.id
    )));
}

/// A turn that fails because the paid allowance ran out says so, once.
#[tokio::test]
async fn a_used_up_allowance_is_told_apart_from_another_error() {
    assert!(credit_exhausted(
        "Your credit balance is too low to access the Anthropic API."
    ));
    assert!(!credit_exhausted("unknown mock prompt"));
    assert!(!credit_exhausted("rate limited, try again"));
    let f = fixture_for(
        board_registry(true),
        "synthetic-board",
        MockConfig {
            fail_with: Some("Your credit balance is too low to access the Anthropic API.".into()),
            ..Default::default()
        },
    );
    let seen: Arc<Mutex<Vec<BoardNotice>>> = Arc::default();
    let sink = seen.clone();
    f.sessions
        .set_board_notices(Arc::new(move |notice| sink.lock().unwrap().push(notice)));
    let session = f.open_for_board("the board's own words").await.unwrap();
    f.until(session.id, |v| has_kind(v, "turn_error")).await;
    let notices = seen.lock().unwrap().clone();
    assert!(
        matches!(
            notices.as_slice(),
            [BoardNotice::AllowanceUsedUp { provider, .. }] if provider == "synthetic-board"
        ),
        "{notices:?}"
    );
}

/// A stopping Hub waits for a running turn of board work, but not for one
/// that waits for a person's answer, nor for a conversation the person opened.
#[tokio::test]
async fn a_stopping_hub_waits_only_for_board_turns_that_wait_for_no_one() {
    let f = fixture_for(
        board_registry(true),
        "synthetic-board",
        MockConfig::default(),
    );
    assert_eq!(
        f.sessions.wait_board_turns(Duration::from_millis(50)).await,
        0
    );
    let person = f.open().await;
    f.sessions
        .prompt(&human(), person.id, "hang")
        .await
        .unwrap();
    assert_eq!(
        f.sessions.wait_board_turns(Duration::from_millis(50)).await,
        0
    );
    let hang = f.open_for_board("hang").await.unwrap();
    assert_eq!(
        f.sessions
            .wait_board_turns(Duration::from_millis(300))
            .await,
        1
    );
    let waiting = f.open_for_board("permission").await.unwrap();
    f.until(waiting.id, |v| !v.pending_permissions.is_empty())
        .await;
    assert_eq!(
        f.sessions
            .wait_board_turns(Duration::from_millis(300))
            .await,
        1
    );
    f.sessions.cancel(&human(), hang.id).await.unwrap();
    assert_eq!(f.sessions.wait_board_turns(WAIT).await, 0);
}
