//! A terminal (PTY) provider declared `human_only` is driven by a person only,
//! like one reached over ACP, but it runs as a terminal session. The engine
//! registers it only through the one-use proof of a Hub start, refuses every
//! Hub start that waits for registration (children, relays, routines, board
//! runs), and takes input and approval answers only from the dashboard and
//! the person's own first prompt. Synthetic provider ids and executables only.
use super::observer_tests::{Io, now};
use super::*;
use crate::{
    config::RuntimePaths,
    profile::{declared, registry::Registry},
    proto::provider::{Definition, LaunchDefinition, Layers},
    terminal::{events::CoreEventBus, journal::JournalOptions},
};
use std::sync::Mutex;

const PERSON: &str = "synthetic-person";

fn registry() -> Registry {
    let definition = |id: &str| Definition {
        schema_version: 1,
        id: id.into(),
        display_name: "Synthetic".into(),
        launch: Some(LaunchDefinition {
            executable: format!("{id}-bin"),
            ..Default::default()
        }),
        ..Default::default()
    };
    Registry::build(
        Layers {
            embedded: Some(crate::profile::registry::embedded_definitions().unwrap()),
            user: Some(vec![
                Definition {
                    human_only: true,
                    ..definition(PERSON)
                },
                Definition {
                    connection: "acp".into(),
                    ..definition("synthetic-acp")
                },
                definition("synthetic-plain"),
            ]),
            ..Default::default()
        },
        &crate::profile::registry::default_adapters(),
    )
}

/// Records each native Start and reports it started; never waits.
#[derive(Default)]
struct Starts(Mutex<Vec<WrappedStartRequest>>);
impl WrappedSessionSpawner for Starts {
    fn start_wrapped<'a>(
        &'a self,
        request: WrappedStartRequest,
        _: &'a HttpWaitCancellation,
    ) -> CoreFuture<'a, SpawnStartOutcome> {
        Box::pin(async move {
            self.0.lock().unwrap().push(request);
            SpawnStartOutcome::Started { pid: 4300 }
        })
    }
    fn spawn_and_wait<'a>(
        &'a self,
        _: WrappedSpawnSpec,
        _: Duration,
        _: &'a HttpWaitCancellation,
    ) -> CoreFuture<'a, SpawnWaitOutcome> {
        Box::pin(async { SpawnWaitOutcome::Failed("synthetic no provider".into()) })
    }
}

/// Records every input frame written to a wrapper, guarded ones included.
#[derive(Default)]
struct Wire(Mutex<Vec<Vec<u8>>>);
impl WrapperTransport for Wire {
    fn send<'a>(
        &'a self,
        _: SessionBinding,
        message: proto::Message,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async move {
            if message.r#type == "pty_input" {
                self.0.lock().unwrap().push(message.data);
            }
            Ok(())
        })
    }
    fn send_guarded<'a>(
        &'a self,
        _: SessionBinding,
        message: proto::Message,
        guard: InputSendGuard<'a>,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async move {
            let mut dispatch = || {
                self.0.lock().unwrap().push(message.data.clone());
                Ok(())
            };
            guard(&mut dispatch)
        })
    }
}

fn engine(
    spawner: Arc<dyn WrappedSessionSpawner>,
) -> (tempfile::TempDir, SessionEngine, UiBinding) {
    engine_with(spawner, Arc::new(Io))
}

fn engine_with(
    spawner: Arc<dyn WrappedSessionSpawner>,
    transport: Arc<dyn WrapperTransport>,
) -> (tempfile::TempDir, SessionEngine, UiBinding) {
    let root = tempfile::tempdir().unwrap();
    let runtime = root.path().join("trial");
    std::fs::create_dir(&runtime).unwrap();
    let paths = RuntimePaths::trial(&runtime, 49692, &root.path().join("installed")).unwrap();
    let core = SessionEngine::new(
        EngineOptions::default(),
        Arc::new(SessionJournal::new(paths, None, JournalOptions::default())),
        transport,
        Arc::new(Io),
        spawner,
        CoreEventBus::new(64).unwrap(),
    );
    let ui = UiBinding {
        connection: UiConnectionId(78),
        auth_epoch: core.auth_epoch(),
    };
    core.attach_ui(ui, None, None).unwrap();
    (root, core, ui)
}

