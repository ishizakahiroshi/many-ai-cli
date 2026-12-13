use super::*;
use crate::{
    config::RuntimePaths,
    profile::registry::{Registry, default_adapters, embedded_definitions},
    proto::{self, provider::Layers},
    terminal::{
        events::CoreEventBus,
        journal::{JournalOptions, SessionJournal},
        session::EngineOptions,
    },
};
use std::{sync::Mutex, time::Duration};

#[test]
fn pinned_go_source_extracted_grid_spec_and_layout_corpus() {
    #[derive(serde::Deserialize)]
    struct Case {
        preset: String,
        count: i64,
        label_prefix: String,
        provider: String,
        layout: String,
        specs: Vec<(String, String)>,
    }
    let cases: Vec<Case> = serde_json::from_str(include_str!("go-specs.json")).unwrap();
    assert_eq!(cases.len(), 72);
    let tmp = tempfile::tempdir().unwrap();
    let cwd = tmp.path().join("project");
    let home = tmp.path().join("home");
    std::fs::create_dir(&cwd).unwrap();
    std::fs::create_dir(&home).unwrap();
    for case in cases {
        let body = GridRequest {
            preset: case.preset,
            count: case.count,
            label_prefix: case.label_prefix,
            provider: case.provider,
            ..Default::default()
        };
        let plan = body.plan(&cwd, &home, |_| Ok(true)).unwrap();
        assert_eq!(plan.layout, case.layout);
        assert_eq!(plan.specs, case.specs);
    }
}

