use super::*;
use crate::{
    config::{Config, RuntimePaths},
    orchestration::child_launch::worktree::WorktreeGit,
    profile::registry::{Registry, default_adapters, embedded_definitions},
    proto::{self, provider::Layers, time::UNIX_EPOCH},
    terminal::{
        events::CoreEventBus,
        journal::{JournalOptions, SessionJournal},
        session::EngineOptions,
    },
};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

struct Capture {
    requests: Mutex<Vec<WrappedStartRequest>>,
    outcome: SpawnStartOutcome,
    gate: Mutex<Option<Arc<tokio::sync::Notify>>>,
    entered: tokio::sync::Notify,
}
impl WrappedSessionSpawner for Capture {
    fn start_wrapped<'a>(
        &'a self,
        request: WrappedStartRequest,
        _: &'a HttpWaitCancellation,
    ) -> CoreFuture<'a, SpawnStartOutcome> {
        Box::pin(async move {
            self.requests.lock().unwrap().push(request);
            let gate = self.gate.lock().unwrap().clone();
            self.entered.notify_one();
            if let Some(gate) = gate {
                gate.notified().await;
            }
            self.outcome.clone()
        })
    }
    fn spawn_and_wait<'a>(
        &'a self,
        _: WrappedSpawnSpec,
        _: Duration,
        _: &'a HttpWaitCancellation,
    ) -> CoreFuture<'a, SpawnWaitOutcome> {
        Box::pin(async { panic!("ordinary HTTP launch must use native Start") })
    }
}
#[derive(Default)]
struct Policy(AtomicUsize);
impl SpawnLaunchPolicy for Policy {
    fn resolve(
        &self,
        spec: &WrappedSpawnSpec,
        base: &[String],
    ) -> std::io::Result<ResolvedSpawnPolicy> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(ResolvedSpawnPolicy {
            base_environment: base.to_vec(),
            route_environment: vec![],
            subscription_environment: vec![],
            effective_route: String::new(),
            current_model: spec.model.clone(),
            resolved_model: spec.model.clone(),
            effort_args: vec![],
            ordinary_model_args: vec![],
            ordinary_permission_args: vec![],
        })
    }
    fn folder_trust(&self, _: &WrappedSpawnSpec, _: &[String]) -> std::io::Result<()> {
        panic!("caller cannot perform native folder trust")
    }
    fn registered_model(&self, _: &str, _: &str) -> std::io::Result<()> {
        panic!("caller cannot record native model")
    }
}
#[derive(Default)]
struct Hooks {
    registered: AtomicUsize,
    warnings: AtomicUsize,
    messages: Mutex<Vec<&'static str>>,
}
impl OrdinarySpawnHooks for Hooks {
    fn registered<'a>(
        &'a self,
        _: SessionBinding,
        _: SpawnRegistrationMetadata,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async move {
            self.registered.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    }
    fn warning(&self, operation: &'static str) {
        self.warnings.fetch_add(1, Ordering::SeqCst);
        self.messages.lock().unwrap().push(operation);
    }
}
struct Boundary;
impl WrapperTransport for Boundary {
    fn send<'a>(
        &'a self,
        _: SessionBinding,
        _: proto::Message,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async { panic!("native acceptance does not emit wrapper commands") })
    }
}
impl CoreEffectSink for Boundary {
    fn apply<'a>(&'a self, _: CoreEffects) -> CoreFuture<'a, Result<(), CoreEffectFailure>> {
        Box::pin(async { panic!("native acceptance does not create sessions") })
    }
}
struct Fixture {
    paths: RuntimePaths,
    /// The providers the service sees (embedded plus the fixture's own).
    registry: Registry,
    service: Arc<OrdinarySpawnService>,
    capture: Arc<Capture>,
    policy: Arc<Policy>,
    hooks: Arc<Hooks>,
    repo: PathBuf,
    retained: Arc<RetainedWorktrees>,
    git: PathBuf,
    env: BTreeMap<OsString, Option<OsString>>,
    _tasks: crate::hub::task_owner::HubTaskOwner,
    // Last: fields drop in this order, and on Windows the folder cannot be
    // removed while a field above still holds a file inside it.
    _root: tempfile::TempDir,
}
impl Fixture {
    fn new(outcome: SpawnStartOutcome) -> Self {
        crate::process::git::test_gate::hold_real_git_slot();
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("isolated-home");
        let repo = root.path().join("repository");
        let trial = root.path().join("trial");
        let installed = root.path().join("installed");
        for dir in [&home, &repo, &trial, &installed] {
            std::fs::create_dir(dir).unwrap();
        }
        let empty = root.path().join("empty-config");
        std::fs::write(&empty, "").unwrap();
        let template = root.path().join("empty-templates");
        std::fs::create_dir(&template).unwrap();
        let git = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .map(|p| p.join(if cfg!(windows) { "git.exe" } else { "git" }))
            .find(|p| p.is_file())
            .expect("ordinary worktree tests require Git on PATH");
        let mut env = BTreeMap::<OsString, Option<OsString>>::new();
        for key in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_COMMON_DIR",
            "GIT_CONFIG",
            "GIT_CONFIG_PARAMETERS",
            "GIT_OBJECT_DIRECTORY",
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            "GIT_CONFIG_SYSTEM",
            "GIT_EXEC_PATH",
            "GIT_NAMESPACE",
        ] {
            env.insert(key.into(), None);
        }
        for (key, value) in [
            ("HOME", home.as_os_str()),
            ("USERPROFILE", home.as_os_str()),
            ("GIT_CONFIG_GLOBAL", empty.as_os_str()),
            ("GIT_TEMPLATE_DIR", template.as_os_str()),
        ] {
            env.insert(key.into(), Some(value.to_owned()));
        }
        for (key, value) in [
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_CONFIG_COUNT", "0"),
            ("GIT_TERMINAL_PROMPT", "0"),
            ("GIT_AUTHOR_NAME", "Synthetic"),
            ("GIT_AUTHOR_EMAIL", "fixture@example.invalid"),
            ("GIT_COMMITTER_NAME", "Synthetic"),
            ("GIT_COMMITTER_EMAIL", "fixture@example.invalid"),
        ] {
            env.insert(key.into(), Some(value.into()));
        }
        for argv in [
            vec!["init", "-q"],
            vec![
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "synthetic",
            ],
        ] {
            let mut command = std::process::Command::new(&git);
            command.current_dir(&repo).args(argv);
            for (key, value) in &env {
                if let Some(value) = value {
                    command.env(key, value);
                } else {
                    command.env_remove(key);
                }
            }
            let output = command.output().unwrap();
            assert!(
                output.status.success(),
                "synthetic Git init: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        let paths = RuntimePaths::trial(&trial, 49181, &installed).unwrap();
        let config = Arc::new(ConfigStore::new(paths.clone(), Config::defaults(&paths)).unwrap());
        let bus = CoreEventBus::new(32).unwrap();
        let capture = Arc::new(Capture {
            requests: Mutex::new(vec![]),
            outcome,
            gate: Mutex::new(None),
            entered: tokio::sync::Notify::new(),
        });
        let core = Arc::new(SessionEngine::new(
            EngineOptions::default(),
            Arc::new(SessionJournal::new(
                paths.clone(),
                None,
                JournalOptions {
                    session_enabled: false,
                    max_bytes: 0,
                },
            )),
            Arc::new(Boundary),
            Arc::new(Boundary),
            capture.clone(),
            bus,
        ));
        let registry = Registry::build(
            Layers {
                embedded: Some(embedded_definitions().unwrap()),
                user: Some(vec![
                    crate::proto::provider::Definition {
                        schema_version: 1,
                        id: "fixture-acp".into(),
                        display_name: "Fixture ACP".into(),
                        connection: "acp".into(),
                        launch: Some(crate::proto::provider::LaunchDefinition {
                            executable: "fixture-acp-bin".into(),
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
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
                    // A person's own terminal AI added with a model, effort,
                    // and permission mode mapping, like the Antigravity sample.
                    crate::proto::provider::Definition {
                        schema_version: 1,
                        id: "synthetic-person".into(),
                        display_name: "Synthetic Person".into(),
                        human_only: true,
                        launch: Some(crate::proto::provider::LaunchDefinition {
                            executable: "synthetic-person-bin".into(),
                            model_args: vec!["--model".into(), "{model}".into()],
                            effort_args: vec!["--effort".into(), "{effort}".into()],
                            effort_levels: vec!["low".into(), "high".into()],
                            ..Default::default()
                        }),
                        permissions: Some(crate::proto::provider::PermissionsDefinition {
                            modes: std::collections::BTreeMap::from([
                                ("plan".into(), vec!["--mode".into(), "plan".into()]),
                                (
                                    "bypassPermissions".into(),
                                    vec![crate::profile::declared::AUTO_APPROVE_ARGS[0].into()],
                                ),
                            ]),
                            choices: vec![
                                "default".into(),
                                "plan".into(),
                                "bypassPermissions".into(),
                            ],
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                    // A registered AI anyone with the Hub token may start (not
                    // person-only) that declares a full-access mode.
                    crate::proto::provider::Definition {
                        schema_version: 1,
                        id: "synthetic-open".into(),
                        display_name: "Synthetic Open".into(),
                        launch: Some(crate::proto::provider::LaunchDefinition {
                            executable: "synthetic-open-bin".into(),
                            ..Default::default()
                        }),
                        permissions: Some(crate::proto::provider::PermissionsDefinition {
                            modes: std::collections::BTreeMap::from([(
                                "bypassPermissions".into(),
                                vec![crate::profile::declared::AUTO_APPROVE_ARGS[0].into()],
                            )]),
                            choices: vec!["default".into(), "bypassPermissions".into()],
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                    // Its definition passes a flag that approves every tool call.
                    crate::proto::provider::Definition {
                        schema_version: 1,
                        id: "fixture-person-auto".into(),
                        display_name: "Fixture Person Auto".into(),
                        human_only: true,
                        launch: Some(crate::proto::provider::LaunchDefinition {
                            executable: "fixture-person-bin".into(),
                            args: vec![crate::profile::declared::AUTO_APPROVE_ARGS[0].into()],
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                ]),
                ..Default::default()
            },
            &default_adapters(),
        );
        let policy = Arc::new(Policy::default());
        let hooks = Arc::new(Hooks::default());
        let snapshot = registry.clone();
        let tasks = crate::hub::task_owner::HubTaskOwner::new(tokio::runtime::Handle::current());
        let retained = Arc::new(RetainedWorktrees::new(
            crate::files::safe_fs::Dir::open_or_create_private_components(
                &root.path().join("runtime-state"),
            )
            .unwrap(),
        ));
        let service = OrdinarySpawnService::new(OrdinarySpawnDependencies {
            core,
            config,
            policy: policy.clone(),
            registry: Arc::new(move || Ok(registry.clone())),
            worktrees: NormalWorktreeLifecycle::new(
                repo.clone(),
                WorktreeGit::new(git.clone(), env.clone()),
            ),
            retained: Some(retained.clone()),
            hooks: hooks.clone(),
            hub_cwd: repo.clone(),
            home,
            environment: vec![],
            tasks: tasks.handle(),
            orchestration: None,
        })
        .unwrap();
        Self {
            _root: root,
            paths,
            registry: snapshot,
            service: Arc::new(service),
            capture,
            policy,
            hooks,
            repo,
            retained,
            git,
            env,
            _tasks: tasks,
        }
    }
    /// Synthetic Git with the fixture's isolated configuration.
    fn git(&self, cwd: &Path, argv: &[&str]) -> String {
        let mut command = std::process::Command::new(&self.git);
        command.current_dir(cwd).args(argv);
        for (key, value) in &self.env {
            if let Some(value) = value {
                command.env(key, value);
            } else {
                command.env_remove(key);
            }
        }
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "synthetic Git {argv:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }
    async fn prepare(&self, label: &str) -> NormalWorktree {
        self.service
            .worktrees
            .prepare(
                &self.repo,
                label,
                UNIX_EPOCH + Duration::from_secs(1767323045),
                0,
            )
            .await
            .unwrap()
    }
    fn commit(&self, tree: &NormalWorktree, file: &str) {
        let path = Path::new(&tree.path);
        std::fs::write(path.join(file), "synthetic work\n").unwrap();
        self.git(path, &["add", file]);
        self.git(
            path,
            &[
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=",
                "commit",
                "-qm",
                "synthetic work",
            ],
        );
    }
    async fn close(&self, tree: &NormalWorktree) {
        self.service
            .dismissed(&SessionSnapshot {
                normal_worktree: tree.clone(),
                worktree_cleanup: "delete".into(),
                ..Default::default()
            })
            .await;
        self._tasks.drain_effects().await;
    }
    fn messages(&self) -> Vec<&'static str> {
        self.hooks.messages.lock().unwrap().clone()
    }
    async fn spawn(
        &self,
        body: OrdinarySpawnRequest,
    ) -> Result<Option<OrchestrationId>, SpawnError> {
        self.spawn_with(body, false).await
    }
    /// A start with the dashboard's proof (`from_ui`) or with the Hub token
    /// alone.
    async fn spawn_with(
        &self,
        body: OrdinarySpawnRequest,
        from_ui: bool,
    ) -> Result<Option<OrchestrationId>, SpawnError> {
        let epoch = self.service.core.auth_epoch();
        let verified = VerifiedConfirmationRequest::after_server_authentication(epoch)
            .with_ui_origin(from_ui.then(|| VerifiedUiOrigin::after_server_verification(epoch)));
        assert_eq!(verified.from_ui(), from_ui);
        self.service
            .spawn(
                body,
                &verified,
                &HttpWaitCancellation::default(),
                UNIX_EPOCH + Duration::from_secs(1767323045),
                0,
            )
            .await
    }
    fn body(&self) -> OrdinarySpawnRequest {
        OrdinarySpawnRequest {
            provider: "copilot".into(),
            cwd: self.repo.to_string_lossy().into(),
            label: "synthetic-ordinary".into(),
            isolate_worktree: Some(true),
            initial_prompt: "synthetic injection".into(),
            ..Default::default()
        }
    }
}

#[tokio::test]
async fn caller_native_acceptance_retains_exact_metadata_and_startup_failure_rolls_back() {
    for outcome in [
        SpawnStartOutcome::Started { pid: 42 },
        SpawnStartOutcome::WaiterCancelled,
    ] {
        let f = Fixture::new(outcome.clone());
        let result = f.spawn(f.body()).await;
        assert_eq!(
            result.as_ref().err().map(|e| e.status),
            if outcome == SpawnStartOutcome::WaiterCancelled {
                Some(499)
            } else {
                None
            }
        );
        let request = f.capture.requests.lock().unwrap().pop().unwrap();
        assert_eq!(f.policy.0.load(Ordering::SeqCst), 1);
        assert_eq!(f.hooks.registered.load(Ordering::SeqCst), 0);
        let attempt = request.spec.spawn_attempt.unwrap();
        let metadata = f
            .service
            .core
            .peek_spawn_metadata(attempt, "copilot")
            .unwrap();
        assert_eq!(metadata.initial_prompt, "synthetic injection");
        assert!(Path::new(&metadata.normal_worktree.path).is_dir());
        assert!(
            f.service
                .core
                .peek_spawn_metadata(attempt, "claude")
                .is_none()
        );
        assert!(
            f.service
                .core
                .peek_spawn_metadata(SpawnAttemptId(attempt.0 + 1), "copilot")
                .is_none()
        );
        assert!(f.service.core.begin_provider_update("copilot").is_err());
        f.service.startup_failed(&metadata).await;
        f.service.core.spawn_failed(attempt, "copilot").unwrap();
        assert!(!Path::new(&metadata.normal_worktree.path).exists());
        assert!(
            f.service
                .core
                .peek_spawn_metadata(attempt, "copilot")
                .is_none()
        );
        assert_eq!(f.hooks.warnings.load(Ordering::SeqCst), 0);
    }
}

/// Audit D02: a bounded request takes the tier's own mode, sandbox and approval
/// policy. One named next to it would loosen the tier while the tier's tool list
/// is still granted.
#[tokio::test]
async fn a_bounded_request_cannot_loosen_the_tier_with_a_mode_of_its_own() {
    for (provider, mode, sandbox, expected_mode, expected_sandbox) in [
        ("copilot", "bypassPermissions", "", "bounded", ""),
        ("claude", "acceptEdits", "", "dontAsk", ""),
        ("codex", "", "danger-full-access", "", "workspace-write"),
    ] {
        let f = Fixture::new(SpawnStartOutcome::Started { pid: 42 });
        let mut body = f.body();
        body.provider = provider.into();
        body.permission_preset = "bounded".into();
        body.permission_mode = mode.into();
        body.sandbox = sandbox.into();
        body.ask_for_approval = "on-request".into();
        body.risk_confirmed = true;
        let _ = f.spawn(body).await;
        let request = f.capture.requests.lock().unwrap().pop().unwrap();
        assert_eq!(request.spec.permission_mode, expected_mode, "{provider}");
        assert_eq!(request.spec.sandbox, expected_sandbox, "{provider}");
        if provider == "codex" {
            assert_eq!(request.spec.ask_for_approval, "never");
        }
    }
    // Attended and full keep what the request named.
    let f = Fixture::new(SpawnStartOutcome::Started { pid: 42 });
    let mut body = f.body();
    body.permission_preset = "full".into();
    body.permission_mode = "acceptEdits".into();
    body.risk_confirmed = true;
    let _ = f.spawn(body).await;
    let request = f.capture.requests.lock().unwrap().pop().unwrap();
    assert_eq!(request.spec.permission_mode, "acceptEdits");
}

#[tokio::test]
async fn native_creation_failure_removes_only_created_worktree_and_releases_admission() {
    let f = Fixture::new(SpawnStartOutcome::Failed("synthetic failure".into()));
    assert_eq!(f.spawn(f.body()).await.unwrap_err().status, 500);
    let request = f.capture.requests.lock().unwrap().pop().unwrap();
    assert!(!Path::new(&request.spec.registration_metadata.normal_worktree.path).exists());
    assert!(f.repo.join(".git").is_dir());
    assert!(f.service.core.begin_provider_update("copilot").is_ok());
    assert_eq!(f.policy.0.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn authenticated_http_success_decode_failure_and_shell_early_path() {
    let f = Fixture::new(SpawnStartOutcome::Started { pid: 42 });
    let core = f.service.core.clone();
    let http = crate::hub::spawn_routes::SpawnHttp::new(f.service.clone());
    let proof = VerifiedConfirmationRequest::after_server_authentication(core.auth_epoch());
    let request=crate::hub::http::Request{body:br#"{"provider":"shell","model":"ignored-model","permission_mode":"bypassPermissions","sandbox":"danger-full-access","utf8_session":true,"isolate_worktree":false}"#.to_vec(),..Default::default()};
    let response = http
        .spawn_authenticated(
            &request,
            &proof,
            &HttpWaitCancellation::default(),
            UNIX_EPOCH,
            0,
        )
        .await;
    assert_eq!(response.status, 200);
    assert_eq!(response.body, b"{\"ok\":true}\n");
    assert_eq!(f.policy.0.load(Ordering::SeqCst), 0);
    {
        let captured = f.capture.requests.lock().unwrap();
        assert_eq!(captured.len(), 1);
        assert_eq!(captured[0].kind, WrappedStartKind::Bare);
        assert!(captured[0].policy.resolved_model.is_empty());
    }
    let invalid = crate::hub::http::Request {
        body: br#"{"provider":true}"#.to_vec(),
        ..Default::default()
    };
    assert_eq!(
        http.spawn_authenticated(
            &invalid,
            &proof,
            &HttpWaitCancellation::default(),
            UNIX_EPOCH,
            0
        )
        .await
        .status,
        400
    );
    assert_eq!(f.capture.requests.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn dropped_http_future_does_not_cancel_owned_worktree_or_start_workflow() {
    let f = Fixture::new(SpawnStartOutcome::Started { pid: 42 });
    let gate = Arc::new(tokio::sync::Notify::new());
    *f.capture.gate.lock().unwrap() = Some(gate.clone());
    let service = f.service.clone();
    let body = f.body();
    let observer = tokio::spawn(async move {
        service
            .spawn(
                body,
                &VerifiedConfirmationRequest::after_server_authentication(
                    service.core.auth_epoch(),
                ),
                &HttpWaitCancellation::default(),
                UNIX_EPOCH + Duration::from_secs(1767323045),
                0,
            )
            .await
    });
    tokio::time::timeout(Duration::from_secs(15), f.capture.entered.notified())
        .await
        .unwrap();
    observer.abort();
    assert!(observer.await.unwrap_err().is_cancelled());
    let attempt = f.capture.requests.lock().unwrap()[0]
        .spec
        .spawn_attempt
        .unwrap();
    assert!(
        f.service
            .core
            .peek_spawn_metadata(attempt, "copilot")
            .is_some()
    );
    gate.notify_one();
    tokio::task::yield_now().await;
    let metadata = f
        .service
        .core
        .peek_spawn_metadata(attempt, "copilot")
        .unwrap();
    assert!(Path::new(&metadata.normal_worktree.path).is_dir());
    f.service.startup_failed(&metadata).await;
    f.service.core.spawn_failed(attempt, "copilot").unwrap();
}

// (b) through the service: closing runs as a Hub-owned effect, keeps and lists
// the unmerged tree, and the next start removes it once merged.
#[tokio::test]
async fn closed_unmerged_tree_is_listed_and_a_later_start_removes_it_once_merged() {
    let f = Fixture::new(SpawnStartOutcome::Started { pid: 42 });
    let tree = f.prepare("closed").await;
    f.commit(&tree, "work.txt");
    f.close(&tree).await;
    assert!(Path::new(&tree.path).is_dir());
    assert_eq!(f.messages(), ["dismissed worktree cleanup failed"]);
    assert_eq!(f.retained.load().unwrap().len(), 1);
    f.git(&f.repo, &["merge", "--ff-only", &tree.branch]);
    let report = f
        .service
        .recheck_retained_worktrees(&Cancellation::default())
        .await;
    assert_eq!(report.removed, 1);
    assert!(!Path::new(&tree.path).exists());
    assert!(f.retained.load().unwrap().is_empty());
    assert_eq!(f.messages().len(), 1);
}

// (d) through the service (audit N11): cleanup contacts no remote, so an
// unreachable upstream is an unmerged tree like any other, at close and at the
// startup recheck.
#[tokio::test]
async fn an_unreachable_upstream_is_not_contacted_at_close_or_at_recheck() {
    let f = Fixture::new(SpawnStartOutcome::Started { pid: 42 });
    let branch = f.git(&f.repo, &["rev-parse", "--abbrev-ref", "HEAD"]);
    let missing = f._root.path().join("missing-origin.git");
    f.git(
        &f.repo,
        &["remote", "add", "origin", missing.to_str().unwrap()],
    );
    f.git(
        &f.repo,
        &[
            "update-ref",
            &format!("refs/remotes/origin/{branch}"),
            "HEAD",
        ],
    );
    f.git(
        &f.repo,
        &["branch", &format!("--set-upstream-to=origin/{branch}")],
    );
    let tree = f.prepare("offline").await;
    f.commit(&tree, "work.txt");
    f.close(&tree).await;
    assert!(Path::new(&tree.path).is_dir());
    assert_eq!(f.messages(), ["dismissed worktree cleanup failed"]);
    let report = f
        .service
        .recheck_retained_worktrees(&Cancellation::default())
        .await;
    assert_eq!(report.retained, 1);
    assert!(Path::new(&tree.path).is_dir());
    assert_eq!(f.retained.load().unwrap().len(), 1);
    assert_eq!(f.messages().len(), 1);
}

// (f) through the core: a wrapper that outlived the previous Hub reattaches
// with its cwd inside a listed tree. Neither the recheck nor closing another
// session of that tree removes it while the session lives.
#[tokio::test]
async fn reattached_session_keeps_its_tree_through_recheck_and_close() {
    let f = Fixture::new(SpawnStartOutcome::Started { pid: 42 });
    let tree = f.prepare("running").await;
    f.retained.remember(&tree).unwrap();
    let cwd = Path::new(&tree.path).join("sub");
    std::fs::create_dir(&cwd).unwrap();
    let session = f
        .service
        .core
        .reattach(
            ReattachRequest {
                restored_metadata: None,
                message: proto::Message {
                    session_id: 7,
                    provider: "claude".into(),
                    cwd: cwd.to_string_lossy().into_owned(),
                    pid: 4242,
                    cols: 120,
                    rows: 30,
                    ..Default::default()
                },
            },
            WrapperConnectionId(9),
            Timestamp::now(),
        )
        .await
        .unwrap()
        .binding
        .session;
    let report = f
        .service
        .recheck_retained_worktrees(&Cancellation::default())
        .await;
    assert_eq!(report.in_use, 1);
    assert!(Path::new(&tree.path).is_dir());
    f.close(&tree).await;
    assert!(Path::new(&tree.path).is_dir());
    assert_eq!(f.messages(), ["dismissed worktree cleanup failed"]);
    assert_eq!(f.retained.load().unwrap().len(), 1);
    let _ = f.service.core.dismiss(session, Timestamp::now()).unwrap();
    let report = f
        .service
        .recheck_retained_worktrees(&Cancellation::default())
        .await;
    assert_eq!(report.removed, 1);
    assert!(!Path::new(&tree.path).exists());
}

#[test]
fn ordinary_request_decode_retains_go_case_null_duplicate_and_typed_values() {
    let body: OrdinarySpawnRequest = crate::proto::decode_http_json(br#"{"provider":"claude","PROVIDER":"codex","risk_confirmed":true,"risk_confirmed":null,"isolate_worktree":false,"delegation":null,"unknown":1e1000} trailing"#).unwrap();
    assert_eq!(body.provider, "codex");
    assert!(body.risk_confirmed);
    assert_eq!(body.isolate_worktree, Some(false));
    assert_eq!(body.delegation, None);
    for invalid in [
        br#"{"risk_confirmed":"true"}"#.as_slice(),
        br#"{"handoff_from":9223372036854775808}"#.as_slice(),
        br#"{"orchestration_roles":{"worker":{"provider":true}}}"#.as_slice(),
    ] {
        assert!(crate::proto::decode_http_json::<OrdinarySpawnRequest>(invalid).is_err());
    }
}

#[test]
fn validation_preserves_source_risk_fields_and_rejects_control_route_and_cleanup() {
    let mut body = OrdinarySpawnRequest {
        provider: "claude".into(),
        ..Default::default()
    };
    assert!(body.validate().is_ok());
    body.permission_mode = "dontAsk".into();
    assert!(body.validate().is_ok());
    body.worktree_cleanup = "force".into();
    assert_eq!(
        body.validate().unwrap_err().detail,
        "invalid worktree cleanup policy"
    );
    body.worktree_cleanup.clear();
    body.model = "safe\n--flag".into();
    assert!(body.validate().is_err());
    body.model = "model with spaces".into();
    assert_eq!(
        body.validate().unwrap_err().detail,
        "invalid model or label value"
    );
    body.model.clear();
    body.label = "label with spaces".into();
    assert_eq!(
        body.validate().unwrap_err().detail,
        "invalid model or label value"
    );
    body.label = "label-with-dashes".into();
    assert!(body.validate().is_ok());
}

#[test]
fn ordinary_risk_matches_pinned_provider_switch_without_preset_confirmation() {
    let policy = ResolvedSpawnPolicy {
        base_environment: vec![],
        route_environment: vec![],
        subscription_environment: vec![],
        effective_route: String::new(),
        current_model: "old".into(),
        resolved_model: "new".into(),
        effort_args: vec![],
        ordinary_model_args: vec![],
        ordinary_permission_args: vec![],
    };
    for (provider, expected) in [
        ("claude", true),
        ("codex", true),
        ("copilot", false),
        ("cursor-agent", false),
        ("grok", false),
        ("opencode", true),
        ("command-code", true),
        ("synthetic-custom", true),
        ("shell", false),
    ] {
        let body = OrdinarySpawnRequest {
            provider: provider.into(),
            permission_mode: "bypassPermissions".into(),
            ..Default::default()
        };
        let mut spec = body.spec(
            PathBuf::from("/synthetic"),
            SpawnAttemptId(1),
            InternalSpawnGrants::default(),
        );
        assert_eq!(risk(&spec, &policy), expected, "{provider}");
        spec.risk_confirmed = true;
        assert!(!risk(&spec, &policy));
    }
    let cfg = config::OrchestrationConfig {
        child_full_bypass: Some(false),
        ..Default::default()
    };
    let preset =
        crate::orchestration::child_options::permission_preset_approval("codex", "full", &cfg);
    assert_eq!(preset.sandbox, "danger-full-access");
    let body = OrdinarySpawnRequest {
        provider: "codex".into(),
        sandbox: preset.sandbox,
        ..Default::default()
    };
    let spec = body.spec(
        PathBuf::from("/synthetic"),
        SpawnAttemptId(1),
        InternalSpawnGrants::default(),
    );
    assert!(!spec.risk_confirmed);
    assert!(risk(&spec, &policy));
}

fn conductor_fixture(outcome: SpawnStartOutcome) -> Fixture {
    let mut f = Fixture::new(outcome);
    let service = Arc::get_mut(&mut f.service).unwrap();
    let workers = super::super::session_workers::SessionWorkers::new(
        service.config.clone(),
        f.paths.clone(),
        Arc::new(crate::files::FilesService::new(
            f.paths.root().to_owned(),
            f.paths.clone(),
        )),
        f._tasks.handle(),
        Arc::new(|_, _| {}),
    );
    let effects: Arc<dyn CoreEffectSink> = Arc::new(Boundary);
    service.orchestration = Some(
        OrchestrationProgram::new(
            super::super::orchestration_program::OrchestrationDependencies {
                core: Arc::downgrade(&service.core),
                effects: Arc::downgrade(&effects),
                config: service.config.clone(),
                paths: f.paths.clone(),
                registry: service.registry.clone(),
                environment: vec![],
                hub_cwd: f.paths.root().to_owned(),
                workers,
                tasks: f._tasks.handle(),
                warning: Arc::new(|_, _| {}),
            },
        )
        .unwrap(),
    );
    f
}

#[tokio::test]
async fn conductor_source_roles_response_and_launch_prompt_share_one_reservation() {
    let f = conductor_fixture(SpawnStartOutcome::Started { pid: 42 });
    let mut body = f.body();
    body.provider = "claude".into();
    body.execution_mode = "headless".into();
    body.orchestration = true;
    body.initial_prompt = "screen instruction superseded by source conductor guide".into();
    body.orchestration_roles = Some(BTreeMap::from([(
        "review".into(),
        Some(request::RoleAssignment {
            provider: "codex".into(),
            model: "gpt-5.2-codex".into(),
            subscription: "synthetic-profile".into(),
            effort: "high".into(),
            execution_mode: "headless".into(),
            permission_preset: "full".into(),
        }),
    )]));
    let id = f.spawn(body).await.unwrap().unwrap();
    let request = f.capture.requests.lock().unwrap().pop().unwrap();
    assert_eq!(request.spec.registration_metadata.orchestration, id);
    assert!(request.spec.registration_metadata.prompt_at_launch);
    assert!(request.spec.registration_metadata.initial_prompt.is_empty());
    assert_eq!(
        request.spec.initial_prompt,
        f.service
            .orchestration
            .as_ref()
            .unwrap()
            .conductor_prompt(&id)
    );
    assert!(
        !request
            .spec
            .initial_prompt
            .contains("screen instruction superseded")
    );
    let role = &f.service.orchestration.as_ref().unwrap().roles(&id)["review"];
    assert_eq!(
        (
            &role.provider,
            &role.model,
            &role.subscription,
            &role.effort,
            &role.execution_mode,
            &role.permission_preset
        ),
        (
            &"codex".to_owned(),
            &"gpt-5.2-codex".to_owned(),
            &"synthetic-profile".to_owned(),
            &"high".to_owned(),
            &"headless".to_owned(),
            &"full".to_owned()
        )
    );
    assert_eq!(f.policy.0.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn conductor_invalid_role_after_worktree_preparation_rolls_back_before_response() {
    let f = conductor_fixture(SpawnStartOutcome::Started { pid: 42 });
    let mut body = f.body();
    body.orchestration = true;
    body.orchestration_roles = Some(BTreeMap::from([(
        "review".into(),
        Some(request::RoleAssignment {
            provider: "invalid-provider".into(),
            ..Default::default()
        }),
    )]));
    let error = f.spawn(body).await.unwrap_err();
    assert_eq!(error.detail, "invalid orchestration role provider");
    assert!(f.capture.requests.lock().unwrap().is_empty());
    assert!(f.service.core.begin_provider_update("copilot").is_ok());
    let trees = f.repo.join(".git-worktrees");
    assert!(trees.is_dir());
    assert_eq!(std::fs::read_dir(trees).unwrap().count(), 0);
}

#[test]
fn spawn_correlation_schema_validation_and_legacy_compatibility() {
    for raw in [
        br#"{}"#.as_slice(),
        br#"{"client_request_id":null}"#,
        br#"{"client_request_id":""}"#,
    ] {
        let body: OrdinarySpawnRequest = crate::proto::decode_http_json(raw).unwrap();
        assert!(body.client_request_id.is_empty());
        assert!(body.validate().is_ok());
    }
    let body: OrdinarySpawnRequest =
        crate::proto::decode_http_json(br#"{"client_request_id":"browser_a-123"}"#).unwrap();
    assert_eq!(body.client_request_id, "browser_a-123");
    assert!(body.validate().is_ok());
    for id in [
        "x".repeat(129),
        "bad space".into(),
        "非ASCII".into(),
        "bad\nvalue".into(),
    ] {
        let body = OrdinarySpawnRequest {
            client_request_id: id,
            ..Default::default()
        };
        assert_eq!(
            body.validate().unwrap_err().detail,
            "invalid client_request_id"
        );
    }
    assert!(
        crate::proto::decode_http_json::<OrdinarySpawnRequest>(br#"{"client_request_id":true}"#)
            .is_err()
    );
}

#[tokio::test]
async fn spawn_correlation_ordinary_cancellation_and_invalid_input_before_side_effects() {
    for outcome in [
        SpawnStartOutcome::Started { pid: 42 },
        SpawnStartOutcome::WaiterCancelled,
    ] {
        let f = Fixture::new(outcome);
        let mut body = f.body();
        body.client_request_id = "request_ordinary-1".into();
        let _ = f.spawn(body).await;
        let request = f.capture.requests.lock().unwrap().pop().unwrap();
        assert_eq!(
            request.spec.registration_metadata.client_request_id,
            "request_ordinary-1"
        );
        assert_eq!(
            f.service
                .core
                .peek_spawn_metadata(request.spec.spawn_attempt.unwrap(), "copilot")
                .unwrap()
                .client_request_id,
            "request_ordinary-1"
        );
    }
    let f = Fixture::new(SpawnStartOutcome::Started { pid: 42 });
    let mut body = f.body();
    body.client_request_id = "invalid value".into();
    assert_eq!(f.spawn(body).await.unwrap_err().status, 400);
    assert!(f.capture.requests.lock().unwrap().is_empty());
    assert_eq!(f.policy.0.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn spawn_correlation_orchestration_keeps_authenticated_request_metadata() {
    let f = conductor_fixture(SpawnStartOutcome::Started { pid: 42 });
    let mut body = f.body();
    body.provider = "claude".into();
    body.execution_mode = "headless".into();
    body.orchestration = true;
    body.client_request_id = "request_conductor-1".into();
    let id = f.spawn(body).await.unwrap().unwrap();
    let request = f.capture.requests.lock().unwrap().pop().unwrap();
    assert_eq!(request.spec.registration_metadata.orchestration, id);
    assert_eq!(
        request.spec.registration_metadata.client_request_id,
        "request_conductor-1"
    );
}

#[tokio::test]
async fn an_acp_provider_is_refused_as_a_terminal_session() {
    let f = Fixture::new(SpawnStartOutcome::Started { pid: 42 });
    let mut body = f.body();
    body.provider = "fixture-acp".into();
    let error = f.spawn(body).await.unwrap_err();
    assert_eq!((error.status, error.code), (400, "acp_provider"));
    assert!(f.capture.requests.lock().unwrap().is_empty());
    // The dashboard's proof does not change that.
    let mut body = f.body();
    body.provider = "fixture-acp".into();
    let error = f.spawn_with(body, true).await.unwrap_err();
    assert_eq!((error.status, error.code), (400, "acp_provider"));
}

/// A terminal provider declared `human_only` starts as a terminal session, but
/// only from the signed-in dashboard, and only as the person's own session.
#[tokio::test]
async fn a_human_only_provider_starts_only_from_the_dashboard() {
    let f = Fixture::new(SpawnStartOutcome::Started { pid: 42 });
    let person = || {
        let mut body = f.body();
        body.provider = "fixture-person".into();
        body.isolate_worktree = Some(false);
        body
    };
    // The Hub token alone (the CLI, another AI, a script) is refused.
    let error = f.spawn_with(person(), false).await.unwrap_err();
    assert_eq!(
        (error.status, error.code, error.detail),
        (
            403,
            "dashboard_required",
            crate::profile::declared::HUMAN_ONLY_DASHBOARD
        )
    );
    assert!(f.capture.requests.lock().unwrap().is_empty());
    // With the dashboard's proof it starts, with the person's own first prompt.
    let mut body = person();
    body.client_request_id = "request_person-1".into();
    f.spawn_with(body, true).await.unwrap();
    let request = f.capture.requests.lock().unwrap().pop().unwrap();
    assert_eq!(request.spec.provider, "fixture-person");
    assert_eq!(
        request.spec.registration_metadata.initial_prompt,
        "synthetic injection"
    );
    assert!(matches!(request.kind, WrappedStartKind::OrdinaryAi { .. }));
    // Not a handoff from another session, not headless, even from the
    // dashboard. (This fixture has no conductor owner, so a conductor start is
    // checked on the rule itself below.)
    let refusals: [fn(&mut OrdinarySpawnRequest); 2] = [
        |body| body.handoff_from = 7,
        |body| body.execution_mode = "headless".into(),
    ];
    for change in refusals {
        let mut body = person();
        change(&mut body);
        let error = f.spawn_with(body, true).await.unwrap_err();
        assert_eq!(
            (error.status, error.code, error.detail),
            (
                403,
                "automation_refused",
                crate::profile::declared::HUMAN_ONLY
            )
        );
    }
    assert!(f.capture.requests.lock().unwrap().is_empty());
    let declared = crate::proto::provider::Definition {
        id: "fixture-person".into(),
        human_only: true,
        launch: Some(crate::proto::provider::LaunchDefinition {
            executable: "fixture-person-bin".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut conductor = person();
    conductor.orchestration = true;
    assert_eq!(
        human_only_start(&conductor, true, &declared)
            .unwrap_err()
            .code,
        "automation_refused"
    );
    assert_eq!(
        human_only_start(&conductor, false, &declared).unwrap_err(),
        DASHBOARD_REQUIRED
    );
    assert!(human_only_start(&person(), true, &declared).is_ok());
    // A terminal `human_only` definition with an auto-approve flag still
    // requires the signed-in dashboard, and starts once the person asks from
    // the dashboard.
    let auto_person = || {
        let mut req = person();
        req.provider = "fixture-person-auto".into();
        req
    };
    assert_eq!(
        f.spawn_with(auto_person(), false).await.unwrap_err(),
        DASHBOARD_REQUIRED
    );
    f.spawn_with(auto_person(), true).await.unwrap();
    assert_eq!(f.capture.requests.lock().unwrap().len(), 1);
    // An ordinary provider still starts with the Hub token alone.
    let mut body = f.body();
    body.isolate_worktree = Some(false);
    f.spawn_with(body, false).await.unwrap();
    assert_eq!(f.capture.requests.lock().unwrap().len(), 2);
}

/// A start from the dashboard for an AI the person added, followed in the order
/// it runs: the request the new-session form sends, the Hub's start, the Hub's
/// policy, the wrapper's command line and the command the wrapper runs.
#[tokio::test]
async fn an_added_ai_gets_the_model_and_effort_the_dashboard_sends() {
    let f = Fixture::new(SpawnStartOutcome::Started { pid: 42 });
    let request_body = |model: &str, effort: &str, permission_mode: &str| -> OrdinarySpawnRequest {
        // The new-session form confirms a full-access choice, then sends it.
        let json = serde_json::json!({
            "provider": "synthetic-person",
            "cwd": f.repo.to_string_lossy(),
            "label": "",
            "isolate_worktree": false,
            "model": model,
            "effort": effort,
            "permission_mode": permission_mode,
            "risk_confirmed": permission_mode == "bypassPermissions",
        });
        crate::proto::decode_http_json(&serde_json::to_vec(&json).unwrap()).unwrap()
    };
    f.spawn_with(
        request_body("synthetic-model-name", "high", "bypassPermissions"),
        true,
    )
    .await
    .unwrap();
    let mut request = f.capture.requests.lock().unwrap().pop().unwrap();
    assert_eq!(
        (
            request.spec.model.as_str(),
            request.spec.effort.as_str(),
            request.spec.permission_mode.as_str(),
        ),
        ("synthetic-model-name", "high", "bypassPermissions")
    );
    // The Hub's own policy over the same providers resolves the start once.
    let visible = |path: &Path| -> PathBuf {
        let text = path.to_string_lossy().into_owned();
        PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
    };
    let root = visible(f.paths.root());
    let vendor = root.join("vendor-home");
    std::fs::create_dir_all(&vendor).unwrap();
    struct Unchanged;
    impl crate::application::spawn_policy::PathEnvironment for Unchanged {
        fn sanitize(&self, environment: &[String]) -> std::io::Result<Vec<String>> {
            Ok(environment.to_vec())
        }
    }
    let registry = f.registry.clone();
    let policy = crate::application::spawn_policy::ConfigSpawnLaunchPolicy::new(
        f.paths.clone(),
        Arc::new(ConfigStore::new(f.paths.clone(), Config::defaults(&f.paths)).unwrap()),
        crate::application::spawn_policy::SpawnPolicyDependencies {
            registry: Arc::new(move || Ok(registry.clone())),
            local_models: Arc::new(|| Ok(Default::default())),
            path_environment: Arc::new(Unchanged),
            vendor_home: vendor,
            hub_cwd: root.clone(),
            seeded: Arc::new(|_| {}),
            trusted: Arc::new(|_, _| {}),
        },
    )
    .unwrap();
    request.policy = policy.resolve(&request.spec, &[]).unwrap();
    request.spec.registration_proof = Some(SpawnRegistrationProof::issue().unwrap());
    let options = crate::application::wrapped_spawn::WrapperSpawnOptions {
        paths: f.paths.clone(),
        executable: root.join("synthetic-wrapper.exe"),
        application_home: root.clone(),
        environment: vec![],
        hub_port: 49181,
        parent_shell: String::new(),
        pending_capacity: 1,
        reap_timeout: Duration::from_secs(1),
    };
    let argv = crate::application::wrapped_spawn::ordinary_start_argv(&options, &policy, &request)
        .unwrap();
    let wrap = argv.iter().position(|v| v == "wrap").unwrap();
    assert_eq!(argv[wrap + 1], "synthetic-person");
    let wrapper: Vec<String> = argv[wrap + 2..]
        .iter()
        .map(|v| v.to_string_lossy().into_owned())
        .collect();
    let parsed = crate::wrapper::launch::WrapperArgs::parse(&wrapper);
    assert_eq!(parsed.parse_error, None);
    assert_eq!(
        (parsed.model.as_str(), parsed.effort.as_str()),
        ("synthetic-model-name", "high")
    );
    // The wrapper spells both the way the definition says.
    let plan = crate::wrapper::launch::prepare_launch_with_registry(
        &Config::defaults(&f.paths),
        "synthetic-person",
        parsed,
        &f.registry,
    )
    .unwrap();
    assert!(
        plan.provider_args
            .windows(2)
            .any(|v| v == ["--model", "synthetic-model-name"])
    );
    assert!(
        plan.provider_args
            .windows(2)
            .any(|v| v == ["--effort", "high"])
    );
    assert!(
        plan.provider_args
            .iter()
            .any(|v| v == crate::profile::declared::AUTO_APPROVE_ARGS[0])
    );
    // A value that would be read as a flag, or a level the definition does not
    // list, is refused before anything runs (the checks the built-ins have).
    for (model, effort, detail) in [
        ("-synthetic", "", "invalid model value"),
        ("synthetic-model-name", "-high", "invalid effort"),
        ("synthetic-model-name", "max", "invalid effort"),
    ] {
        let error = f
            .spawn_with(request_body(model, effort, ""), true)
            .await
            .unwrap_err();
        assert_eq!(
            (error.status, error.detail),
            (400, detail),
            "{model} {effort}"
        );
    }
    assert!(f.capture.requests.lock().unwrap().is_empty());
    // An added AI without an effort mapping still takes no level.
    let mut body = request_body("", "high", "");
    body.provider = "fixture-person".into();
    let error = f.spawn_with(body, true).await.unwrap_err();
    assert_eq!((error.status, error.detail), (400, "invalid effort"));
}

/// An AI the person added can declare a full-access mode. Choosing it needs the
/// person's confirmation on the server too, and a `bounded` (or `full`) preset
/// never turns into it: a registered AI gets no built-in permission flags from
/// a preset.
#[tokio::test]
async fn a_registered_ai_needs_the_confirmation_for_full_access_and_a_preset_never_adds_it() {
    let f = Fixture::new(SpawnStartOutcome::Started { pid: 42 });
    let request = |extra: serde_json::Value| -> OrdinarySpawnRequest {
        let mut json = serde_json::json!({
            "provider": "synthetic-person",
            "cwd": f.repo.to_string_lossy(),
            "label": "",
            "isolate_worktree": false,
        });
        json.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        crate::proto::decode_http_json(&serde_json::to_vec(&json).unwrap()).unwrap()
    };
    // The full-access mode without the confirmation is refused, before any start.
    let error = f
        .spawn_with(
            request(serde_json::json!({"permission_mode": "bypassPermissions"})),
            true,
        )
        .await
        .unwrap_err();
    assert_eq!(
        (error.status, error.code),
        (400, "risk_confirmation_required")
    );
    assert!(f.capture.requests.lock().unwrap().is_empty());
    // A preset starts it without any permission mode, whatever the preset says.
    for preset in ["bounded", "full", "attended"] {
        f.spawn_with(
            request(serde_json::json!({"permission_preset": preset})),
            true,
        )
        .await
        .unwrap();
        let started = f.capture.requests.lock().unwrap().pop().unwrap();
        assert_eq!(started.spec.permission_mode, "", "{preset}");
        assert!(!started.spec.risk_confirmed, "{preset}");
    }
}

/// A network share or device path as the start's folder is refused by its
/// spelling (before any file system call reaches the other host). The verbatim
/// spelling of a local disk path is a local folder.
#[tokio::test]
async fn a_start_folder_that_is_a_network_share_or_device_path_is_refused() {
    let f = Fixture::new(SpawnStartOutcome::Started { pid: 42 });
    for bad in [r"\\h\s\p", "//h/s/p", r"\\?\UNC\h\s", r"\\.\pipe\x"] {
        let mut body = f.body();
        body.cwd = bad.into();
        let error = f.spawn(body).await.unwrap_err();
        assert_eq!(
            (error.status, error.detail),
            (400, "cwd must be a local folder"),
            "{bad}"
        );
    }
    assert!(f.capture.requests.lock().unwrap().is_empty());
    if cfg!(windows) {
        let mut body = f.body();
        body.cwd = format!(r"\\?\{}", f.repo.display());
        let error = f.spawn(body).await.err();
        assert!(
            error.is_none_or(|e| e.detail != "cwd must be a local folder"),
            "the verbatim spelling of a local disk path is a local folder"
        );
    }
}

/// A registered AI that maps a mode of its own name (or its `*` entry) to an
/// auto-approve flag gets no such flag without the person's confirmation, and
/// takes only a mode it declares.
#[tokio::test]
async fn a_registered_ai_cannot_reach_an_auto_approve_flag_through_another_mode_name() {
    let policy = ResolvedSpawnPolicy {
        base_environment: vec![],
        route_environment: vec![],
        subscription_environment: vec![],
        effective_route: String::new(),
        current_model: String::new(),
        resolved_model: String::new(),
        effort_args: vec![],
        ordinary_model_args: vec![],
        ordinary_permission_args: vec![crate::profile::declared::AUTO_APPROVE_ARGS[0].into()],
    };
    let body = OrdinarySpawnRequest {
        provider: "synthetic-custom".into(),
        permission_mode: "yolo".into(),
        ..Default::default()
    };
    let mut spec = body.spec(
        PathBuf::from("/synthetic"),
        SpawnAttemptId(1),
        InternalSpawnGrants::default(),
    );
    assert!(
        risk(&spec, &policy),
        "the resolved flag needs a confirmation"
    );
    spec.risk_confirmed = true;
    assert!(!risk(&spec, &policy));
    // A mode name the definition does not declare is refused before any start.
    let f = Fixture::new(SpawnStartOutcome::Started { pid: 42 });
    let json = serde_json::json!({
        "provider": "synthetic-person",
        "cwd": f.repo.to_string_lossy(),
        "label": "",
        "isolate_worktree": false,
        "permission_mode": "yolo",
        "risk_confirmed": true,
    });
    let request: OrdinarySpawnRequest =
        crate::proto::decode_http_json(&serde_json::to_vec(&json).unwrap()).unwrap();
    let error = f.spawn_with(request, true).await.unwrap_err();
    assert_eq!(error.status, 400);
    assert_eq!(error.code, "bad_request");
    assert!(f.capture.requests.lock().unwrap().is_empty());
}

/// The body's own `risk_confirmed` is not a confirmation: only a start that
/// carries the signed-in dashboard's proof (whose screen asked the person)
/// counts. A caller holding just the Hub token cannot declare it away.
#[tokio::test]
async fn a_token_only_start_cannot_declare_its_own_risk_confirmation() {
    let f = Fixture::new(SpawnStartOutcome::Started { pid: 42 });
    let request = |provider: &str, mode: &str| -> OrdinarySpawnRequest {
        let json = serde_json::json!({
            "provider": provider,
            "cwd": f.repo.to_string_lossy(),
            "label": "",
            "isolate_worktree": false,
            "permission_mode": mode,
            "risk_confirmed": true,
        });
        crate::proto::decode_http_json(&serde_json::to_vec(&json).unwrap()).unwrap()
    };
    // A registered AI's full-access mode, and a built-in's.
    for (provider, mode) in [
        ("synthetic-open", "bypassPermissions"),
        ("claude", "bypassPermissions"),
    ] {
        let error = f
            .spawn_with(request(provider, mode), false)
            .await
            .unwrap_err();
        assert_eq!(
            (error.status, error.code),
            (400, "risk_confirmation_required"),
            "{provider}"
        );
    }
    assert!(f.capture.requests.lock().unwrap().is_empty());
    // The dashboard's proof carries the person's confirmation through.
    f.spawn_with(request("synthetic-open", "bypassPermissions"), true)
        .await
        .unwrap();
    assert_eq!(f.capture.requests.lock().unwrap().len(), 1);
}

/// Session cards (resume), C1: an ordinary start records the settings a later
/// start of the same conversation needs, and nothing of its prompt or request.
#[tokio::test]
async fn an_ordinary_start_records_its_settings_for_starting_the_conversation_again() {
    let f = Fixture::new(SpawnStartOutcome::Started { pid: 42 });
    let mut body = f.body();
    body.client_request_id = "request_settings-1".into();
    body.permission_mode = "bypassPermissions".into();
    body.utf8_session = true;
    body.delegation = Some(false);
    f.spawn(body).await.unwrap();
    let request = f.capture.requests.lock().unwrap().pop().unwrap();
    let saved = &request.spec.registration_metadata.launch_spec;
    let spec: LaunchSpec = serde_json::from_str(saved).unwrap();
    assert_eq!(
        spec,
        LaunchSpec {
            model: request.spec.model.clone(),
            model_selection_mode: request.spec.model_selection.clone(),
            permission_mode: "bypassPermissions".into(),
            sandbox: request.spec.sandbox.clone(),
            ask_for_approval: request.spec.ask_for_approval.clone(),
            effort: request.spec.effort.clone(),
            execution_mode: request.spec.execution_mode.clone(),
            permission_preset: request.spec.permission_preset.clone(),
            subscription_profile_id: String::new(),
            label: "synthetic-ordinary".into(),
            utf8_session: true,
            route: String::new(),
            delegation: false,
        }
    );
    for left_out in [
        "synthetic injection",
        "request_settings-1",
        "initial_prompt",
        "client_request_id",
        "handoff_from",
        "orchestration",
        "isolate_worktree",
        "risk_confirmed",
    ] {
        assert!(!saved.contains(left_out), "{left_out}: {saved}");
    }
}
