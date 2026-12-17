use super::*;
use crate::{
    application::{
        orchestration_program::OrchestrationDependencies, session_workers::SessionWorkers,
    },
    config::{Config, RuntimePaths},
    files::FilesService,
    hub::task_owner::HubTaskOwner,
    orchestration::child_launch::{ChildLaunchExecutor, ChildPreparer, worktree::WorktreeGit},
    terminal::{
        events::CoreEventBus,
        journal::{JournalOptions, SessionJournal},
        session::{EngineOptions, confirmations::ConfirmationPresentation},
    },
};
use std::{
    sync::{
        Mutex, OnceLock, Weak,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::sync::Semaphore;
struct Io {
    core: Mutex<Weak<SessionEngine>>,
    entered: Semaphore,
    release: Semaphore,
    starts: AtomicUsize,
    sent: Mutex<Vec<Vec<u8>>>,
    specs: Mutex<Vec<WrappedSpawnSpec>>,
}
impl WrapperTransport for Io {
    fn send<'a>(
        &'a self,
        _: SessionBinding,
        message: crate::proto::Message,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async move {
            self.sent.lock().unwrap().push(message.data);
            Ok(())
        })
    }
    // Same boundary as the Hub socket: the guard runs right before dispatch.
    fn send_guarded<'a>(
        &'a self,
        _: SessionBinding,
        message: crate::proto::Message,
        guard: InputSendGuard<'a>,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async move {
            let mut dispatch = || {
                self.sent.lock().unwrap().push(message.data.clone());
                Ok(())
            };
            guard(&mut dispatch)
        })
    }
}
impl CoreEffectSink for Io {
    fn apply<'a>(&'a self, _: CoreEffects) -> CoreFuture<'a, Result<(), CoreEffectFailure>> {
        Box::pin(async { Ok(()) })
    }
}
impl WrappedSessionSpawner for Io {
    fn spawn_and_wait<'a>(
        &'a self,
        spec: WrappedSpawnSpec,
        _: Duration,
        _: &'a HttpWaitCancellation,
    ) -> CoreFuture<'a, SpawnWaitOutcome> {
        Box::pin(async move {
            let number = self.starts.fetch_add(1, Ordering::SeqCst) + 100;
            self.specs.lock().unwrap().push(spec.clone());
            self.entered.add_permits(1);
            self.release.acquire().await.unwrap().forget();
            let core = self.core.lock().unwrap().upgrade().unwrap();
            let registered = core
                .register(
                    RegisterRequest {
                        message: crate::proto::Message {
                            provider: spec.provider,
                            cwd: spec.cwd.to_string_lossy().into_owned(),
                            label: spec.label,
                            pid: number as i64,
                            cols: 80,
                            rows: 24,
                            ..Default::default()
                        },
                        spawn_proof: spec
                            .registration_proof
                            .map(|proof| proof.as_header_value().to_owned()),
                    },
                    WrapperConnectionId(number as u64),
                    Timestamp::now(),
                )
                .await
                .unwrap();
            SpawnWaitOutcome::Registered(registered.binding)
        })
    }
}
#[derive(Default)]
struct BoundExecutor(OnceLock<Arc<dyn ConfirmationExecutor>>);
impl ConfirmationExecutor for BoundExecutor {
    fn presentation(&self) -> Result<ConfirmationPresentation, SessionError> {
        self.0.get().unwrap().presentation()
    }
    fn prepare_billing(
        &self,
        body: ResolvedChildSpawn,
        shown_revision: Option<&str>,
    ) -> Result<ResolvedChildSpawn, SessionError> {
        self.0.get().unwrap().prepare_billing(body, shown_revision)
    }
    fn spawn<'a>(
        &'a self,
        r: ConfirmedChildRequest,
        c: TaskCancellation,
    ) -> CoreFuture<'a, Result<ChildSpawnResult, SessionError>> {
        self.0.get().unwrap().spawn(r, c)
    }
    fn child_folder(
        &self,
        parent: &SessionSnapshot,
        requested: &str,
    ) -> Result<Option<crate::orchestration::child_launch::ChildFolder>, SessionError> {
        self.0.get().unwrap().child_folder(parent, requested)
    }
    fn record_refusal<'a>(
        &'a self,
        r: &'a PendingSpawnConfirmation,
        c: TaskCancellation,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        self.0.get().unwrap().record_refusal(r, c)
    }
    fn notify_waiter_gone<'a>(
        &'a self,
        r: &'a PendingSpawnConfirmation,
        outcome: &'a Result<ChildSpawnResult, SessionError>,
        c: TaskCancellation,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        self.0.get().unwrap().notify_waiter_gone(r, outcome, c)
    }
}
struct Fixture {
    _tasks: HubTaskOwner,
    core: Arc<SessionEngine>,
    route: Arc<ChildHttp>,
    io: Arc<Io>,
    parent: SessionBinding,
    paths: RuntimePaths,
    config: Arc<ConfigStore>,
    // Last: fields drop in this order, and on Windows the folder cannot be
    // removed while a field above still holds a file inside it.
    _root: tempfile::TempDir,
}
async fn fixture(confirm: &str, limit: i64) -> Fixture {
    fixture_with_registry(
        confirm,
        limit,
        Arc::new(|| Err(std::io::Error::other("synthetic fixture forbids providers"))),
    )
    .await
}
async fn fixture_with_registry(
    confirm: &str,
    limit: i64,
    registry: crate::application::spawn_policy::RegistrySnapshot,
) -> Fixture {
    fixture_with_parent(confirm, limit, registry, "copilot").await
}
async fn fixture_with_parent(
    confirm: &str,
    limit: i64,
    registry: crate::application::spawn_policy::RegistrySnapshot,
    parent_provider: &str,
) -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let runtime = root.path().join("trial");
    std::fs::create_dir(&runtime).unwrap();
    let project = runtime.join("project");
    std::fs::create_dir(&project).unwrap();
    let paths = RuntimePaths::trial(&runtime, 49677, &root.path().join("installed")).unwrap();
    let mut cfg = Config::default();
    cfg.orchestration.spawn_confirm_mode = confirm.into();
    cfg.orchestration.max_children_per_parent = limit;
    let config = Arc::new(ConfigStore::new(paths.clone(), cfg).unwrap());
    let tasks = HubTaskOwner::new(tokio::runtime::Handle::current());
    let io = Arc::new(Io {
        core: Mutex::new(Weak::new()),
        entered: Semaphore::new(0),
        release: Semaphore::new(0),
        starts: AtomicUsize::new(0),
        sent: Mutex::new(Vec::new()),
        specs: Mutex::new(Vec::new()),
    });
    let effects: Arc<dyn CoreEffectSink> = io.clone();
    let bound = Arc::new(BoundExecutor::default());
    let core = Arc::new(SessionEngine::new(
        EngineOptions {
            confirmation_executor: Some(bound.clone()),
            ..Default::default()
        },
        Arc::new(SessionJournal::new(
            paths.clone(),
            None,
            JournalOptions::default(),
        )),
        io.clone(),
        effects.clone(),
        io.clone(),
        CoreEventBus::new(64).unwrap(),
    ));
    *io.core.lock().unwrap() = Arc::downgrade(&core);
    let parent = core
        .register(
            RegisterRequest {
                message: crate::proto::Message {
                    provider: parent_provider.into(),
                    cwd: project.to_string_lossy().into_owned(),
                    pid: 7,
                    cols: 80,
                    rows: 24,
                    ..Default::default()
                },
                spawn_proof: None,
            },
            WrapperConnectionId(1),
            Timestamp::now(),
        )
        .await
        .unwrap()
        .binding;
    let workers = SessionWorkers::new(
        config.clone(),
        paths.clone(),
        Arc::new(FilesService::new(project.clone(), paths.clone())),
        tasks.handle(),
        Arc::new(|_, _| {}),
    );
    workers
        .bind(Arc::downgrade(&core), Arc::downgrade(&effects))
        .unwrap();
    let program = OrchestrationProgram::new(OrchestrationDependencies {
        core: Arc::downgrade(&core),
        effects: Arc::downgrade(&effects),
        config: config.clone(),
        paths: paths.clone(),
        registry,
        environment: vec![],
        hub_cwd: project.clone(),
        workers,
        tasks: tasks.handle(),
        warning: Arc::new(|_, _| {}),
    })
    .unwrap();
    let home = runtime.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let preparation = ChildPreparer::new(
        &paths,
        project,
        Some(home),
        WorktreeGit::new("git".into(), Default::default()),
    )
    .unwrap();
    let executor: Arc<dyn ConfirmationExecutor> = Arc::new(ChildLaunchExecutor::new(
        Arc::downgrade(&core),
        config.clone(),
        preparation,
        program.clone(),
    ));
    assert!(bound.0.set(executor.clone()).is_ok());
    let route = Arc::new(ChildHttp::new(
        core.clone(),
        program,
        executor,
        effects,
        config.clone(),
        tasks.handle(),
    ));
    Fixture {
        _root: root,
        _tasks: tasks,
        core,
        route,
        io,
        parent,
        paths,
        config,
    }
}
fn scoped_request(parent: SessionBinding, extra: serde_json::Value) -> Request {
    let mut body = serde_json::json!({"role":"worker","provider":"copilot","same_tree":true});
    body.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    Request {
        method: "POST".into(),
        path: format!("/api/sessions/{}/spawn-child", parent.session.0),
        body: serde_json::to_vec(&body).unwrap(),
        ..Default::default()
    }
}
#[tokio::test]
async fn a_session_credential_cannot_start_a_child_outside_its_workspace() {
    let f = fixture("off", 4).await;
    std::fs::create_dir_all(f.paths.root().join("sibling")).unwrap();
    for cwd in ["../sibling", "nowhere/../../sibling"] {
        let response = f
            .route
            .spawn_scoped(
                &scoped_request(f.parent, serde_json::json!({"cwd": cwd})),
                None,
                &HttpWaitCancellation::default(),
                Timestamp::now(),
                Some(f.parent),
            )
            .await;
        assert_eq!(response.status, 403, "{cwd}");
        let json: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
        assert_eq!(json["error"], "cwd_outside_workspace", "{cwd}");
    }
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
    // Inside the parent's own folder is fine.
    std::fs::create_dir(f.paths.root().join("project").join("inner")).unwrap();
    f.io.release.add_permits(1);
    let response = f
        .route
        .spawn_scoped(
            &scoped_request(f.parent, serde_json::json!({"cwd": "inner"})),
            None,
            &HttpWaitCancellation::default(),
            Timestamp::now(),
            Some(f.parent),
        )
        .await;
    assert_eq!(response.status, 200);
}
#[tokio::test]
async fn a_session_credential_cannot_raise_its_tier_or_bring_its_own_approval_mode() {
    let f = fixture("off", 4).await;
    let mut cfg = f.config.snapshot().unwrap();
    cfg.config.orchestration.child_permission_default = "bounded".into();
    f.config
        .publish_then_persist_legacy(cfg.revision, cfg.config)
        .unwrap();
    f.io.release.add_permits(1);
    let response = f
        .route
        .spawn_scoped(
            &scoped_request(
                f.parent,
                serde_json::json!({"permission_preset": "full", "permission_mode": "bypassPermissions"}),
            ),
            None,
            &HttpWaitCancellation::default(),
            Timestamp::now(),
            Some(f.parent),
        )
        .await;
    assert_eq!(response.status, 200);
    let specs = f.io.specs.lock().unwrap();
    assert_eq!(specs.len(), 1);
    assert_eq!(
        specs[0].permission_mode,
        crate::config::PERMISSION_MODE_BOUNDED
    );
    assert_ne!(specs[0].permission_mode, "bypassPermissions");
}
#[tokio::test]
async fn a_tier_a_person_remembered_for_the_role_is_not_lowered_by_the_ceiling() {
    let f = fixture("off", 4).await;
    let mut cfg = f.config.snapshot().unwrap();
    cfg.config.orchestration.child_permission_default = "bounded".into();
    cfg.config
        .user_prefs
        .spawn
        .role_permission
        .insert("worker".into(), "full".into());
    f.config
        .publish_then_persist_legacy(cfg.revision, cfg.config)
        .unwrap();
    f.io.release.add_permits(1);
    let response = f
        .route
        .spawn_scoped(
            &scoped_request(f.parent, serde_json::json!({})),
            None,
            &HttpWaitCancellation::default(),
            Timestamp::now(),
            Some(f.parent),
        )
        .await;
    assert_eq!(response.status, 200);
    let specs = f.io.specs.lock().unwrap();
    assert_eq!(specs[0].permission_mode, "bypassPermissions");
}
// ---- A folder outside the parent's workspace, approved in the dashboard. ----