#[test]
fn source_validation_order_labels_and_layout_boundaries() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let cwd = tmp.path().join("project");
    std::fs::create_dir(&home).unwrap();
    std::fs::create_dir(&cwd).unwrap();
    let mut body = GridRequest {
        preset: "invalid".into(),
        count: 0,
        layout: "invalid".into(),
        ..Default::default()
    };
    assert_eq!(
        body.plan(&cwd, &home, |_| panic!(
            "invalid preset must precede registry"
        ))
        .err()
        .unwrap()
        .detail,
        "invalid preset"
    );
    body.preset = "shell".into();
    assert_eq!(
        body.plan(&cwd, &home, |_| panic!()).err().unwrap().detail,
        "invalid layout"
    );
    body.layout.clear();
    assert_eq!(
        body.plan(&cwd, &home, |_| panic!()).err().unwrap().detail,
        "count must be 1-18"
    );
    for (count, expected) in [
        (1, "1x1"),
        (2, "1x2"),
        (3, "2x2"),
        (4, "2x2"),
        (5, "2x3"),
        (6, "2x3"),
        (7, "3x3"),
        (9, "3x3"),
        (10, "4x3"),
        (12, "4x3"),
        (13, "6x3"),
        (18, "6x3"),
    ] {
        body.count = count;
        let plan = body
            .plan(&cwd, &home, |_| panic!("shell ignores AI provider lookup"))
            .unwrap();
        assert_eq!(plan.layout, expected);
        assert_eq!(plan.specs.len(), count as usize);
        assert_eq!(plan.specs.last().unwrap().1, format!("grid-{count}"));
    }
    body.provider = "-ignored".into();
    assert_eq!(
        body.plan(&cwd, &home, |_| panic!()).err().unwrap().detail,
        "invalid provider"
    );
    body.provider = "custom-ai".into();
    body.preset = "ai+shell".into();
    body.count = 3;
    body.label_prefix = "日本語".into();
    let plan = body.plan(&cwd, &home, |p| Ok(p == "custom-ai")).unwrap();
    assert_eq!(
        plan.specs,
        vec![
            ("custom-ai".into(), "日本語-custom-ai-1".into()),
            ("shell".into(), "日本語-shell-1".into()),
            ("shell".into(), "日本語-shell-2".into())
        ]
    );
    body.provider = "shell".into();
    assert_eq!(
        body.plan(&cwd, &home, |_| panic!()).err().unwrap().detail,
        "invalid ai provider for ai+shell preset"
    );
}
#[test]
fn go_wire_rejects_earlier_invalid_duplicate_and_accepts_null() {
    assert!(crate::proto::wire::decode::<GridRequest>(br#"{"count":"bad","count":2}"#).is_err());
    let request = crate::proto::wire::decode::<GridRequest>(
        br#"{"preset":"shell","count":null,"COUNT":2,"provider":null}"#,
    )
    .unwrap();
    assert_eq!(request.count, 2);
    assert_eq!(request.provider, "");
}
struct Capture {
    requests: Mutex<Vec<WrappedStartRequest>>,
    fail_at: usize,
}
impl WrappedSessionSpawner for Capture {
    fn start_wrapped<'a>(
        &'a self,
        request: WrappedStartRequest,
        _: &'a HttpWaitCancellation,
    ) -> CoreFuture<'a, SpawnStartOutcome> {
        Box::pin(async move {
            let mut requests = self.requests.lock().unwrap();
            requests.push(request);
            if requests.len() == self.fail_at {
                SpawnStartOutcome::Failed("synthetic native failure".into())
            } else {
                SpawnStartOutcome::Started {
                    pid: 100 + requests.len() as u32,
                }
            }
        })
    }
    fn spawn_and_wait<'a>(
        &'a self,
        _: WrappedSpawnSpec,
        _: Duration,
        _: &'a HttpWaitCancellation,
    ) -> CoreFuture<'a, SpawnWaitOutcome> {
        Box::pin(async { panic!("grid never waits for registration") })
    }
}
struct Boundary;
impl WrapperTransport for Boundary {
    fn send<'a>(
        &'a self,
        _: SessionBinding,
        _: proto::Message,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async { panic!("grid has no invented session transport") })
    }
}
impl CoreEffectSink for Boundary {
    fn apply<'a>(&'a self, _: CoreEffects) -> CoreFuture<'a, Result<(), CoreEffectFailure>> {
        Box::pin(async { panic!("grid has no invented registry") })
    }
}
#[tokio::test]
async fn native_start_only_partial_failure_retains_exact_pending_proof() {
    let tmp = tempfile::tempdir().unwrap();
    let cwd = tmp.path().join("project");
    let home = tmp.path().join("home");
    let trial = tmp.path().join("trial");
    let installed = tmp.path().join("installed");
    for path in [&cwd, &home, &trial, &installed] {
        std::fs::create_dir(path).unwrap();
    }
    let paths = RuntimePaths::trial(&trial, 49182, &installed).unwrap();
    let capture = Arc::new(Capture {
        requests: Mutex::new(vec![]),
        fail_at: 2,
    });
    let core = Arc::new(SessionEngine::new(
        EngineOptions::default(),
        Arc::new(SessionJournal::new(
            paths,
            None,
            JournalOptions {
                session_enabled: false,
                max_bytes: 0,
            },
        )),
        Arc::new(Boundary),
        Arc::new(Boundary),
        capture.clone(),
        CoreEventBus::new(16).unwrap(),
    ));
    let registry = Registry::build(
        Layers {
            embedded: Some(embedded_definitions().unwrap()),
            ..Default::default()
        },
        &default_adapters(),
    );
    let tasks = crate::hub::task_owner::HubTaskOwner::new(tokio::runtime::Handle::current());
    let service = Arc::new(GridSpawn::new(Dependencies {
        core: core.clone(),
        registry: Arc::new(move || Ok(registry.clone())),
        hub_cwd: cwd.clone(),
        home,
        environment: vec!["SYNTHETIC_GRID=1".into()],
        tasks: tasks.handle(),
    }));
    let body = GridRequest {
        preset: "ai+shell".into(),
        provider: "codex".into(),
        count: 3,
        ..Default::default()
    };
    let result = service
        .spawn(
            body,
            &VerifiedConfirmationRequest::after_server_authentication(core.auth_epoch()),
        )
        .await;
    assert_eq!(result.err().unwrap().code, "spawn_error");
    {
        let requests = capture.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        let first = &requests[0];
        let second = &requests[1];
        assert_eq!(first.kind, WrappedStartKind::Grid);
        assert_eq!(first.spec.provider, "codex");
        assert_eq!(second.spec.provider, "shell");
        assert!(first.spec.registration_proof.is_some());
        assert_ne!(first.spec.spawn_attempt, second.spec.spawn_attempt);
        assert_eq!(first.policy.base_environment, vec!["SYNTHETIC_GRID=1"]);
        assert!(first.policy.resolved_model.is_empty());
        assert!(first.spec.permission_mode.is_empty());
        assert!(
            core.peek_spawn_metadata(first.spec.spawn_attempt.unwrap(), "codex")
                .is_some()
        );
        assert!(core.begin_provider_update("codex").is_err());
        assert!(core.registered_session_ids().is_empty());
    }
    tasks.stop_requests();
    tasks.drain_requests().await;
}