fn spec(provider: &str) -> WrappedSpawnSpec {
    WrappedSpawnSpec {
        registration_metadata: Default::default(),
        spawn_attempt: None,
        registration_proof: None,
        provider: provider.into(),
        cwd: std::path::PathBuf::from("synthetic-cwd"),
        model: String::new(),
        model_selection: String::new(),
        risk_confirmed: false,
        label: "synthetic".into(),
        permission_mode: String::new(),
        sandbox: String::new(),
        ask_for_approval: String::new(),
        route: String::new(),
        utf8_session: false,
        effort: String::new(),
        execution_mode: "interactive".into(),
        permission_preset: String::new(),
        initial_prompt: String::new(),
        subscription_profile_id: String::new(),
        subscription_login: false,
        usage_probe: false,
        grants: InternalSpawnGrants::default(),
        cancellation: TaskCancellation::default(),
    }
}

fn registration(provider: &str, pid: i64, proof: Option<String>) -> RegisterRequest {
    RegisterRequest {
        message: proto::Message {
            provider: provider.into(),
            pid,
            cwd: "synthetic-cwd".into(),
            cols: 80,
            rows: 24,
            ..Default::default()
        },
        spawn_proof: proof,
    }
}

/// The native Start an ordinary or grid start makes (the services in front of
/// it require the dashboard's proof for a `human_only` provider), then the
/// wrapper's registration with the proof that Start issued.
async fn start_and_register(core: &SessionEngine, starts: &Starts, pid: i64) -> SessionBinding {
    let outcome = core
        .start_wrapped(
            WrappedStartRequest {
                spec: spec(PERSON),
                policy: ResolvedSpawnPolicy {
                    base_environment: vec![],
                    route_environment: vec![],
                    subscription_environment: vec![],
                    effective_route: String::new(),
                    current_model: String::new(),
                    resolved_model: String::new(),
                    effort_args: vec![],
                    ordinary_model_args: vec![],
                    ordinary_permission_args: vec![],
                },
                kind: WrappedStartKind::OrdinaryAi { delegation: false },
            },
            &HttpWaitCancellation::default(),
        )
        .await;
    assert_eq!(outcome, SpawnStartOutcome::Started { pid: 4300 });
    let proof = starts
        .0
        .lock()
        .unwrap()
        .pop()
        .and_then(|request| request.spec.registration_proof)
        .expect("a Hub start issues a registration proof");
    core.register(
        registration(PERSON, pid, Some(proof.as_header_value().to_owned())),
        WrapperConnectionId(pid as u64),
        now(),
    )
    .await
    .unwrap()
    .binding
}

async fn send(
    core: &SessionEngine,
    binding: SessionBinding,
    authority: InputAuthority,
) -> InputDisposition {
    core.submit(
        binding,
        InputRequest {
            bytes: b"hello\r".to_vec(),
            authority,
        },
        now(),
        &TaskCancellation::default(),
    )
    .await
    .disposition
}

#[tokio::test]
async fn a_human_only_terminal_session_registers_only_through_a_hub_start() {
    let _guard = declared::install_test_registry(registry());
    let starts = Arc::new(Starts::default());
    let (_root, core, _ui) = engine(starts.clone());
    // A terminal that runs `many-ai-cli wrap` directly carries no proof.
    let refused = core
        .register(
            registration(PERSON, 4201, None),
            WrapperConnectionId(4201),
            now(),
        )
        .await;
    assert!(
        matches!(&refused, Err(SessionError::InvalidRequest(m)) if m == declared::HUMAN_ONLY_DASHBOARD),
        "a manual wrap must be refused"
    );
    // The Hub start that waits for registration serves only automated paths.
    let outcome = core
        .spawn_and_wait(
            spec(PERSON),
            Duration::from_secs(1),
            &HttpWaitCancellation::default(),
        )
        .await;
    assert!(
        matches!(&outcome, SpawnWaitOutcome::Failed(m) if m == declared::HUMAN_ONLY),
        "spawn_and_wait must refuse"
    );
    // The native Start (dashboard) issues a proof, and the session registers.
    let binding = start_and_register(&core, &starts, 4202).await;
    assert_eq!(
        core.snapshot(binding.session).unwrap().provider,
        PERSON.to_string()
    );
    // An ACP provider is still never started as a terminal session, and a
    // plain registered provider still registers by hand.
    let acp = core
        .start_wrapped(
            WrappedStartRequest {
                spec: spec("synthetic-acp"),
                policy: ResolvedSpawnPolicy {
                    base_environment: vec![],
                    route_environment: vec![],
                    subscription_environment: vec![],
                    effective_route: String::new(),
                    current_model: String::new(),
                    resolved_model: String::new(),
                    effort_args: vec![],
                    ordinary_model_args: vec![],
                    ordinary_permission_args: vec![],
                },
                kind: WrappedStartKind::OrdinaryAi { delegation: false },
            },
            &HttpWaitCancellation::default(),
        )
        .await;
    assert_eq!(
        acp,
        SpawnStartOutcome::Failed(declared::ACP_HUMAN_ONLY.into())
    );
    assert!(
        core.register(
            registration("synthetic-plain", 4203, None),
            WrapperConnectionId(4203),
            now(),
        )
        .await
        .is_ok()
    );
}