/// A Windows junction made with a `\\?\` spelling is not followed; use the plain one.
#[cfg(windows)]
fn plain(path: &std::path::Path) -> String {
    let text = path.to_string_lossy().into_owned();
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned()
}
fn link_dir(link: &std::path::Path, target: &std::path::Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    {
        let status = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "New-Item -ItemType Junction -Path $env:LINK_PATH -Target $env:LINK_TARGET | Out-Null",
            ])
            .env("LINK_PATH", plain(link))
            .env("LINK_TARGET", plain(target))
            .status()
            .unwrap();
        assert!(status.success());
    }
}
async fn register_parent_in(f: &Fixture, cwd: &std::path::Path) -> SessionBinding {
    f.core
        .register(
            RegisterRequest {
                message: crate::proto::Message {
                    provider: "copilot".into(),
                    cwd: cwd.to_string_lossy().into_owned(),
                    pid: 9,
                    cols: 80,
                    rows: 24,
                    ..Default::default()
                },
                spawn_proof: None,
            },
            WrapperConnectionId(7),
            Timestamp::now(),
        )
        .await
        .unwrap()
        .binding
}
fn spawn_in_background(
    f: &Fixture,
    parent: SessionBinding,
    cwd: &std::path::Path,
) -> tokio::task::JoinHandle<Response> {
    spawn_in_background_with(f, parent, serde_json::json!({"cwd": cwd.to_string_lossy()}))
}
fn spawn_in_background_with(
    f: &Fixture,
    parent: SessionBinding,
    body: serde_json::Value,
) -> tokio::task::JoinHandle<Response> {
    let route = f.route.clone();
    let request = scoped_request(parent, body);
    tokio::spawn(async move {
        route
            .spawn_scoped(
                &request,
                None,
                &HttpWaitCancellation::default(),
                Timestamp::now(),
                Some(parent),
            )
            .await
    })
}
async fn pending_confirmation(f: &Fixture) -> PendingSpawnConfirmation {
    bounded(async {
        loop {
            if let Some(p) = f.core.pending().into_iter().next() {
                break p;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
}
/// Answers the pending confirmation; `dashboard` carries the dashboard's proof.
async fn decide(f: &Fixture, pending: PendingSpawnConfirmation, approved: bool, dashboard: bool) {
    let mut proof = VerifiedConfirmationRequest::after_server_authentication(f.core.auth_epoch());
    if dashboard {
        proof = proof.with_ui_origin(Some(VerifiedUiOrigin::after_server_verification(
            f.core.auth_epoch(),
        )));
    }
    let decision = f
        .core
        .clone()
        .accept_decision(
            SpawnConfirmationResponse {
                confirmation_id: pending.id,
                approved,
                ..Default::default()
            },
            proof,
            Timestamp::now(),
        )
        .unwrap();
    f.io.release.add_permits(1);
    let task = tokio::spawn(decision.run(TaskCancellation::default()).unwrap());
    bounded(task).await.unwrap();
}
fn canonical_plain(path: &std::path::Path) -> String {
    let real = std::fs::canonicalize(path)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    real.strip_prefix(r"\\?\").unwrap_or(&real).to_owned()
}
#[tokio::test]
async fn an_outside_folder_is_shown_resolved_and_launched_there_once_approved() {
    let f = fixture("on", 4).await;
    let other = f.paths.root().join("other");
    std::fs::create_dir_all(&other).unwrap();
    let written = f.paths.root().join("project").join("..").join("other");
    let started = spawn_in_background(&f, f.parent, &written);
    let pending = pending_confirmation(&f).await;
    // The dialog shows the resolved folder, not the spelling the AI wrote.
    assert_eq!(pending.body.request().cwd, canonical_plain(&other));
    decide(&f, pending, true, true).await;
    assert_eq!(bounded(started).await.unwrap().status, 200);
    assert_eq!(
        f.io.specs.lock().unwrap()[0].cwd.to_string_lossy(),
        canonical_plain(&other)
    );
}
#[tokio::test]
async fn a_refused_or_token_only_approval_never_starts_a_child_outside() {
    let f = fixture("on", 4).await;
    let other = f.paths.root().join("other");
    std::fs::create_dir_all(&other).unwrap();
    for (approved, dashboard) in [(false, true), (true, false)] {
        // An attended child: a token-only approval of a full-access one is refused
        // before this (stage 0), so the outside check is what this case shows.
        let started = spawn_in_background_with(
            &f,
            f.parent,
            serde_json::json!({"cwd": other.to_string_lossy(), "permission_preset": "attended"}),
        );
        let pending = pending_confirmation(&f).await;
        decide(&f, pending, approved, dashboard).await;
        let response = bounded(started).await.unwrap();
        assert_eq!(response.status, 403, "{approved} {dashboard}");
        let json: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
        assert_eq!(
            json["error"],
            if approved {
                "cwd_outside_workspace"
            } else {
                "spawn_refused"
            },
            "{approved} {dashboard}"
        );
    }
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
}
#[tokio::test]
async fn a_credential_folder_is_refused_even_before_a_dialog_would_be_shown() {
    let f = fixture("on", 4).await;
    let home = f.paths.root().join("home");
    std::fs::create_dir_all(home.join(".ssh").join("keys")).unwrap();
    // As written, and through a link in the parent's own folder.
    let link = f.paths.root().join("project").join("innocent");
    link_dir(&link, &home.join(".ssh"));
    for target in [home.join(".ssh"), home.join(".ssh").join("keys"), link] {
        let response = spawn_in_background(&f, f.parent, &target).await.unwrap();
        assert_eq!(response.status, 403, "{}", target.display());
    }
    assert!(f.core.pending().is_empty());
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
}
#[tokio::test]
async fn a_conductor_in_home_may_spawn_into_a_project_folder_once_approved() {
    let f = fixture("on", 4).await;
    let home = f.paths.root().join("home");
    let project = f.paths.root().join("work").join("project");
    std::fs::create_dir_all(&project).unwrap();
    let parent = register_parent_in(&f, &home).await;
    let started = spawn_in_background(&f, parent, &project);
    let pending = pending_confirmation(&f).await;
    assert_eq!(pending.body.request().cwd, canonical_plain(&project));
    decide(&f, pending, true, true).await;
    assert_eq!(bounded(started).await.unwrap().status, 200);
    assert_eq!(
        f.io.specs.lock().unwrap()[0].cwd.to_string_lossy(),
        canonical_plain(&project)
    );
    // Home itself is never a child's folder, approved or not.
    let refused = spawn_in_background(&f, parent, &home).await.unwrap();
    assert_eq!(refused.status, 400);
}
#[tokio::test]
async fn a_folder_that_changed_after_approval_is_not_launched() {
    let f = fixture("on", 4).await;
    let other = f.paths.root().join("other");
    let elsewhere = f.paths.root().join("elsewhere");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::create_dir_all(&elsewhere).unwrap();
    let started = spawn_in_background(&f, f.parent, &other);
    let pending = pending_confirmation(&f).await;
    // Between the approval being shown and the launch, the folder becomes a link.
    std::fs::remove_dir(&other).unwrap();
    link_dir(&other, &elsewhere);
    decide(&f, pending, true, true).await;
    let response = bounded(started).await.unwrap();
    assert_eq!(response.status, 403);
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
}
#[tokio::test]
async fn without_a_dialog_the_child_stays_in_the_parents_folder() {
    let f = fixture("off", 4).await;
    let other = f.paths.root().join("other");
    std::fs::create_dir_all(&other).unwrap();
    let response = spawn_in_background(&f, f.parent, &other).await.unwrap();
    assert_eq!(response.status, 403);
    assert!(f.core.pending().is_empty());
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
}
fn request(parent: SessionBinding, origin: &str) -> Request {
    Request {method:"POST".into(),path:format!("/api/sessions/{}/spawn-child",parent.session.0),body:serde_json::to_vec(&serde_json::json!({"role":"worker","provider":"copilot","same_tree":true,"origin":origin})).unwrap(),..Default::default()}
}
async fn bounded<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(5), future)
        .await
        .expect("synthetic lifecycle stalled")
}
#[tokio::test]
async fn cancelled_http_retains_direct_real_executor_launch_and_admission() {
    let f = fixture("off", 4).await;
    let route = f.route.clone();
    let req = request(f.parent, "");
    let wait = HttpWaitCancellation::default();
    let owned_wait = wait.clone();
    let http = tokio::spawn(async move {
        route
            .spawn_authenticated(&req, None, &owned_wait, Timestamp::now())
            .await
    });
    bounded(f.io.entered.acquire()).await.unwrap().forget();
    wait.cancel();
    assert_eq!(bounded(http).await.unwrap().status, 503);
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 1);
    assert_eq!(f.core.snapshots().len(), 1);
    f.io.release.add_permits(1);
    bounded(async {
        while f.core.snapshots().len() != 2 {
            tokio::task::yield_now().await;
        }
    })
    .await;
    let child = f
        .core
        .snapshots()
        .into_iter()
        .find(|s| s.parent_session_id == f.parent.session)
        .unwrap();
    assert_eq!(child.role, "worker");
    assert!(!child.board_path.is_empty());
    assert!(f.core.pending().is_empty());
}
#[tokio::test]
async fn cancelled_confirmation_waiter_leaves_pending_then_real_approval_starts_child() {
    let f = fixture("on", 4).await;
    let route = f.route.clone();
    let req = request(f.parent, "ui");
    let wait = HttpWaitCancellation::default();
    let owned_wait = wait.clone();
    let http = tokio::spawn(async move {
        route
            .spawn_authenticated(&req, None, &owned_wait, Timestamp::now())
            .await
    });
    let pending = bounded(async {
        loop {
            if let Some(p) = f.core.pending().into_iter().next() {
                break p;
            }
            tokio::task::yield_now().await;
        }
    })
    .await;
    wait.cancel();
    assert_eq!(bounded(http).await.unwrap().status, 503);
    assert_eq!(f.core.pending().len(), 1);
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
    let decision = f
        .core
        .clone()
        .accept_decision(
            SpawnConfirmationResponse {
                confirmation_id: pending.id,
                approved: true,
                ..Default::default()
            },
            // The person approves on the dashboard (a full-access child needs its proof).
            VerifiedConfirmationRequest::after_server_authentication(AuthEpoch(0)).with_ui_origin(
                Some(VerifiedUiOrigin::after_server_verification(AuthEpoch(0))),
            ),
            Timestamp::now(),
        )
        .unwrap();
    let future = decision.run(TaskCancellation::default()).unwrap();
    let task = tokio::spawn(future);
    bounded(f.io.entered.acquire()).await.unwrap().forget();
    f.io.release.add_permits(1);
    assert!(matches!(
        bounded(task).await.unwrap(),
        ConfirmationOutcome::Approved(_)
    ));
    assert!(f.core.pending().is_empty());
    assert_eq!(f.core.snapshots().len(), 2);
}
#[tokio::test]
async fn bound_ui_and_approved_confirmation_reuse_source_human_capacity() {
    let f = fixture("on", 1).await;
    for role in ["first", "second"] {
        let route = f.route.clone();
        let mut req = request(f.parent, "ui");
        req.body = serde_json::to_vec(
            &serde_json::json!({"role":role,"provider":"copilot","same_tree":true,"origin":"ui"}),
        )
        .unwrap();
        let launch = tokio::spawn(async move {
            route
                .spawn_authenticated(
                    &req,
                    Some(VerifiedUiOrigin::after_server_verification(AuthEpoch(0))),
                    &HttpWaitCancellation::default(),
                    Timestamp::now(),
                )
                .await
        });
        bounded(f.io.entered.acquire()).await.unwrap().forget();
        assert!(f.core.pending().is_empty());
        f.io.release.add_permits(1);
        assert_eq!(bounded(launch).await.unwrap().status, 200);
    }
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 2);
    let route = f.route.clone();
    let req = request(f.parent, "");
    let http = tokio::spawn(async move {
        route
            .spawn_authenticated(
                &req,
                None,
                &HttpWaitCancellation::default(),
                Timestamp::now(),
            )
            .await
    });
    let pending = bounded(async {
        loop {
            if let Some(p) = f.core.pending().into_iter().next() {
                break p;
            }
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 2);
    let decision = f
        .core
        .clone()
        .accept_decision(
            SpawnConfirmationResponse {
                confirmation_id: pending.id,
                approved: true,
                ..Default::default()
            },
            // The person approves on the dashboard (a full-access child needs its proof).
            VerifiedConfirmationRequest::after_server_authentication(AuthEpoch(0)).with_ui_origin(
                Some(VerifiedUiOrigin::after_server_verification(AuthEpoch(0))),
            ),
            Timestamp::now(),
        )
        .unwrap();
    let committed = decision.run(TaskCancellation::default()).unwrap();
    let accepted = tokio::spawn(committed);
    bounded(f.io.entered.acquire()).await.unwrap().forget();
    f.io.release.add_permits(1);
    let outcome = bounded(accepted).await.unwrap();
    assert!(matches!(outcome, ConfirmationOutcome::Approved(_)));
    let response = bounded(http).await.unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 3);
    assert!(f.core.pending().is_empty());
}
#[tokio::test]
async fn duplicate_role_is_refused_before_publishing_a_confirmation() {
    let f = fixture("on", 4).await;
    let route = f.route.clone();
    let req = request(f.parent, "ui");
    let first = tokio::spawn(async move {
        route
            .spawn_authenticated(
                &req,
                Some(VerifiedUiOrigin::after_server_verification(AuthEpoch(0))),
                &HttpWaitCancellation::default(),
                Timestamp::now(),
            )
            .await
    });
    bounded(f.io.entered.acquire()).await.unwrap().forget();
    f.io.release.add_permits(1);
    assert_eq!(bounded(first).await.unwrap().status, 200);
    let response = bounded(f.route.spawn_authenticated(
        &request(f.parent, ""),
        None,
        &HttpWaitCancellation::default(),
        Timestamp::now(),
    ))
    .await;
    assert_eq!(response.status, 409);
    let json: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    assert_eq!(json["error"], "duplicate_role_child");
    assert!(f.core.pending().is_empty());
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 1);
    let mut forced = request(f.parent, "");
    forced.body = serde_json::to_vec(
        &serde_json::json!({"role":"worker","provider":"copilot","same_tree":true,"force":true}),
    )
    .unwrap();
    let route = f.route.clone();
    let http = tokio::spawn(async move {
        route
            .spawn_authenticated(
                &forced,
                None,
                &HttpWaitCancellation::default(),
                Timestamp::now(),
            )
            .await
    });
    bounded(async {
        while f.core.pending().is_empty() {
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 1);
    http.abort();
}
#[tokio::test]
async fn actual_inject_queue_preserves_raw_controls_and_interrupt_order() {
    let f = fixture("off", 4).await;
    let control = crate::hub::child_control::ChildControl::new(
        f.core.clone(),
        f.route.program.clone(),
        f._tasks.handle(),
        Arc::new(|_, _| {}),
    );
    let req = Request {
        method: "POST".into(),
        path: format!("/api/sessions/{}/inject", f.parent.session.0),
        body: serde_json::to_vec(
            &serde_json::json!({"text":"raw\u{1b}[31m\u{7}","press_enter":false,"interrupt":true}),
        )
        .unwrap(),
        ..Default::default()
    };
    assert_eq!(
        control.handle_authenticated(&req, Timestamp::now()).status,
        200
    );
    bounded(async {
        while f.io.sent.lock().unwrap().len() < 2 {
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert_eq!(
        &*f.io.sent.lock().unwrap(),
        &[vec![0x1b], b"raw\x1b[31m\x07".to_vec()]
    );
    let invalid = Request {
        body: serde_json::to_vec(
            &serde_json::json!({"text":"no","from_session_id":f.parent.session.0}),
        )
        .unwrap(),
        ..req
    };
    assert_eq!(
        control
            .handle_authenticated(&invalid, Timestamp::now())
            .status,
        400
    );
    assert_eq!(f.io.sent.lock().unwrap().len(), 2);
}
#[tokio::test]
async fn audit_n06_inject_types_nothing_into_a_session_that_shows_an_approval_prompt() {
    let f = fixture("off", 4).await;
    let control = crate::hub::child_control::ChildControl::new(
        f.core.clone(),
        f.route.program.clone(),
        f._tasks.handle(),
        Arc::new(|_, _| {}),
    );
    let inject = |body: serde_json::Value| Request {
        method: "POST".into(),
        path: format!("/api/sessions/{}/inject", f.parent.session.0),
        body: serde_json::to_vec(&body).unwrap(),
        ..Default::default()
    };
    let screen =
        "\x1b[2J\x1b[HAllow this command?\r\nDo you want to proceed?\r\n❯ 1. Yes\r\n  2. No"
            .as_bytes()
            .to_vec();
    drop(
        f.core
            .observe_output(
                f.parent,
                OutputChunk {
                    total_pty_bytes: screen.len() as i64,
                    bytes: screen,
                },
                Timestamp::now(),
            )
            .unwrap(),
    );
    assert!(
        f.core
            .details(f.parent.session)
            .unwrap()
            .approval
            .record
            .is_some(),
        "fixture must show a prompt"
    );
    // An instruction with its Enter would answer the prompt; an interrupt's ESC
    // would dismiss it. Neither is what the caller meant.
    for body in [
        serde_json::json!({"text":"continue with the next step","press_enter":true}),
        serde_json::json!({"text":"stop","press_enter":false,"interrupt":true}),
    ] {
        let response = control.handle_authenticated(&inject(body), Timestamp::now());
        assert_eq!(response.status, 409);
        assert!(
            String::from_utf8_lossy(&response.body).contains("session_waiting_approval"),
            "{}",
            String::from_utf8_lossy(&response.body)
        );
    }
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    assert!(f.io.sent.lock().unwrap().is_empty());
}
#[tokio::test]
async fn autonomous_spawn_without_confirmation_keeps_configured_capacity() {
    let f = fixture("off", 1).await;
    let route = f.route.clone();
    let req = request(f.parent, "ui");
    let first = tokio::spawn(async move {
        route
            .spawn_authenticated(
                &req,
                Some(VerifiedUiOrigin::after_server_verification(AuthEpoch(0))),
                &HttpWaitCancellation::default(),
                Timestamp::now(),
            )
            .await
    });
    bounded(f.io.entered.acquire()).await.unwrap().forget();
    f.io.release.add_permits(1);
    assert_eq!(bounded(first).await.unwrap().status, 200);
    let mut req = request(f.parent, "");
    req.body = serde_json::to_vec(
        &serde_json::json!({"role":"another","provider":"copilot","same_tree":true}),
    )
    .unwrap();
    let response = bounded(f.route.spawn_authenticated(
        &req,
        None,
        &HttpWaitCancellation::default(),
        Timestamp::now(),
    ))
    .await;
    assert_eq!(response.status, 429);
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 1);
    assert!(f.core.pending().is_empty());
}
#[tokio::test]
async fn children_query_includes_terminal_children_and_unknown_parent_is_empty() {
    let f = fixture("off", 4).await;
    let route = f.route.clone();
    let req = request(f.parent, "");
    let http = tokio::spawn(async move {
        route
            .spawn_authenticated(
                &req,
                None,
                &HttpWaitCancellation::default(),
                Timestamp::now(),
            )
            .await
    });
    bounded(f.io.entered.acquire()).await.unwrap().forget();
    f.io.release.add_permits(1);
    assert_eq!(bounded(http).await.unwrap().status, 200);
    let child = f
        .core
        .snapshots()
        .into_iter()
        .find(|s| s.parent_session_id == f.parent.session)
        .unwrap();
    f.core
        .mark_orchestration_child_state(
            f.core.details(child.id).unwrap().binding,
            "timeout",
            Timestamp::now(),
        )
        .unwrap();
    let control = crate::hub::child_control::ChildControl::new(
        f.core.clone(),
        f.route.program.clone(),
        f._tasks.handle(),
        Arc::new(|_, _| {}),
    );
    let req = Request {
        method: "GET".into(),
        path: format!("/api/sessions/{}/children", f.parent.session.0),
        ..Default::default()
    };
    let response = control.handle_authenticated(&req, Timestamp::now());
    assert_eq!(response.status, 200);
    let json: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    assert_eq!(json["children"].as_array().unwrap().len(), 1);
    assert_eq!(json["children"][0]["state"], "timeout");
    let unknown = Request {
        path: "/api/sessions/999999/children".into(),
        ..req
    };
    let json: serde_json::Value = serde_json::from_slice(
        &control
            .handle_authenticated(&unknown, Timestamp::now())
            .body,
    )
    .unwrap();
    assert!(json["children"].as_array().unwrap().is_empty());
}

fn registered_registry() -> crate::application::spawn_policy::RegistrySnapshot {
    use crate::proto::provider::{Definition, HeadlessDefinition, LaunchDefinition, Layers};
    let definition = |id: &str, headless: bool| Definition {
        schema_version: 1,
        id: id.into(),
        display_name: "Fixture Agent".into(),
        launch: Some(LaunchDefinition {
            executable: "fixture-agent-bin".into(),
            headless: headless.then(|| HeadlessDefinition {
                args: vec!["-p".into()],
                format: "text".into(),
                prompt_via: "arg".into(),
            }),
            ..Default::default()
        }),
        ..Default::default()
    };
    let registry = crate::profile::registry::Registry::build(
        Layers {
            embedded: Some(crate::profile::registry::embedded_definitions().unwrap()),
            user: Some(vec![
                definition("fixture-headless", true),
                definition("fixture-plain", false),
            ]),
            ..Default::default()
        },
        &crate::profile::registry::default_adapters(),
    );
    Arc::new(move || Ok(registry.clone()))
}
fn child_request(parent: SessionBinding, body: serde_json::Value) -> Request {
    let mut request = request(parent, "");
    request.body = serde_json::to_vec(&body).unwrap();
    request
}
#[tokio::test]
async fn unknown_provider_is_refused_with_built_ins_and_registered_ids() {
    let f = fixture_with_registry("off", 4, registered_registry()).await;
    let response = f
        .route
        .spawn_authenticated(
            &child_request(
                f.parent,
                serde_json::json!({"role":"worker","provider":"nope","same_tree":true}),
            ),
            None,
            &HttpWaitCancellation::default(),
            Timestamp::now(),
        )
        .await;
    assert_eq!(response.status, 400);
    let body = String::from_utf8(response.body).unwrap();
    assert!(
        body.contains(
            "valid providers are: claude, codex, copilot, cursor-agent, opencode, grok, command-code, fixture-headless, fixture-plain"
        ),
        "{body}"
    );
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
}
#[tokio::test]
async fn registered_headless_provider_starts_a_child_without_built_in_flags() {
    let f = fixture_with_registry("off", 4, registered_registry()).await;
    let route = f.route.clone();
    let req = child_request(
        f.parent,
        serde_json::json!({"role":"worker","provider":"fixture-headless","execution_mode":"headless","permission_preset":"full","same_tree":true}),
    );
    let launch = tokio::spawn(async move {
        route
            .spawn_authenticated(
                &req,
                None,
                &HttpWaitCancellation::default(),
                Timestamp::now(),
            )
            .await
    });
    bounded(f.io.entered.acquire()).await.unwrap().forget();
    f.io.release.add_permits(1);
    assert_eq!(bounded(launch).await.unwrap().status, 200);
    let specs = f.io.specs.lock().unwrap();
    assert_eq!(specs.len(), 1);
    assert_eq!(specs[0].provider, "fixture-headless");
    assert_eq!(specs[0].execution_mode, "headless");
    assert!(specs[0].permission_mode.is_empty());
    assert!(specs[0].sandbox.is_empty());
    assert!(!specs[0].risk_confirmed);
}
#[tokio::test]
async fn registered_provider_without_headless_definition_is_refused_for_headless() {
    let f = fixture_with_registry("off", 4, registered_registry()).await;
    let response = f
        .route
        .spawn_authenticated(
            &child_request(
                f.parent,
                serde_json::json!({"role":"worker","provider":"fixture-plain","execution_mode":"headless","same_tree":true}),
            ),
            None,
            &HttpWaitCancellation::default(),
            Timestamp::now(),
        )
        .await;
    assert_eq!(response.status, 400);
    let body = String::from_utf8(response.body).unwrap();
    assert!(
        body.contains("headless is not supported for this provider"),
        "{body}"
    );
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
}

/// A registry with one registered ACP provider, `fixture-acp`. A built-in id
/// cannot be made an ACP one (an override keeps its shipped connection), so a
/// test that needs an ACP parent registers the parent as `fixture-acp`.
fn acp_registry_build() -> crate::profile::registry::Registry {
    use crate::proto::provider::{Definition, LaunchDefinition, Layers};
    let acp = |id: &str| Definition {
        schema_version: 1,
        id: id.into(),
        display_name: "Fixture ACP".into(),
        connection: "acp".into(),
        launch: Some(LaunchDefinition {
            executable: "fixture-acp-bin".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    // A terminal provider declared `human_only`: driven by a person only, too.
    let person = Definition {
        schema_version: 1,
        id: "fixture-person".into(),
        display_name: "Fixture Person".into(),
        human_only: true,
        launch: Some(LaunchDefinition {
            executable: "fixture-person-bin".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    crate::profile::registry::Registry::build(
        Layers {
            embedded: Some(crate::profile::registry::embedded_definitions().unwrap()),
            user: Some(vec![acp("fixture-acp"), person]),
            ..Default::default()
        },
        &crate::profile::registry::default_adapters(),
    )
}
fn acp_registry() -> crate::application::spawn_policy::RegistrySnapshot {
    let registry = acp_registry_build();
    Arc::new(move || Ok(registry.clone()))
}
#[tokio::test]
async fn an_acp_provider_is_refused_as_a_child() {
    let f = fixture_with_registry("off", 4, acp_registry()).await;
    let response = f
        .route
        .spawn_authenticated(
            &child_request(
                f.parent,
                serde_json::json!({"role":"worker","provider":"fixture-acp","same_tree":true}),
            ),
            None,
            &HttpWaitCancellation::default(),
            Timestamp::now(),
        )
        .await;
    assert_eq!(response.status, 403);
    assert!(
        String::from_utf8(response.body)
            .unwrap()
            .contains("automation_refused")
    );
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
}
#[tokio::test]
async fn no_child_is_started_under_an_acp_parent() {
    let f = fixture_with_parent("off", 4, acp_registry(), "fixture-acp").await;
    let response = f
        .route
        .spawn_authenticated(
            &child_request(
                f.parent,
                serde_json::json!({"role":"worker","provider":"claude","same_tree":true}),
            ),
            None,
            &HttpWaitCancellation::default(),
            Timestamp::now(),
        )
        .await;
    assert_eq!(response.status, 403);
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
}
#[tokio::test]
async fn an_acp_session_takes_no_inject_from_another_session() {
    // An ACP provider can no longer register as a terminal session, so the
    // session exists first and the registry declares it ACP afterwards (the
    // gate under test still has to hold for such a session).
    let f = fixture_with_parent("off", 4, registered_registry(), "fixture-acp").await;
    let _guard = crate::profile::declared::install_test_registry(acp_registry_build());
    let control = crate::hub::child_control::ChildControl::new(
        f.core.clone(),
        f.route.program.clone(),
        f._tasks.handle(),
        Arc::new(|_, _| {}),
    );
    let req = Request {
        method: "POST".into(),
        path: format!("/api/sessions/{}/inject", f.parent.session.0),
        body: br#"{"text":"hello","press_enter":true}"#.to_vec(),
        ..Default::default()
    };
    let response = control.handle_authenticated(&req, Timestamp::now());
    assert_eq!(response.status, 403);
}
/// What a refused route answered: the status and the `detail` reason.
fn refusal(response: Response) -> (u16, String) {
    let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    (
        response.status,
        body["detail"].as_str().unwrap_or_default().to_owned(),
    )
}
#[tokio::test]
async fn a_human_only_terminal_provider_is_refused_as_a_child_even_from_the_dashboard() {
    let f = fixture_with_registry("off", 4, acp_registry()).await;
    for origin in ["", "ui"] {
        let response = f
            .route
            .spawn_authenticated(
                &child_request(
                    f.parent,
                    serde_json::json!({"role":"worker","provider":"fixture-person","same_tree":true,"origin":origin}),
                ),
                Some(VerifiedUiOrigin::after_server_verification(
                    f.core.auth_epoch(),
                )),
                &HttpWaitCancellation::default(),
                Timestamp::now(),
            )
            .await;
        assert_eq!(
            refusal(response),
            (403, crate::profile::declared::HUMAN_ONLY.to_owned()),
            "{origin:?}"
        );
    }
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
}
#[tokio::test]
async fn no_child_is_started_under_a_human_only_terminal_parent() {
    let f = fixture_with_parent("off", 4, acp_registry(), "fixture-person").await;
    let response = f
        .route
        .spawn_authenticated(
            &child_request(
                f.parent,
                serde_json::json!({"role":"worker","provider":"claude","same_tree":true}),
            ),
            None,
            &HttpWaitCancellation::default(),
            Timestamp::now(),
        )
        .await;
    assert_eq!(
        refusal(response),
        (403, crate::profile::declared::HUMAN_ONLY.to_owned())
    );
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
}
#[tokio::test]
async fn a_human_only_terminal_session_takes_no_inject_or_child_message() {
    // The parent registers before the registry that declares it person-only is
    // installed (a registration without a Hub start's proof would be refused).
    let f = fixture_with_parent("off", 4, registered_registry(), "fixture-person").await;
    let _guard = crate::profile::declared::install_test_registry(acp_registry_build());
    let control = crate::hub::child_control::ChildControl::new(
        f.core.clone(),
        f.route.program.clone(),
        f._tasks.handle(),
        Arc::new(|_, _| {}),
    );
    for (path, body) in [
        (
            format!("/api/sessions/{}/inject", f.parent.session.0),
            br#"{"text":"hello","press_enter":true}"#.to_vec(),
        ),
        (
            format!("/api/sessions/{}/send-child", f.parent.session.0),
            br#"{"role":"worker","text":"hello"}"#.to_vec(),
        ),
    ] {
        let req = Request {
            method: "POST".into(),
            path: path.clone(),
            body,
            ..Default::default()
        };
        let response = control.handle_authenticated(&req, Timestamp::now());
        assert_eq!(
            refusal(response),
            (403, crate::profile::declared::HUMAN_ONLY.to_owned()),
            "{path}"
        );
    }
}

// ---- Issue #14: API key billing needs a person's spawn confirmation. ----
// Synthetic values only: no key, no key command is run, no provider starts.
const SYNTHETIC_RECIPE: &str = "synthetic-resolver-never-run";
fn save_billing_profile(paths: &RuntimePaths) {
    crate::config::private_io::write_atomic(
        &paths.resource(crate::config::Resource::HeadlessBilling),
        format!(r#"{{"version":1,"profiles":[{{"id":"synthetic","display_name":"Synthetic","provider":"claude","command":"{SYNTHETIC_RECIPE}","max_budget_usd":5.0}}]}}"#).as_bytes(),
    )
    .unwrap();
}
fn api_request(parent: SessionBinding, origin: &str) -> Request {
    child_request(
        parent,
        serde_json::json!({"role":"worker","provider":"claude","same_tree":true,"execution_mode":"headless","billing_mode":"api-key","billing_profile":"synthetic","max_budget_usd":0.5,"origin":origin}),
    )
}
async fn first_pending(f: &Fixture) -> PendingSpawnConfirmation {
    bounded(async {
        loop {
            if let Some(p) = f.core.pending().into_iter().next() {
                break p;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
}
/// A decision sent with only the Hub token (what a conductor's shell has).
fn token_only() -> VerifiedConfirmationRequest {
    VerifiedConfirmationRequest::after_server_authentication(AuthEpoch(0))
}
/// A decision the router verified as coming from the dashboard.
fn from_dashboard() -> VerifiedConfirmationRequest {
    token_only().with_ui_origin(Some(VerifiedUiOrigin::after_server_verification(
        AuthEpoch(0),
    )))
}
fn assert_human_required(error: &SessionError) {
    let SessionError::ChildLaunch { status, code, .. } = error else {
        panic!("expected a refusal that needs a person: {error:?}");
    };
    assert_eq!(
        (*status, code.as_str()),
        (403, "human_confirmation_required")
    );
}
fn approve(revision: Option<&str>, id: SpawnConfirmationId) -> SpawnConfirmationResponse {
    SpawnConfirmationResponse {
        confirmation_id: id,
        approved: true,
        billing_mode: Some("api-key".into()),
        billing_profile: Some("synthetic".into()),
        billing_revision: revision.map(str::to_owned),
        max_budget_usd: Some(0.5),
        ..Default::default()
    }
}

#[tokio::test]
async fn an_autonomous_api_key_spawn_waits_for_a_person_even_with_confirmation_off() {
    let f = fixture("off", 4).await;
    save_billing_profile(&f.paths);
    let route = f.route.clone();
    let req = api_request(f.parent, "");
    let http = tokio::spawn(async move {
        route
            .spawn_authenticated(
                &req,
                None,
                &HttpWaitCancellation::default(),
                Timestamp::now(),
            )
            .await
    });
    let pending = first_pending(&f).await;
    // The conductor's own request never starts a paid run.
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
    let disclosure = f.route.executor.presentation().unwrap().billing;
    assert_eq!(disclosure.profiles.len(), 1);
    assert_eq!(disclosure.revision.len(), 64);
    assert!(!format!("{disclosure:?}").contains(SYNTHETIC_RECIPE));
    // The conductor's shell holds the Hub token and can read the confirmation
    // ID and revision from the socket. Approving with the token alone, even
    // with the current revision, is refused and the confirmation stays.
    let error = f
        .core
        .clone()
        .accept_decision(
            approve(Some(&disclosure.revision), pending.id.clone()),
            token_only(),
            Timestamp::now(),
        )
        .err()
        .unwrap();
    assert_human_required(&error);
    assert_eq!(f.core.pending().len(), 1);
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
    let proof = from_dashboard;
    // An approval that never saw the billing (no revision) is shown again.
    for revision in [None, Some("0".repeat(64))] {
        let error = f
            .core
            .clone()
            .accept_decision(
                approve(revision.as_deref(), pending.id.clone()),
                proof(),
                Timestamp::now(),
            )
            .err()
            .unwrap();
        let SessionError::BillingProfileChanged { disclosure: fresh } = error.clone() else {
            panic!("expected a refreshed disclosure: {error:?}");
        };
        assert!(fresh.contains("spawn_confirmation_requested"));
        assert!(!fresh.contains(SYNTHETIC_RECIPE));
        assert_eq!(f.core.pending().len(), 1);
        assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
    }
    // The person approves what the dialog showed: the launch carries it.
    let decision = f
        .core
        .clone()
        .accept_decision(
            approve(Some(&disclosure.revision), pending.id),
            proof(),
            Timestamp::now(),
        )
        .unwrap();
    let task = tokio::spawn(decision.run(TaskCancellation::default()).unwrap());
    bounded(f.io.entered.acquire()).await.unwrap().forget();
    let spec = f.io.specs.lock().unwrap().last().cloned().unwrap();
    let billing = spec.registration_metadata.headless_billing.clone().unwrap();
    assert!(billing.is_api());
    assert_eq!(billing.profile_id, "synthetic");
    assert_eq!(billing.revision, disclosure.revision);
    assert_eq!(billing.max_budget_usd, Some(0.5));
    assert!(spec.subscription_profile_id.is_empty());
    assert_eq!(spec.execution_mode, "headless");
    f.io.release.add_permits(1);
    assert!(matches!(
        bounded(task).await.unwrap(),
        ConfirmationOutcome::Approved(_)
    ));
    assert_eq!(bounded(http).await.unwrap().status, 200);
}

#[tokio::test]
async fn a_direct_ui_api_key_spawn_also_goes_through_the_dialog() {
    let f = fixture("off", 4).await;
    save_billing_profile(&f.paths);
    let route = f.route.clone();
    let req = api_request(f.parent, "ui");
    let http = tokio::spawn(async move {
        route
            .spawn_authenticated(
                &req,
                Some(VerifiedUiOrigin::after_server_verification(AuthEpoch(0))),
                &HttpWaitCancellation::default(),
                Timestamp::now(),
            )
            .await
    });
    let pending = first_pending(&f).await;
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
    // Refusing ends it; nothing starts.
    let decision = f
        .core
        .clone()
        .accept_decision(
            SpawnConfirmationResponse {
                confirmation_id: pending.id,
                approved: false,
                ..Default::default()
            },
            VerifiedConfirmationRequest::after_server_authentication(AuthEpoch(0)),
            Timestamp::now(),
        )
        .unwrap();
    bounded(decision.run(TaskCancellation::default()).unwrap()).await;
    assert_eq!(bounded(http).await.unwrap().status, 403);
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn the_executor_refuses_api_key_billing_without_a_confirmed_human_decision() {
    let f = fixture("off", 4).await;
    save_billing_profile(&f.paths);
    let body: ChildSpawnRequest = serde_json::from_value(serde_json::json!({"role":"worker","provider":"claude","same_tree":true,"execution_mode":"headless","billing_mode":"api-key","billing_profile":"synthetic","max_budget_usd":0.5})).unwrap();
    let autonomous =
        ResolvedChildSpawn::from_request(body.clone(), None, InternalSpawnGrants::default())
            .unwrap();
    let mut ui = body;
    ui.claimed_origin = "ui".into();
    let ui = ResolvedChildSpawn::from_request(
        ui,
        Some(VerifiedUiOrigin::after_server_verification(AuthEpoch(0))),
        InternalSpawnGrants::default(),
    )
    .unwrap();
    // Even a resolved, current billing selection does not stand in for the
    // person's approval of this confirmation.
    let mut resolved = autonomous.clone();
    let selection = crate::config::headless_billing::validate_selection(
        "claude",
        "headless",
        "api-key",
        "synthetic",
        Some(0.5),
        "",
    )
    .unwrap();
    let resolved_billing = crate::config::headless_billing::resolve(&f.paths, selection).unwrap();
    resolved.set_billing(resolved_billing.clone());
    // A confirmation approved with the Hub token alone (as a plan login, the
    // only thing it may approve) that later carries API key billing is still
    // not a dashboard decision: the launch itself refuses it as well.
    let plan: ChildSpawnRequest = serde_json::from_value(serde_json::json!({"role":"worker","provider":"claude","same_tree":true,"execution_mode":"headless"})).unwrap();
    let mut token_approved =
        ResolvedChildSpawn::from_request(plan, None, InternalSpawnGrants::default())
            .unwrap()
            .approve(
                &SpawnConfirmationResponse {
                    confirmation_id: SpawnConfirmationId("sc-synthetic".into()),
                    approved: true,
                    ..Default::default()
                },
                token_only(),
            )
            .unwrap();
    token_approved.request_mut().billing_mode = "api-key".into();
    token_approved.request_mut().billing_profile = "synthetic".into();
    token_approved.request_mut().max_budget_usd = Some(0.5);
    token_approved.set_billing(resolved_billing);
    for body in [autonomous, ui, resolved, token_approved] {
        let result = bounded(f.route.executor.spawn(
            ConfirmedChildRequest {
                original_body: body.clone(),
                parent: f.parent,
                requested_provider: "claude".into(),
                body,
                admission: AdmissionId::default(),
            },
            TaskCancellation::default(),
        ))
        .await;
        let Err(SessionError::ChildLaunch { status, code, .. }) = result else {
            panic!("API key billing must be refused");
        };
        assert_eq!(
            (status, code.as_str()),
            (403, "human_confirmation_required")
        );
    }
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn api_key_billing_for_a_provider_without_support_is_refused_before_any_dialog() {
    let f = fixture("on", 4).await;
    save_billing_profile(&f.paths);
    for provider in ["codex", "copilot", "grok", "command-code"] {
        let req = child_request(
            f.parent,
            serde_json::json!({"role":"worker","provider":provider,"same_tree":true,"execution_mode":"headless","billing_mode":"api-key","billing_profile":"synthetic","max_budget_usd":0.5}),
        );
        let route = &f.route;
        // The caller gets the answer at once: no dialog waits for a person.
        let response = bounded(route.spawn_authenticated(
            &req,
            None,
            &HttpWaitCancellation::default(),
            Timestamp::now(),
        ))
        .await;
        assert_eq!(response.status, 400, "{provider}");
        assert!(f.core.pending().is_empty(), "{provider}");
    }
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_plan_login_confirmation_cannot_be_raised_to_api_key_billing_with_the_token_alone() {
    let f = fixture("on", 4).await;
    save_billing_profile(&f.paths);
    let route = f.route.clone();
    let req = child_request(
        f.parent,
        serde_json::json!({"role":"worker","provider":"claude","same_tree":true,"execution_mode":"headless"}),
    );
    let http = tokio::spawn(async move {
        route
            .spawn_authenticated(
                &req,
                None,
                &HttpWaitCancellation::default(),
                Timestamp::now(),
            )
            .await
    });
    let pending = first_pending(&f).await;
    let revision = f.route.executor.presentation().unwrap().billing.revision;
    // The conductor answers its own plan login confirmation and raises it to
    // API key billing: refused, still pending, nothing started.
    let error = f
        .core
        .clone()
        .accept_decision(
            approve(Some(&revision), pending.id.clone()),
            token_only(),
            Timestamp::now(),
        )
        .err()
        .unwrap();
    assert_human_required(&error);
    assert_eq!(f.core.pending().len(), 1);
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
    // Even from the dashboard, API key billing never starts without a budget
    // above 0, nor with one above the limit the person wrote in the profile
    // (5.0 here): the spend stays within what the person set.
    for budget in [
        None,
        Some(0.0),
        Some(-1.0),
        Some(f64::INFINITY),
        Some(5.01),
        Some(1e12),
    ] {
        let mut unbounded = approve(Some(&revision), pending.id.clone());
        unbounded.max_budget_usd = budget;
        let error = f
            .core
            .clone()
            .accept_decision(unbounded, from_dashboard(), Timestamp::now())
            .err()
            .unwrap_or_else(|| panic!("{budget:?} must be refused"));
        assert!(
            matches!(error, SessionError::InvalidRequest(_)),
            "{budget:?}: {error:?}"
        );
        assert_eq!(f.core.pending().len(), 1);
        assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
    }
    // A person picking API key billing in the dashboard launches with it.
    let decision = f
        .core
        .clone()
        .accept_decision(
            approve(Some(&revision), pending.id),
            from_dashboard(),
            Timestamp::now(),
        )
        .unwrap();
    let task = tokio::spawn(decision.run(TaskCancellation::default()).unwrap());
    bounded(f.io.entered.acquire()).await.unwrap().forget();
    let spec = f.io.specs.lock().unwrap().last().cloned().unwrap();
    let billing = spec.registration_metadata.headless_billing.clone().unwrap();
    assert!(billing.is_api());
    assert_eq!(billing.revision, revision);
    f.io.release.add_permits(1);
    assert!(matches!(
        bounded(task).await.unwrap(),
        ConfirmationOutcome::Approved(_)
    ));
    assert_eq!(bounded(http).await.unwrap().status, 200);
}
#[tokio::test]
async fn a_folder_reached_through_a_link_inside_a_credential_folder_is_refused() {
    let f = fixture("on", 4).await;
    let home = f.paths.root().join("home");
    let keys = f.paths.root().join("elsewhere").join("keys");
    std::fs::create_dir_all(home.join(".claude")).unwrap();
    std::fs::create_dir_all(&keys).unwrap();
    // `~/.claude/.ssh` is a junction to a key folder somewhere else.
    link_dir(&home.join(".claude").join("linked-keys"), &keys);
    let response = bounded(spawn_in_background(&f, f.parent, &keys))
        .await
        .unwrap();
    assert_eq!(response.status, 403);
    assert!(f.core.pending().is_empty());
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
}
#[tokio::test]
async fn a_folder_that_contains_a_credential_folder_is_refused() {
    let f = fixture("on", 4).await;
    let home = f.paths.root().join("home");
    let roaming = home.join("AppData").join("Roaming");
    std::fs::create_dir_all(roaming.join("GitHub CLI")).unwrap();
    for target in [roaming.clone(), roaming.join("GitHub CLI")] {
        let response = bounded(spawn_in_background(&f, f.parent, &target))
            .await
            .unwrap();
        assert_eq!(response.status, 403, "{}", target.display());
    }
    assert!(f.core.pending().is_empty());
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
}