#[tokio::test]
async fn spawn_correlation_grid_partial_failure_retains_all_accepted_starts() {
    let tmp = tempfile::tempdir().unwrap();
    let cwd = tmp.path().join("project");
    let home = tmp.path().join("home");
    let trial = tmp.path().join("trial");
    let installed = tmp.path().join("installed");
    for path in [&cwd, &home, &trial, &installed] {
        std::fs::create_dir(path).unwrap();
    }
    let paths = RuntimePaths::trial(&trial, 49182, &installed).unwrap();
    let capture = Arc::new(Capture {
        requests: Mutex::new(vec![]),
        fail_at: 3,
    });
    let core = Arc::new(SessionEngine::new(
        EngineOptions::default(),
        Arc::new(SessionJournal::new(
            paths,
            None,
            JournalOptions {
                session_enabled: false,
                max_bytes: 0,
            },
        )),
        Arc::new(Boundary),
        Arc::new(Boundary),
        capture.clone(),
        CoreEventBus::new(16).unwrap(),
    ));
    let registry = Registry::build(
        Layers {
            embedded: Some(embedded_definitions().unwrap()),
            ..Default::default()
        },
        &default_adapters(),
    );
    let tasks = crate::hub::task_owner::HubTaskOwner::new(tokio::runtime::Handle::current());
    let service = Arc::new(GridSpawn::new(Dependencies {
        core: core.clone(),
        registry: Arc::new(move || Ok(registry.clone())),
        hub_cwd: cwd.clone(),
        home,
        environment: vec!["SYNTHETIC_GRID=1".into()],
        tasks: tasks.handle(),
    }));
    let body = GridRequest {
        client_request_id: "request_grid-1".into(),
        preset: "ai+shell".into(),
        provider: "codex".into(),
        count: 3,
        ..Default::default()
    };
    let result = service
        .spawn(
            body,
            &VerifiedConfirmationRequest::after_server_authentication(core.auth_epoch()),
        )
        .await;
    assert_eq!(result.err().unwrap().code, "spawn_error");
    {
        let requests = capture.requests.lock().unwrap();
        assert_eq!(requests.len(), 3);
        assert!(
            requests
                .iter()
                .all(|r| r.spec.registration_metadata.client_request_id == "request_grid-1")
        );
        let first = &requests[0];
        let second = &requests[1];
        assert_eq!(first.kind, WrappedStartKind::Grid);
        assert_eq!(first.spec.provider, "codex");
        assert_eq!(second.spec.provider, "shell");
        assert!(first.spec.registration_proof.is_some());
        assert_ne!(first.spec.spawn_attempt, second.spec.spawn_attempt);
        assert_eq!(first.policy.base_environment, vec!["SYNTHETIC_GRID=1"]);
        assert!(first.policy.resolved_model.is_empty());
        assert!(first.spec.permission_mode.is_empty());
        assert!(
            core.peek_spawn_metadata(first.spec.spawn_attempt.unwrap(), "codex")
                .is_some()
        );
        assert_eq!(
            core.peek_spawn_metadata(first.spec.spawn_attempt.unwrap(), "codex")
                .unwrap()
                .client_request_id,
            "request_grid-1"
        );
        assert!(core.begin_provider_update("codex").is_err());
        assert!(core.registered_session_ids().is_empty());
    }
    let registrations: Vec<_> = {
        let requests = capture.requests.lock().unwrap();
        requests
            .iter()
            .take(2)
            .enumerate()
            .map(|(index, request)| RegisterRequest {
                message: proto::Message {
                    provider: request.spec.provider.clone(),
                    cwd: request.spec.cwd.to_string_lossy().into_owned(),
                    label: request.spec.label.clone(),
                    pid: 51 + index as i64,
                    cols: 120,
                    rows: 30,
                    ..Default::default()
                },
                spawn_proof: request
                    .spec
                    .registration_proof
                    .as_ref()
                    .map(|proof| proof.as_header_value().to_owned()),
            })
            .collect()
    };
    for (index, registration) in registrations.into_iter().enumerate() {
        let registered = core
            .register(
                registration,
                WrapperConnectionId(index as u64 + 1),
                crate::proto::time::UNIX_EPOCH + Duration::from_secs(1767323045),
            )
            .await
            .unwrap();
        assert_eq!(registered.snapshot.client_request_id, "request_grid-1");
        assert!(!registered.snapshot.started_at.is_empty());
    }
    let snapshots = core.snapshots();
    assert_eq!(snapshots.len(), 2);
    assert!(
        snapshots
            .iter()
            .all(|snapshot| snapshot.client_request_id == "request_grid-1")
    );
    tasks.stop_requests();
    tasks.drain_requests().await;
}