#[tokio::test]
async fn only_the_dashboard_and_the_first_prompt_type_into_a_human_only_terminal_session() {
    let _guard = declared::install_test_registry(registry());
    let starts = Arc::new(Starts::default());
    let wire = Arc::new(Wire::default());
    let (_root, core, ui) = engine_with(starts.clone(), wire.clone());
    let person = start_and_register(&core, &starts, 4211).await;
    for authority in [InputAuthority::Internal, InputAuthority::GuardedInternal] {
        let disposition = send(&core, person, authority).await;
        assert!(
            matches!(&disposition, InputDisposition::Failed { detail, .. } if detail == declared::HUMAN_ONLY),
            "input from the Hub must be refused: {disposition:?}"
        );
    }
    assert!(
        wire.0.lock().unwrap().is_empty(),
        "nothing from the Hub reached the CLI"
    );
    // The dashboard's typing (delivered onward as `Internal`) and the person's
    // own first prompt reach the CLI.
    for authority in [InputAuthority::Ui(ui), InputAuthority::InitialPrompt] {
        let disposition = send(&core, person, authority).await;
        assert!(
            matches!(disposition, InputDisposition::TransportWritten { .. }),
            "{disposition:?}"
        );
    }
    assert!(
        wire.0
            .lock()
            .unwrap()
            .iter()
            .any(|frame| frame.starts_with(b"hello")),
        "{:?}",
        wire.0.lock().unwrap()
    );
    // A plain registered provider is untouched by the gate.
    let plain = core
        .register(
            registration("synthetic-plain", 4212, None),
            WrapperConnectionId(4212),
            now(),
        )
        .await
        .unwrap()
        .binding;
    assert!(matches!(
        send(&core, plain, InputAuthority::Internal).await,
        InputDisposition::TransportWritten { .. }
    ));
}

#[tokio::test]
async fn only_a_person_answers_the_permission_of_a_human_only_terminal_session() {
    let _guard = declared::install_test_registry(registry());
    let starts = Arc::new(Starts::default());
    let (_root, core, _ui) = engine(starts.clone());
    let person = start_and_register(&core, &starts, 4221).await;
    for origin in [
        NativeActionOrigin::Batch,
        NativeActionOrigin::OneTap { nonce: "n".into() },
        NativeActionOrigin::Automatic {
            rule_id: "r".into(),
        },
        NativeActionOrigin::ApproveAll,
    ] {
        let result = core
            .prepare_and_send(
                NativeActionRequest {
                    binding: ApprovalActionBinding {
                        session: person,
                        candidate_key: "k".into(),
                        source_epoch: Default::default(),
                        sig: "s".into(),
                    },
                    selection: NativeActionSelection::ApproveOnce,
                    origin,
                },
                &TaskCancellation::default(),
            )
            .await;
        assert!(matches!(result, Err(ApprovalActionError::HumanOnly)));
    }
    // The person's own answer passes the gate (it then fails only because no
    // approval is on screen in this synthetic session).
    let result = core
        .prepare_and_send(
            NativeActionRequest {
                binding: ApprovalActionBinding {
                    session: person,
                    candidate_key: "k".into(),
                    source_epoch: Default::default(),
                    sig: "s".into(),
                },
                selection: NativeActionSelection::ApproveOnce,
                origin: NativeActionOrigin::User,
            },
            &TaskCancellation::default(),
        )
        .await;
    assert!(!matches!(result, Err(ApprovalActionError::HumanOnly)));
}