#[test]
fn spawn_correlation_grid_schema_and_validation_precede_registry() {
    let valid: GridRequest = crate::proto::decode_http_json(
        br#"{"preset":"shell","count":2,"client_request_id":"grid-1"}"#,
    )
    .unwrap();
    assert_eq!(valid.client_request_id, "grid-1");
    let old: GridRequest =
        crate::proto::decode_http_json(br#"{"preset":"shell","count":2}"#).unwrap();
    assert!(old.client_request_id.is_empty());
    let invalid = GridRequest {
        client_request_id: "bad request".into(),
        ..Default::default()
    };
    assert_eq!(
        invalid
            .plan(
                std::path::Path::new("missing"),
                std::path::Path::new("missing"),
                |_| panic!("must validate first")
            )
            .err()
            .unwrap()
            .detail,
        "invalid client_request_id"
    );
}

#[tokio::test]
async fn an_acp_provider_is_refused_by_the_grid() {
    let tmp = tempfile::tempdir().unwrap();
    let cwd = tmp.path().join("project");
    let home = tmp.path().join("home");
    let trial = tmp.path().join("trial");
    let installed = tmp.path().join("installed");
    for path in [&cwd, &home, &trial, &installed] {
        std::fs::create_dir(path).unwrap();
    }
    let paths = RuntimePaths::trial(&trial, 49183, &installed).unwrap();
    let capture = Arc::new(Capture {
        requests: Mutex::new(vec![]),
        fail_at: 0,
    });
    let core = Arc::new(SessionEngine::new(
        EngineOptions::default(),
        Arc::new(SessionJournal::new(
            paths,
            None,
            JournalOptions {
                session_enabled: false,
                max_bytes: 0,
            },
        )),
        Arc::new(Boundary),
        Arc::new(Boundary),
        capture.clone(),
        CoreEventBus::new(16).unwrap(),
    ));
    let registry = Registry::build(
        Layers {
            embedded: Some(embedded_definitions().unwrap()),
            user: Some(vec![crate::proto::provider::Definition {
                schema_version: 1,
                id: "fixture-acp".into(),
                display_name: "Fixture ACP".into(),
                connection: "acp".into(),
                launch: Some(crate::proto::provider::LaunchDefinition {
                    executable: "fixture-acp-bin".into(),
                    ..Default::default()
                }),
                ..Default::default()
            }]),
            ..Default::default()
        },
        &default_adapters(),
    );
    let tasks = crate::hub::task_owner::HubTaskOwner::new(tokio::runtime::Handle::current());
    let service = Arc::new(GridSpawn::new(Dependencies {
        core: core.clone(),
        registry: Arc::new(move || Ok(registry.clone())),
        hub_cwd: cwd,
        home,
        environment: vec![],
        tasks: tasks.handle(),
    }));
    let body = GridRequest {
        preset: "ai+shell".into(),
        provider: "fixture-acp".into(),
        count: 2,
        ..Default::default()
    };
    let result = service
        .spawn(
            body,
            &VerifiedConfirmationRequest::after_server_authentication(core.auth_epoch()),
        )
        .await;
    assert_eq!(
        result.err().unwrap().detail,
        "invalid ai provider for ai+shell preset"
    );
    assert!(capture.requests.lock().unwrap().is_empty());
}

/// A terminal provider declared `human_only` opens in a grid only when the
/// dashboard's proof came with the start.
#[tokio::test]
async fn a_human_only_provider_opens_in_a_grid_only_from_the_dashboard() {
    let tmp = tempfile::tempdir().unwrap();
    let cwd = tmp.path().join("project");
    let home = tmp.path().join("home");
    let trial = tmp.path().join("trial");
    let installed = tmp.path().join("installed");
    for path in [&cwd, &home, &trial, &installed] {
        std::fs::create_dir(path).unwrap();
    }
    let paths = RuntimePaths::trial(&trial, 49184, &installed).unwrap();
    let capture = Arc::new(Capture {
        requests: Mutex::new(vec![]),
        fail_at: 0,
    });
    let core = Arc::new(SessionEngine::new(
        EngineOptions::default(),
        Arc::new(SessionJournal::new(
            paths,
            None,
            JournalOptions {
                session_enabled: false,
                max_bytes: 0,
            },
        )),
        Arc::new(Boundary),
        Arc::new(Boundary),
        capture.clone(),
        CoreEventBus::new(16).unwrap(),
    ));
    let registry = Registry::build(
        Layers {
            embedded: Some(embedded_definitions().unwrap()),
            user: Some(vec![
                crate::proto::provider::Definition {
                    schema_version: 1,
                    id: "fixture-person".into(),
                    display_name: "Fixture Person".into(),
                    human_only: true,
                    launch: Some(crate::proto::provider::LaunchDefinition {
                        executable: "fixture-person-bin".into(),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                crate::proto::provider::Definition {
                    schema_version: 1,
                    id: "fixture-person-auto".into(),
                    display_name: "Fixture Person Auto".into(),
                    human_only: true,
                    launch: Some(crate::proto::provider::LaunchDefinition {
                        executable: "fixture-person-bin".into(),
                        args: vec![format!(
                            "{}=1",
                            crate::profile::declared::AUTO_APPROVE_ARGS[0]
                        )],
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            ]),
            ..Default::default()
        },
        &default_adapters(),
    );
    let tasks = crate::hub::task_owner::HubTaskOwner::new(tokio::runtime::Handle::current());
    let service = Arc::new(GridSpawn::new(Dependencies {
        core: core.clone(),
        registry: Arc::new(move || Ok(registry.clone())),
        hub_cwd: cwd,
        home,
        environment: vec![],
        tasks: tasks.handle(),
    }));
    let body = || GridRequest {
        preset: "ai+shell".into(),
        provider: "fixture-person".into(),
        count: 2,
        ..Default::default()
    };
    let epoch = core.auth_epoch();
    let token_only = VerifiedConfirmationRequest::after_server_authentication(epoch);
    let error = service.spawn(body(), &token_only).await.err().unwrap();
    assert_eq!(
        (error.status, error.code, error.detail),
        (
            403,
            "dashboard_required",
            crate::profile::declared::HUMAN_ONLY_DASHBOARD
        )
    );
    assert!(capture.requests.lock().unwrap().is_empty());
    let dashboard = VerifiedConfirmationRequest::after_server_authentication(epoch)
        .with_ui_origin(Some(VerifiedUiOrigin::after_server_verification(epoch)));
    // A terminal `human_only` definition with an auto-approve flag still
    // requires the signed-in dashboard, and opens once asked from the
    // dashboard.
    let auto = || {
        let mut req = body();
        req.provider = "fixture-person-auto".into();
        req
    };
    assert_eq!(
        service.spawn(auto(), &token_only).await.err().unwrap(),
        crate::application::ordinary_spawn::DASHBOARD_REQUIRED
    );
    assert!(capture.requests.lock().unwrap().is_empty());
    let auto_result = service.spawn(auto(), &dashboard).await.unwrap();
    assert_eq!(auto_result.count, 2);
    let result = service.spawn(body(), &dashboard).await.unwrap();
    assert_eq!(result.count, 2);
    {
        let requests = capture.requests.lock().unwrap();
        assert_eq!(requests[0].spec.provider, "fixture-person-auto");
        assert_eq!(requests[2].spec.provider, "fixture-person");
    }
    // A shell-only grid never asks about a provider.
    let shells = GridRequest {
        preset: "shell".into(),
        count: 1,
        ..Default::default()
    };
    assert!(service.spawn(shells, &token_only).await.is_ok());
}

/// A network share or device path as the grid's folder is refused by its
/// spelling, before any file system call reaches the other host.
#[test]
fn a_grid_folder_that_is_a_network_share_or_device_path_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let cwd = tmp.path().join("project");
    std::fs::create_dir(&home).unwrap();
    std::fs::create_dir(&cwd).unwrap();
    for bad in [r"\\h\s\p", "//h/s/p", r"\\?\UNC\h\s", r"\\.\pipe\x"] {
        let body = GridRequest {
            preset: "shell".into(),
            count: 1,
            cwd: bad.into(),
            ..Default::default()
        };
        let error = body.plan(&cwd, &home, |_| Ok(true)).err().unwrap();
        assert_eq!(
            (error.status, error.detail),
            (400, "cwd must be a local folder"),
            "{bad}"
        );
    }
    if cfg!(windows) {
        let verbatim = GridRequest {
            preset: "shell".into(),
            count: 1,
            cwd: format!(r"\\?\{}", cwd.display()),
            ..Default::default()
        };
        let planned = verbatim.plan(&cwd, &home, |_| Ok(true));
        assert!(
            planned
                .as_ref()
                .err()
                .is_none_or(|e| e.detail != "cwd must be a local folder"),
            "the verbatim spelling of a local disk path is a local folder"
        );
    }
}