/// An engine over the real record store (`HandoffStore`) of a runtime root. A
/// second engine over the same root is a Hub that restarted.
fn engine_over(root: &std::path::Path, spawner: Arc<dyn WrappedSessionSpawner>) -> SessionEngine {
    let paths = RuntimePaths::trial(&root.join("trial"), 49693, &root.join("installed")).unwrap();
    SessionEngine::new(
        EngineOptions {
            record_index: Some(Arc::new(crate::orchestration::handoff::HandoffStore::new(
                paths.clone(),
            ))),
            ..Default::default()
        },
        Arc::new(SessionJournal::new(paths, None, JournalOptions::default())),
        Arc::new(Io),
        Arc::new(Io),
        spawner,
        CoreEventBus::new(64).unwrap(),
    )
}

fn reattach_of(provider: &str, session_id: i64, pid: i64) -> ReattachRequest {
    ReattachRequest {
        message: proto::Message {
            provider: provider.into(),
            session_id,
            pid,
            cwd: "synthetic-cwd".into(),
            cols: 80,
            rows: 24,
            ..Default::default()
        },
        restored_metadata: None,
    }
}

/// A reattach carries no one-use proof, so an invented number must not register
/// a person-only terminal session. A dropped socket (the live session) and a
/// Hub restart (a recorded launch) still come back.
#[tokio::test]
async fn a_human_only_terminal_session_reattaches_only_to_a_launch_the_hub_knows() {
    let _guard = declared::install_test_registry(registry());
    let starts = Arc::new(Starts::default());
    let (_root, core, _ui) = engine(starts.clone());
    let invented = core
        .reattach(
            reattach_of(PERSON, 9999, 4301),
            WrapperConnectionId(4301),
            now(),
        )
        .await;
    assert!(
        matches!(&invented, Err(SessionError::InvalidRequest(m)) if m == declared::HUMAN_ONLY_DASHBOARD),
        "an invented number must be refused"
    );
    assert!(core.snapshot(LiveSessionId(9999)).is_none());
    // The live session of that number and provider reattaches.
    let live = start_and_register(&core, &starts, 4302).await;
    let back = core
        .reattach(
            reattach_of(PERSON, live.session.0, 4302),
            WrapperConnectionId(4303),
            now(),
        )
        .await
        // A reattachment holds the persistence order until it is dropped.
        .map(|reattached| reattached.binding);
    assert!(back.is_ok(), "{:?}", back.err());
    // An ordinary provider is not held to this check.
    let other = core
        .reattach(
            reattach_of("synthetic-plain", 7777, 4399),
            WrapperConnectionId(4304),
            now(),
        )
        .await
        .map(|reattached| reattached.binding);
    assert!(other.is_ok(), "an ordinary provider reattaches as before");
}

/// A Hub that restarted finds the launch in its own record (written whether or
/// not handoff recording is on: nothing here ever appends a handoff record),
/// and a launch that ended, or a number nobody started, is refused.
#[tokio::test]
async fn a_restarted_hub_reattaches_a_running_human_only_launch_but_not_an_ended_or_invented_one() {
    let _guard = declared::install_test_registry(registry());
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("trial")).unwrap();
    let starts = Arc::new(Starts::default());
    let first = engine_over(root.path(), starts.clone());
    let live = start_and_register(&first, &starts, 4310).await;
    let started_at = first.snapshot(live.session).unwrap().started_at;
    let ended = start_and_register(&first, &starts, 4311).await;
    first
        .observe_end(
            ended,
            SessionEnd {
                declared_state: "completed".into(),
                exit_code: 0,
                reason: String::new(),
            },
            now(),
        )
        .unwrap();
    let ended_at = first.snapshot(ended.session).unwrap().started_at;
    // The restarted Hub: a new engine over the same runtime root.
    let restarted = engine_over(root.path(), Arc::new(Starts::default()));
    let back = ask_to_reattach(&restarted, live.session.0, &started_at, 4312).await;
    assert!(back.is_ok(), "{:?}", back.err());
    let ended_back = ask_to_reattach(&restarted, ended.session.0, &ended_at, 4313).await;
    assert!(
        matches!(&ended_back, Err(SessionError::InvalidRequest(m)) if m == declared::HUMAN_ONLY_DASHBOARD),
        "an ended launch must not come back"
    );
    let invented = ask_to_reattach(&restarted, 9999, &started_at, 4314).await;
    assert!(invented.is_err());
    assert!(restarted.snapshot(LiveSessionId(9999)).is_none());
}

async fn ask_to_reattach(
    core: &SessionEngine,
    id: i64,
    started_at: &str,
    pid: i64,
) -> Result<SessionBinding, SessionError> {
    let mut request = reattach_of(PERSON, id, pid);
    request.message.started_at = started_at.into();
    core.reattach(request, WrapperConnectionId(pid as u64), now())
        .await
        // A reattachment holds the persistence order until it is dropped.
        .map(|reattached| reattached.binding)
}

/// A connected session is not "live" for a second wrapper that claims its
/// number: that would either pass the gate and be renumbered into a duplicate
/// (a person-only session minted without the dashboard's start) or be refused.
/// The same process coming back is still accepted.
#[tokio::test]
async fn a_second_wrapper_cannot_claim_a_connected_human_only_session_number() {
    let _guard = declared::install_test_registry(registry());
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("trial")).unwrap();
    let starts = Arc::new(Starts::default());
    let core = engine_over(root.path(), starts.clone());
    let live = start_and_register(&core, &starts, 4320).await;
    let started_at = core.snapshot(live.session).unwrap().started_at;
    let before = core.snapshots().len();
    let stranger = ask_to_reattach(&core, live.session.0, &started_at, 4321).await;
    assert!(
        matches!(&stranger, Err(SessionError::InvalidRequest(m)) if m == declared::HUMAN_ONLY_DASHBOARD),
        "another process must not take (or be renumbered from) a connected session"
    );
    assert_eq!(core.snapshots().len(), before, "no duplicate session");
    let same = ask_to_reattach(&core, live.session.0, &started_at, 4320).await;
    assert!(same.is_ok(), "{:?}", same.err());
}

/// Dismissing a connected person-only session ends its recorded launch and
/// marks it dismissed, so the number cannot be re-attached afterwards (with no
/// Hub restart in between either).
#[tokio::test]
async fn a_dismissed_human_only_session_cannot_be_reattached() {
    let _guard = declared::install_test_registry(registry());
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("trial")).unwrap();
    let starts = Arc::new(Starts::default());
    let core = engine_over(root.path(), starts.clone());
    let live = start_and_register(&core, &starts, 4330).await;
    let started_at = core.snapshot(live.session).unwrap().started_at;
    core.dismiss(live.session, now()).unwrap();
    let again = ask_to_reattach(&core, live.session.0, &started_at, 4330).await;
    assert!(again.is_err(), "a dismissed session must not come back");
    assert!(core.snapshot(live.session).is_none());
    // Nor after a restart: the recorded launch went with the dismissal.
    let restarted = engine_over(root.path(), Arc::new(Starts::default()));
    let after = ask_to_reattach(&restarted, live.session.0, &started_at, 4331).await;
    assert!(after.is_err());
}

/// A launch row written for a registration that then fails is taken back.
#[test]
fn a_recorded_launch_is_taken_back_unless_the_registration_goes_through() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("trial")).unwrap();
    let paths = RuntimePaths::trial(
        &root.path().join("trial"),
        49694,
        &root.path().join("installed"),
    )
    .unwrap();
    let index: Arc<dyn SessionRecordIndex> =
        Arc::new(crate::orchestration::handoff::HandoffStore::new(paths));
    for (kept, number) in [(false, 11), (true, 12)] {
        index.save_launch("20261214", number, PERSON).unwrap();
        drop(crate::terminal::session::lifecycle::LaunchRow {
            index: index.clone(),
            day: "20261214".into(),
            number,
            kept,
        });
        assert_eq!(index.launch_recorded("20261214", number, PERSON), kept);
    }
}
