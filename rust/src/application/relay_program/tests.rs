use super::*;
use crate::{
    application::{
        orchestration_program::OrchestrationDependencies, session_workers::SessionWorkers,
    },
    config::{Config, OrchestrationConfig},
    files::FilesService,
    hub::task_owner::HubTaskOwner,
    orchestration::child_launch::ChildPreparer,
    profile::registry::{Registry, default_adapters, embedded_definitions},
    proto::provider::Layers,
    terminal::session::confirmations::{ConfirmationExecutor, ConfirmationPresentation},
    terminal::{
        events::CoreEventBus,
        journal::{JournalOptions, SessionJournal},
        session::EngineOptions,
    },
};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

#[tokio::test]
async fn relay_start_id_is_exclusive_while_preparation_is_pending() {
    let f = fixture(4).await;
    let id = format!("r{}-synthetic-same-timestamp", f.parent.session.0);
    let first = f.program.claim_start_id(&id).expect("first claim succeeds");
    assert!(f.program.owns(&id));
    assert!(matches!(
        f.program.claim_start_id(&id),
        Err(RelayError { code, .. }) if code == "relay_identity_collision"
    ));
    drop(first);
    assert!(!f.program.owns(&id));
    assert!(f.program.claim_start_id(&id).is_ok());

    let first_parent = f.program.claim_start_parent(f.parent.session).unwrap();
    assert!(matches!(
        f.program
            .claim_start_parent(f.parent.session)
            .err()
            .map(|error| error.code),
        Some(code) if code == "relay_startup_in_progress"
    ));
    drop(first_parent);
    assert!(f.program.claim_start_parent(f.parent.session).is_ok());
}

async fn cleanup_terminal_worktree(f: &Fixture, path: &Path) -> RelayError {
    let mut file = persisted(f, "cleanup-target", "2026-10-05T00:00:00Z", 0, "");
    file.mode = "worktree".into();
    file.state = "stopped".into();
    file.reason = "timeout".into();
    file.worktree_path = path.to_string_lossy().into_owned();
    let mut run = Run::new(file, Timestamp::now());
    run.parent_attached = true;
    f.program.publish_meta(&run);
    lock(&f.program.state)
        .runs
        .insert("cleanup-target".into(), Arc::new(AsyncMutex::new(run)));
    f.program
        .cleanup_relay(
            f.parent.session,
            "cleanup-target",
            Timestamp::now(),
            TaskCancellation::default(),
        )
        .await
        .err()
        .expect("the fixture has no Git executable")
}

#[tokio::test]
async fn cleanup_missing_worktree_token_parent_and_root_reach_git_cleanup() {
    for missing in ["worktree", "token-parent", "root"] {
        let f = fixture(4).await;
        let cfg = f.config.snapshot().unwrap().config.orchestration;
        let root = RelayGit::root(f.paths.root(), &cfg);
        let token = root.join("synthetic-token");
        let path = token.join("relay");
        match missing {
            "worktree" => std::fs::create_dir_all(&token).unwrap(),
            "token-parent" => std::fs::create_dir_all(&root).unwrap(),
            "root" => {}
            _ => unreachable!(),
        }
        assert!(!path.exists());
        let error = cleanup_terminal_worktree(&f, &path).await;
        // The real lifecycle caller must reach RelayGit cleanup/prune, rather
        // than treating disappearance as an already-completed cleanup.
        assert_eq!(error.code, "relay_cleanup_error", "{missing}: {error:?}");
        let (saved, warnings) = f.program.store.load().unwrap();
        assert!(warnings.is_empty());
        let saved = saved
            .iter()
            .find(|file| file.orchestration_id == "cleanup-target")
            .unwrap();
        assert_eq!(Path::new(&saved.worktree_path), path);
    }
}

#[tokio::test]
async fn cleanup_recovers_child_label_from_trusted_orchestration_metadata() {
    let f = fixture(4).await;
    let initial = start(&f, "cleanup-metadata-fallback", false, false).await;
    let child = LiveSessionId(initial.implementation_session_id);
    let before = f.core.details(child).expect("registered relay child");
    assert_eq!(before.snapshot.orchestration_id.0, initial.orchestration_id);
    assert!(ROLES.contains(&before.snapshot.role.as_str()));

    let cfg = f.config.snapshot().unwrap().config.orchestration;
    let tree = RelayGit::root(f.paths.root(), &cfg).join("metadata-fallback/relay");
    std::fs::create_dir_all(&tree).unwrap();
    let handle = lock(&f.program.state).runs[&initial.orchestration_id].clone();
    {
        let mut run = handle.lock().await;
        run.file.mode = "worktree".into();
        run.file.state = "stopped".into();
        run.file.reason = "timeout".into();
        run.file.worktree_path = tree.to_string_lossy().into_owned();
        for role in ROLES {
            run.file.set_child(role, 0, String::new(), 0);
        }
    }

    let error = f
        .program
        .cleanup_relay(
            f.parent.session,
            &initial.orchestration_id,
            Timestamp::now(),
            TaskCancellation::default(),
        )
        .await
        .err()
        .expect("cleanup reaches the fixture's missing Git executable");
    assert_eq!(error.code, "relay_cleanup_error", "{error:?}");
    assert!(
        f.core.details(child).is_none(),
        "the unsaved child checkpoint must be recovered and dismissed before worktree cleanup"
    );
}

#[tokio::test]
async fn cleanup_existing_file_and_outside_missing_target_are_rejected() {
    for outside in [false, true] {
        let f = fixture(4).await;
        let cfg = f.config.snapshot().unwrap().config.orchestration;
        let root = RelayGit::root(f.paths.root(), &cfg);
        std::fs::create_dir_all(&root).unwrap();
        let path = if outside {
            f.paths.root().join("outside-missing-relay")
        } else {
            root.join("regular-file")
        };
        if !outside {
            std::fs::write(&path, b"retain regular file").unwrap();
        }
        let error = cleanup_terminal_worktree(&f, &path).await;
        assert_eq!(error.code, "bad_request", "{error:?}");
        if outside {
            assert!(!path.exists());
        } else {
            assert_eq!(std::fs::read(&path).unwrap(), b"retain regular file");
        }
        assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn cleanup_final_symlink_and_dangling_link_are_not_missing_worktrees() {
    for dangling in [false, true] {
        let f = fixture(4).await;
        let cfg = f.config.snapshot().unwrap().config.orchestration;
        let root = RelayGit::root(f.paths.root(), &cfg);
        std::fs::create_dir_all(&root).unwrap();
        // Even a final link to an otherwise allowed directory must not be
        // passed to Git cleanup as a directory or a missing registration.
        let target = root.join("retained-target");
        if !dangling {
            std::fs::create_dir(&target).unwrap();
            std::fs::write(target.join("sentinel"), b"retain linked directory").unwrap();
        }
        let path = root.join("linked-relay");
        std::os::unix::fs::symlink(&target, &path).unwrap();
        let error = cleanup_terminal_worktree(&f, &path).await;
        assert_eq!(error.code, "bad_request", "{error:?}");
        assert!(
            std::fs::symlink_metadata(&path)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        if !dangling {
            assert_eq!(
                std::fs::read(target.join("sentinel")).unwrap(),
                b"retain linked directory"
            );
        }
    }
}

#[tokio::test]
async fn worktree_adoption_keeps_legacy_repository_for_validation_and_cleanup() {
    let f = fixture(8).await;
    let origin = f.paths.root().join("original-repository");
    std::fs::create_dir(&origin).unwrap();
    let cfg = f.config.snapshot().unwrap().config.orchestration;
    let tree = RelayGit::root(&origin, &cfg).join("adopted/relay");
    std::fs::create_dir_all(&tree).unwrap();
    let sentinel = tree.join("retained-work.txt");
    std::fs::write(&sentinel, b"original repository work").unwrap();
    let mut file = persisted(&f, "adopted-root", "2026-10-04T00:00:00Z", 0, "");
    file.mode = "worktree".into();
    file.state = "stopped".into();
    file.reason = "timeout".into();
    file.parent_session_id = 88;
    file.parent_cwd = origin.to_string_lossy().into_owned();
    file.worktree_path = tree.to_string_lossy().into_owned();
    file.branch = "synthetic-original-branch".into();
    // Legacy on-disk records fall back to their parent cwd before adoption.
    assert!(file.worktree_origin_cwd.is_empty());
    assert_eq!(Path::new(file.repository_cwd()), origin);
    let mut run = Run::new(file, Timestamp::now());
    let adopter = f.core.details(f.parent.session).unwrap();
    assert_ne!(adopter.snapshot.cwd, run.file.parent_cwd);
    RelayProgram::adopt_parent_context(&mut run, &adopter);
    assert_eq!(run.file.parent_cwd, adopter.snapshot.cwd);
    assert_eq!(Path::new(run.file.repository_cwd()), origin);
    let relative_cfg = OrchestrationConfig {
        worktree_dir_root: ".synthetic-worktrees".into(),
        ..cfg.clone()
    };
    let relative_tree = RelayGit::root(&origin, &relative_cfg).join("adopted/relay");
    std::fs::create_dir_all(&relative_tree).unwrap();
    f.program
        .git
        .validate_cleanup(
            Path::new(run.file.repository_cwd()),
            &relative_tree,
            &relative_cfg,
        )
        .unwrap();
    assert!(
        f.program
            .git
            .validate_cleanup(
                Path::new(&run.file.parent_cwd),
                &relative_tree,
                &relative_cfg
            )
            .is_err()
    );
    // Use the real lifecycle cleanup route. The fixture deliberately has no
    // Git executable, so reaching cleanup_error proves its root validation
    // accepted the original repository rather than the adopter's new cwd.
    let id = run.file.orchestration_id.clone();
    f.program.publish_meta(&run);
    lock(&f.program.state)
        .runs
        .insert(id.clone(), Arc::new(AsyncMutex::new(run)));
    let error = f
        .program
        .cleanup_relay(
            f.parent.session,
            &id,
            Timestamp::now(),
            TaskCancellation::default(),
        )
        .await
        .err()
        .unwrap();
    assert_eq!(error.code, "relay_cleanup_error");
    assert_eq!(
        std::fs::read(&sentinel).unwrap(),
        b"original repository work"
    );
    let (saved, warnings) = f.program.store.load().unwrap();
    assert!(warnings.is_empty());
    let saved = saved
        .iter()
        .find(|file| file.orchestration_id == id)
        .unwrap();
    assert_eq!(Path::new(saved.repository_cwd()), origin);
    assert_eq!(saved.parent_cwd, adopter.snapshot.cwd);
}

#[tokio::test]
async fn failed_reattach_binding_preserves_parent_and_child_run_identity_and_timers() {
    let f = fixture(8).await;
    for parent_match in [true, false] {
        let binding = if parent_match {
            f.parent
        } else {
            cold_registration(&f, "restored-worker", "2026-10-05T01:00:00Z").await
        };
        let mut details = f.core.details(binding.session).unwrap();
        let mut file = persisted(
            &f,
            "transactional-reidentify",
            "old-parent",
            88,
            "restored-worker",
        );
        file.parent_session_id = 77;
        if parent_match {
            file.parent_started_at = details.snapshot.started_at.clone();
            file.parent_cwd = details.snapshot.cwd.clone();
            file.parent_provider = details.snapshot.provider.clone();
        }
        let mut run = Run::new(file, Timestamp::now());
        run.parent_attached = false;
        run.reconnected.insert(REVIEW.into());
        let timer_at = Timestamp::now();
        run.timers.insert(
            88,
            relay::ChildTimer {
                assigned_at: Some(timer_at),
                exit_handled: true,
                ..Default::default()
            },
        );
        let before = serde_json::to_value(&run.file).unwrap();
        let before_reconnected = run.reconnected.clone();
        // Keep the real, connected snapshot but supply a stale wrapper binding:
        // apply_relay_binding must reject it without consuming restore identity.
        details.binding.wrapper = WrapperConnectionId(u64::MAX);
        let error = f
            .program
            .reidentify_one(&mut run, &details, Timestamp::now())
            .await
            .err()
            .unwrap();
        assert!(error.detail.contains("StaleBinding"));
        assert_eq!(serde_json::to_value(&run.file).unwrap(), before);
        assert!(!run.parent_attached);
        assert_eq!(run.reconnected, before_reconnected);
        assert_eq!(run.timers.len(), 1);
        assert_eq!(run.timers[&88].assigned_at, Some(timer_at));
        assert!(run.timers[&88].exit_handled);
        assert!(!run.timers.contains_key(&binding.session.0));
    }
}

#[derive(Default)]
struct Io {
    engine: Mutex<Weak<SessionEngine>>,
    /// Holds the empty batch a finished decision applies this long, widening the window
    /// between a decision finishing and its slot being given back.
    closed_delay_ms: AtomicU64,
    starts: AtomicU64,
    fail: AtomicBool,
    block: AtomicBool,
    block_effects: AtomicBool,
    effect_entered: tokio::sync::Notify,
    effect_release: tokio::sync::Notify,
    entered: tokio::sync::Notify,
    release: tokio::sync::Notify,
    specs: Mutex<Vec<WrappedSpawnSpec>>,
    sent: Mutex<Vec<(LiveSessionId, Vec<u8>)>>,
    effects: Mutex<Vec<CoreEffect>>,
    completion_check: Mutex<Option<Box<CompletionCheck>>>,
}
type CompletionCheck = dyn Fn(&CoreEvent) + Send + Sync;
impl WrapperTransport for Io {
    fn send<'a>(
        &'a self,
        binding: SessionBinding,
        message: proto::Message,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async move {
            lock(&self.sent).push((binding.session, message.data));
            Ok(())
        })
    }
    // Same boundary as the Hub socket: the guard runs right before dispatch.
    fn send_guarded<'a>(
        &'a self,
        binding: SessionBinding,
        message: proto::Message,
        guard: InputSendGuard<'a>,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async move {
            let mut dispatch = || {
                lock(&self.sent).push((binding.session, message.data.clone()));
                Ok(())
            };
            guard(&mut dispatch)
        })
    }
}
impl CoreEffectSink for Io {
    fn apply<'a>(&'a self, effects: CoreEffects) -> CoreFuture<'a, Result<(), CoreEffectFailure>> {
        Box::pin(async move {
            let delay = self.closed_delay_ms.load(Ordering::SeqCst);
            // The "closed" notice of a decision routes to no connected dashboard, so it
            // arrives here as an empty batch: that is the moment to hold back.
            if delay > 0 && effects.0.is_empty() {
                tokio::time::sleep(Duration::from_millis(delay)).await;
            }
            if self.block_effects.load(Ordering::SeqCst)
                && effects
                    .0
                    .iter()
                    .any(|effect| matches!(effect, CoreEffect::CancelSession { .. }))
            {
                self.effect_entered.notify_one();
                self.effect_release.notified().await;
            }
            for effect in &effects.0 {
                if let CoreEffect::Notify(event) = effect
                    && let Some(check) = lock(&self.completion_check).as_ref()
                {
                    check(event);
                }
            }
            lock(&self.effects).extend(effects.0);
            Ok(())
        })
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
            lock(&self.specs).push(spec.clone());
            if self.fail.load(Ordering::SeqCst) {
                return SpawnWaitOutcome::Failed("synthetic launch failure".into());
            }
            if self.block.load(Ordering::SeqCst) {
                self.entered.notify_one();
                let token = spec.cancellation.token();
                tokio::select! { _=self.release.notified()=>{}, _=token.cancelled()=>return SpawnWaitOutcome::Failed("synthetic spawn canceled".into()) }
            }
            let id = self.starts.fetch_add(1, Ordering::SeqCst) + 100;
            let core = lock(&self.engine).upgrade().unwrap();
            match core
                .register(
                    RegisterRequest {
                        message: proto::Message {
                            provider: spec.provider,
                            model: spec.model,
                            execution_mode: spec.execution_mode,
                            cwd: spec.cwd.to_string_lossy().into_owned(),
                            label: spec.label,
                            pid: id as i64,
                            cols: 100,
                            rows: 30,
                            ..Default::default()
                        },
                        spawn_proof: spec
                            .registration_proof
                            .map(|p| p.as_header_value().to_owned()),
                    },
                    WrapperConnectionId(id),
                    Timestamp::now(),
                )
                .await
            {
                Ok(registration) => SpawnWaitOutcome::Registered(registration.binding),
                Err(error) => SpawnWaitOutcome::Failed(format!("{error:?}")),
            }
        })
    }
}
#[derive(Default)]
struct BoundExecutor(std::sync::OnceLock<Arc<dyn ConfirmationExecutor>>);
impl ConfirmationExecutor for BoundExecutor {
    fn presentation(&self) -> Result<ConfirmationPresentation, SessionError> {
        self.0.get().unwrap().presentation()
    }
    fn child_folder(
        &self,
        parent: &SessionSnapshot,
        requested: &str,
    ) -> Result<Option<crate::orchestration::child_launch::ChildFolder>, SessionError> {
        self.0.get().unwrap().child_folder(parent, requested)
    }
    fn spawn<'a>(
        &'a self,
        r: ConfirmedChildRequest,
        c: TaskCancellation,
    ) -> CoreFuture<'a, Result<ChildSpawnResult, SessionError>> {
        self.0.get().unwrap().spawn(r, c)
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
    program: Arc<RelayProgram>,
    _orchestration: Arc<OrchestrationProgram>,
    io: Arc<Io>,
    parent: SessionBinding,
    config: Arc<ConfigStore>,
    paths: RuntimePaths,
    // Last: fields drop in this order, and on Windows the folder cannot be
    // removed while a field above still holds a file inside it.
    _root: tempfile::TempDir,
}
async fn fixture(limit: i64) -> Fixture {
    fixture_with(limit, Vec::new()).await
}
async fn fixture_with(
    limit: i64,
    user_definitions: Vec<crate::proto::provider::Definition>,
) -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let runtime = root.path().join("trial");
    std::fs::create_dir(&runtime).unwrap();
    let paths = RuntimePaths::trial(&runtime, 49668, &root.path().join("installed")).unwrap();
    let mut cfg = Config::default();
    cfg.orchestration.max_children_per_parent = limit;
    cfg.orchestration.max_total_sessions = limit + 1;
    cfg.orchestration.child_timeout_seconds = 0;
    cfg.orchestration.idle_done_threshold_sec = 0;
    cfg.orchestration.child_startup_fail = Some(false);
    let config = Arc::new(ConfigStore::new(paths.clone(), cfg).unwrap());
    let tasks = HubTaskOwner::new(tokio::runtime::Handle::current());
    let io = Arc::new(Io::default());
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
            JournalOptions {
                session_enabled: false,
                max_bytes: 0,
            },
        )),
        io.clone(),
        effects.clone(),
        io.clone(),
        CoreEventBus::new(64).unwrap(),
    ));
    *lock(&io.engine) = Arc::downgrade(&core);
    let parent = core
        .register(
            RegisterRequest {
                message: proto::Message {
                    provider: "codex".into(),
                    model: "synthetic".into(),
                    cwd: runtime.to_string_lossy().into_owned(),
                    started_at: "2026-10-05T00:00:00Z".into(),
                    pid: 7,
                    cols: 100,
                    rows: 30,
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
        Arc::new(FilesService::new(runtime.clone(), paths.clone())),
        tasks.handle(),
        Arc::new(|_, _| {}),
    );
    workers
        .bind(Arc::downgrade(&core), Arc::downgrade(&effects))
        .unwrap();
    let registry = Registry::build(
        Layers {
            embedded: Some(embedded_definitions().unwrap()),
            user: (!user_definitions.is_empty()).then_some(user_definitions),
            ..Default::default()
        },
        &default_adapters(),
    );
    let orchestration = OrchestrationProgram::new(OrchestrationDependencies {
        core: Arc::downgrade(&core),
        effects: Arc::downgrade(&effects),
        config: config.clone(),
        paths: paths.clone(),
        registry: Arc::new(move || Ok(registry.clone())),
        environment: vec!["PATH=".into()],
        hub_cwd: runtime.clone(),
        workers,
        tasks: tasks.handle(),
        warning: Arc::new(|_, _| {}),
    })
    .unwrap();
    // Git intentionally cannot run. same-tree supports a non-Git cwd, and these
    // tests exercise only synthetic registration, files and state transitions.
    let git = WorktreeGit::new(runtime.join("missing-synthetic-git"), BTreeMap::new());
    let executor = Arc::new(ChildLaunchExecutor::new(
        Arc::downgrade(&core),
        config.clone(),
        ChildPreparer::new(
            &paths,
            runtime.clone(),
            Some(runtime.join("users").join("home")),
            git.clone(),
        )
        .unwrap()
        .with_board_store(orchestration.board_store()),
        orchestration.clone(),
    ));
    assert!(bound.0.set(executor.clone()).is_ok());
    let program = RelayProgram::new(RelayDependencies {
        core: Arc::downgrade(&core),
        effects: Arc::downgrade(&effects),
        config: config.clone(),
        paths: paths.clone(),
        orchestration: orchestration.clone(),
        executor,
        git,
        hub_cwd: runtime,
        tasks: tasks.handle(),
        warning: Arc::new(|_, _| {}),
    })
    .unwrap();
    Fixture {
        _root: root,
        _tasks: tasks,
        core,
        program,
        _orchestration: orchestration,
        io,
        parent,
        config,
        paths,
    }
}
fn request(f: &Fixture, name: &str, strong: bool, headless: bool) -> RelayStartRequest {
    let plan = f.paths.root().join(format!("{name}.md"));
    std::fs::write(&plan, "# Synthetic plan\nC1\nC2\n").unwrap();
    let mut roles = BTreeMap::new();
    for role in [IMPLEMENTATION, REVIEW] {
        roles.insert(
            role.into(),
            Some(Role {
                provider: if headless { "claude" } else { "codex" }.into(),
                model: "synthetic".into(),
                execution_mode: if headless { "headless" } else { "interactive" }.into(),
                ..Default::default()
            }),
        );
    }
    if strong {
        roles.insert(STRONG.into(), roles[IMPLEMENTATION].clone());
    }
    RelayStartRequest {
        plan_path: plan.to_string_lossy().into_owned(),
        mode: "same-tree".into(),
        roles,
        acknowledge_child_full_bypass: true,
        ..Default::default()
    }
}
async fn start(f: &Fixture, name: &str, strong: bool, headless: bool) -> proto::RelayStatus {
    f.program
        .start_relay(
            f.parent.session,
            request(f, name, strong, headless),
            Timestamp::now(),
            TaskCancellation::default(),
        )
        .await
        .unwrap()
        .0
}
fn progress(f: &Fixture, status: &proto::RelayStatus, child: i64, text: &str) {
    let path = f.program.boards.path(&status.orchestration_id);
    std::fs::write(
        path.parent().unwrap().join(format!("child-{child}.md")),
        text,
    )
    .unwrap();
}
async fn advance(f: &Fixture, status: &proto::RelayStatus, child: i64, text: &str) {
    progress(f, status, child, text);
    f.program
        .child_progress(
            &status.orchestration_id,
            LiveSessionId(child),
            text,
            Timestamp::now(),
            TaskCancellation::default(),
        )
        .await
        .unwrap();
}
fn status(f: &Fixture, id: &str) -> proto::RelayStatus {
    f.program
        .list(f.parent.session)
        .unwrap()
        .into_iter()
        .find(|i| i.relay.orchestration_id == id)
        .unwrap()
        .relay
}
#[tokio::test]
async fn prior_launch_with_same_parent_number_cannot_be_listed_or_stopped() {
    let f = fixture(6).await;
    let initial = start(&f, "bound", false, false).await;
    {
        let mut state = lock(&f.program.state);
        let meta = state.meta.get_mut(&initial.orchestration_id).unwrap();
        meta.parent_identity.0 = "2000-01-01T00:00:00Z".into();
    }
    assert!(f.program.list(f.parent).unwrap().is_empty());
    assert!(
        f.program
            .resolve(f.parent, &initial.orchestration_id, false)
            .is_err()
    );
    assert!(f.program.resolve(f.parent, "", false).is_err());
}

#[tokio::test]
async fn relay_runs_final_implementation_review_completion_and_persists() {
    let f = fixture(6).await;
    let initial = start(&f, "one", false, false).await;
    assert_eq!(initial.state, "implementing");
    assert!(initial.implementation_session_id > 0);
    assert_eq!(initial.review_session_id, 0);
    advance(
        &f,
        &initial,
        initial.implementation_session_id,
        "## DONE implementation final=true\n",
    )
    .await;
    let reviewing = status(&f, &initial.orchestration_id);
    assert_eq!(reviewing.state, "reviewing");
    assert_eq!(reviewing.round, 1);
    advance(
        &f,
        &reviewing,
        reviewing.review_session_id,
        "verdict: pass\n## DONE review\n",
    )
    .await;
    let done = status(&f, &initial.orchestration_id);
    assert_eq!(done.state, "completed");
    assert_eq!(done.completed_cs, 1);
    let (files, warnings) = f.program.store.load().unwrap();
    assert!(warnings.is_empty());
    assert_eq!(files[0].state, "completed");
    assert!(files[0].events.iter().any(|e| e.kind == "completed"));
    assert!(lock(&f.io.effects).iter().any(|effect| matches!(effect, CoreEffect::Notify(CoreEvent::Completed{summary,..}) if summary.kind=="relay")));
    assert!(
        !lock(&f.io.effects)
            .iter()
            .any(|effect| matches!(effect, CoreEffect::Notify(CoreEvent::GitTurnCapture { .. })))
    );
    assert_eq!(
        f.core
            .details(f.parent.session)
            .unwrap()
            .snapshot
            .relays
            .len(),
        1
    );
}
#[tokio::test]
async fn second_relay_does_not_steal_first_board_or_orphan_its_reviewer() {
    let f = fixture(8).await;
    let first = start(&f, "first", false, false).await;
    let second = start(&f, "second", false, false).await;
    assert_ne!(first.orchestration_id, second.orchestration_id);
    advance(
        &f,
        &first,
        first.implementation_session_id,
        "## DONE implementation\n",
    )
    .await;
    let first = status(&f, &first.orchestration_id);
    assert_eq!(first.state, "reviewing");
    let reviewer = f
        .core
        .details(LiveSessionId(first.review_session_id))
        .unwrap();
    assert_eq!(reviewer.snapshot.orchestration_id.0, first.orchestration_id);
    assert_eq!(
        f.core
            .details(f.parent.session)
            .unwrap()
            .snapshot
            .orchestration_id
            .0,
        second.orchestration_id
    );
    let error = f
        .program
        .stop_relay(f.parent.session, "", Timestamp::now())
        .await
        .err()
        .unwrap();
    assert_eq!(error.code, "relay_ambiguous");
}
#[tokio::test]
async fn reserved_review_slot_cannot_be_consumed_by_optional_strong() {
    let f = fixture(2).await;
    let initial = start(&f, "hint", true, false).await;
    advance(
        &f,
        &initial,
        initial.implementation_session_id,
        "## DONE implementation escalate=true\n",
    )
    .await;
    let current = status(&f, &initial.orchestration_id);
    assert_eq!(current.state, "implementing");
    assert_eq!(current.strong_session_id, 0);
    assert_eq!(current.active_implementer, IMPLEMENTATION);
    advance(
        &f,
        &initial,
        initial.implementation_session_id,
        "## DONE implementation escalate=true\n## DONE implementation final=true\n",
    )
    .await;
    let reviewing = status(&f, &initial.orchestration_id);
    assert_eq!(reviewing.state, "reviewing");
    assert!(reviewing.review_session_id > 0);
}
#[tokio::test]
async fn findings_fix_rounds_stop_without_reusing_stale_done() {
    let f = fixture(5).await;
    let mut req = request(&f, "fix", false, false);
    req.max_rounds = 2;
    let initial = f
        .program
        .start_relay(
            f.parent.session,
            req,
            Timestamp::now(),
            TaskCancellation::default(),
        )
        .await
        .unwrap()
        .0;
    advance(
        &f,
        &initial,
        initial.implementation_session_id,
        "## DONE implementation\n",
    )
    .await;
    let mut current = status(&f, &initial.orchestration_id);
    std::fs::write(&current.review_path, "must fix").unwrap();
    advance(
        &f,
        &current,
        current.review_session_id,
        "verdict: findings must=1\n## DONE review\n",
    )
    .await;
    current = status(&f, &initial.orchestration_id);
    assert_eq!(current.state, "fixing");
    advance(
        &f,
        &initial,
        initial.implementation_session_id,
        "## DONE implementation\n",
    )
    .await;
    assert_eq!(status(&f, &initial.orchestration_id).state, "fixing");
    advance(
        &f,
        &initial,
        initial.implementation_session_id,
        "## DONE implementation\n## DONE implementation\n",
    )
    .await;
    current = status(&f, &initial.orchestration_id);
    assert_eq!(current.round, 2);
    std::fs::write(&current.review_path, "still must fix").unwrap();
    advance(
        &f,
        &current,
        current.review_session_id,
        "verdict: findings must=1\n## DONE review\nverdict: findings must=1\n## DONE review\n",
    )
    .await;
    current = status(&f, &initial.orchestration_id);
    assert_eq!(current.state, "stopped");
    assert_eq!(current.reason, "max_rounds");
}
#[tokio::test]
async fn source_verdict_failure_classes_are_retained() {
    for (name, body, expected) in [
        ("missing", "## DONE review\n", "verdict_missing"),
        (
            "file",
            "verdict: findings must=1\n## DONE review\n",
            "review_file_missing",
        ),
        (
            "blocked",
            "verdict: blocked reason=needs account\n## DONE review\n",
            "blocked: needs account",
        ),
    ] {
        let f = fixture(4).await;
        let initial = start(&f, name, false, false).await;
        advance(
            &f,
            &initial,
            initial.implementation_session_id,
            "## DONE implementation\n",
        )
        .await;
        let current = status(&f, &initial.orchestration_id);
        advance(&f, &current, current.review_session_id, body).await;
        assert_eq!(status(&f, &initial.orchestration_id).reason, expected);
    }
}
#[tokio::test]
async fn start_failure_persists_stopped_run_and_releases_two_slot_reservation() {
    let f = fixture(2).await;
    f.io.fail.store(true, Ordering::SeqCst);
    let error = f
        .program
        .start_relay(
            f.parent.session,
            request(&f, "failed", false, false),
            Timestamp::now(),
            TaskCancellation::default(),
        )
        .await
        .err()
        .unwrap();
    assert_eq!(error.code, "spawn_error");
    assert_eq!(
        f.program.list(f.parent.session).unwrap()[0].relay.reason,
        "spawn_error"
    );
    f.io.fail.store(false, Ordering::SeqCst);
    let next = start(&f, "next", false, false).await;
    assert_eq!(next.state, "implementing");
}
#[tokio::test]
async fn explicit_stop_keeps_children_alive_and_cannot_resume_user_stop() {
    let f = fixture(4).await;
    // These resume a restored relay; confirmations are off so no dashboard is needed.
    tune(&f, |o| o.spawn_confirm_mode = "off".into());
    let initial = start(&f, "stop", false, false).await;
    let stopped = f
        .program
        .stop_relay(
            f.parent.session,
            &initial.orchestration_id,
            Timestamp::now(),
        )
        .await
        .unwrap();
    assert_eq!(stopped.reason, "user_stop");
    assert!(
        f.core
            .details(LiveSessionId(initial.implementation_session_id))
            .unwrap()
            .connected
    );
    assert_eq!(
        f.program
            .stop_relay(
                f.parent.session,
                &initial.orchestration_id,
                Timestamp::now()
            )
            .await
            .err()
            .unwrap()
            .code,
        "relay_not_running"
    );
    assert_eq!(
        f.program
            .resume_relay(
                f.parent.session,
                &initial.orchestration_id,
                Timestamp::now(),
                TaskCancellation::default()
            )
            .await
            .err()
            .unwrap()
            .code,
        "relay_not_resumable"
    );
}
#[tokio::test]
async fn headless_done_waits_for_exit_and_times_out_without_launching_reviewer() {
    let f = fixture(6).await;
    let mut cfg = f.config.snapshot().unwrap();
    cfg.config.orchestration.child_timeout_seconds = 5;
    f.config
        .publish_then_persist_legacy(cfg.revision, cfg.config)
        .unwrap();
    let initial = start(&f, "headless", false, true).await;
    let now = Timestamp::now();
    let text = "## DONE implementation final=true\n";
    progress(&f, &initial, initial.implementation_session_id, text);
    f.program
        .child_progress(
            &initial.orchestration_id,
            LiveSessionId(initial.implementation_session_id),
            text,
            now,
            TaskCancellation::default(),
        )
        .await
        .unwrap();
    assert_eq!(status(&f, &initial.orchestration_id).state, "implementing");
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 1);
    f.program
        .poll(now + Duration::from_secs(6), TaskCancellation::default())
        .await
        .unwrap();
    let done = status(&f, &initial.orchestration_id);
    assert_eq!(done.state, "stopped");
    assert_eq!(done.reason, "timeout");
    assert!(
        f.core
            .details(LiveSessionId(initial.implementation_session_id))
            .unwrap()
            .connected
    );
}
#[tokio::test]
async fn independent_http_branches_preserve_errors_empty_list_and_optional_control_body() {
    let f = fixture(4).await;
    let http = crate::hub::relay_routes::RelayHttp::new(f.program.clone());
    let path = format!("/api/sessions/{}/relay", f.parent.session.0);
    let response = http
        .handle_authenticated(
            &crate::hub::http::Request {
                path: path.clone(),
                method: "GET".into(),
                ..Default::default()
            },
            &HttpWaitCancellation::default(),
            Timestamp::now(),
        )
        .await
        .unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&response.body).unwrap()["relays"],
        serde_json::json!([])
    );
    for (method, suffix, body, status_code, code) in [
        ("DELETE", "relay", "", 405, "method_not_allowed"),
        ("POST", "relay", "{", 400, "bad_request"),
        ("POST", "relay-stop", "", 404, "relay_not_found"),
        ("POST", "relay-resume", "", 404, "relay_not_found"),
        ("POST", "relay-cleanup", "", 400, "bad_request"),
    ] {
        let response = http
            .handle_authenticated(
                &crate::hub::http::Request {
                    path: format!("/api/sessions/{}/{suffix}", f.parent.session.0),
                    method: method.into(),
                    body: body.as_bytes().to_vec(),
                    ..Default::default()
                },
                &HttpWaitCancellation::default(),
                Timestamp::now(),
            )
            .await
            .unwrap();
        assert_eq!(response.status, status_code, "{suffix}");
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&response.body).unwrap()["error"],
            code
        );
    }
}
#[tokio::test]
async fn invalid_plan_permissions_and_roles_never_launch() {
    let f = fixture(4).await;
    let mut body = request(&f, "validate", false, false);
    body.acknowledge_child_full_bypass = false;
    assert_eq!(
        f.program
            .start_relay(
                f.parent.session,
                body,
                Timestamp::now(),
                TaskCancellation::default()
            )
            .await
            .err()
            .unwrap()
            .code,
        "full_bypass_acknowledgment_required"
    );
    let mut body = request(&f, "roles", false, false);
    body.roles.remove(REVIEW);
    assert_eq!(
        f.program
            .start_relay(
                f.parent.session,
                body,
                Timestamp::now(),
                TaskCancellation::default()
            )
            .await
            .err()
            .unwrap()
            .code,
        "relay_roles_missing"
    );
    let mut body = request(&f, "range", false, false);
    body.max_rounds = 10;
    assert_eq!(
        f.program
            .start_relay(
                f.parent.session,
                body,
                Timestamp::now(),
                TaskCancellation::default()
            )
            .await
            .err()
            .unwrap()
            .code,
        "bad_request"
    );
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
}

fn end(f: &Fixture, id: i64, state: &str) {
    let binding = f.core.details(LiveSessionId(id)).unwrap().binding;
    f.core
        .observe_end(
            binding,
            SessionEnd {
                declared_state: state.into(),
                exit_code: if state == "completed" { 0 } else { 1 },
                reason: String::new(),
            },
            Timestamp::now(),
        )
        .unwrap();
    f.core.disconnected(binding, Timestamp::now()).unwrap();
}
#[tokio::test]
async fn headless_nonzero_exit_overrides_early_final_done() {
    let f = fixture(4).await;
    let initial = start(&f, "headless-fail", false, true).await;
    progress(
        &f,
        &initial,
        initial.implementation_session_id,
        "## DONE implementation final=true\n",
    );
    end(&f, initial.implementation_session_id, "error");
    f.program
        .poll(Timestamp::now(), TaskCancellation::default())
        .await
        .unwrap();
    let stopped = status(&f, &initial.orchestration_id);
    assert_eq!(stopped.reason, "child_exited");
    assert_eq!(stopped.review_session_id, 0);
}
#[tokio::test]
async fn headless_each_instruction_gets_new_process_without_spending_retained_card_budget() {
    let f = fixture(2).await;
    let initial = start(&f, "headless-units", false, true).await;
    progress(
        &f,
        &initial,
        initial.implementation_session_id,
        "## DONE implementation\n",
    );
    end(&f, initial.implementation_session_id, "completed");
    f.program
        .poll(Timestamp::now(), TaskCancellation::default())
        .await
        .unwrap();
    let reviewing = status(&f, &initial.orchestration_id);
    assert_eq!(reviewing.state, "reviewing");
    progress(
        &f,
        &reviewing,
        reviewing.review_session_id,
        "verdict: pass\n## DONE review\n",
    );
    end(&f, reviewing.review_session_id, "completed");
    f.program
        .poll(Timestamp::now(), TaskCancellation::default())
        .await
        .unwrap();
    let next = status(&f, &initial.orchestration_id);
    assert_eq!(next.state, "implementing");
    assert_eq!(next.completed_cs, 1);
    assert_ne!(
        next.implementation_session_id,
        initial.implementation_session_id
    );
    assert!(
        lock(&f.io.specs)
            .last()
            .unwrap()
            .initial_prompt
            .contains("no memory of earlier rounds")
    );
    // Late EOF/card disappearance from a completed previous unit cannot stop it.
    f.core
        .dismiss(
            LiveSessionId(initial.implementation_session_id),
            Timestamp::now(),
        )
        .unwrap();
    f.program
        .poll(Timestamp::now(), TaskCancellation::default())
        .await
        .unwrap();
    assert_eq!(status(&f, &initial.orchestration_id).state, "implementing");
}
#[tokio::test]
async fn strong_escalation_resets_round_and_next_c_returns_to_cheap_implementer() {
    let f = fixture(5).await;
    let initial = start(&f, "strong", true, false).await;
    advance(
        &f,
        &initial,
        initial.implementation_session_id,
        "## DONE implementation escalate=true\n",
    )
    .await;
    let strong = status(&f, &initial.orchestration_id);
    assert_eq!(strong.active_implementer, STRONG);
    assert!(strong.strong_session_id > 0);
    assert_eq!(strong.round, 0);
    advance(
        &f,
        &strong,
        strong.strong_session_id,
        "## DONE implementation-strong\n",
    )
    .await;
    let reviewing = status(&f, &initial.orchestration_id);
    assert!(reviewing.review_path.contains("strong-r1"));
    advance(
        &f,
        &reviewing,
        reviewing.review_session_id,
        "verdict: findings should=2\n## DONE review\n",
    )
    .await;
    let next = status(&f, &initial.orchestration_id);
    assert_eq!(next.active_implementer, IMPLEMENTATION);
    assert_eq!(next.completed_cs, 1);
    assert_eq!(next.state, "implementing");
}
async fn cold_registration(f: &Fixture, label: &str, started: &str) -> SessionBinding {
    let cwd = f.paths.root().to_string_lossy().into_owned();
    cold_registration_with_cwd(f, label, started, &cwd).await
}

async fn cold_registration_with_cwd(
    f: &Fixture,
    label: &str,
    started: &str,
    cwd: &str,
) -> SessionBinding {
    let message = proto::Message {
        session_id: 500 + f.core.snapshots().len() as i64,
        provider: "codex".into(),
        cwd: cwd.into(),
        label: label.into(),
        started_at: started.into(),
        pid: 800 + f.core.snapshots().len() as i64,
        cols: 100,
        rows: 30,
        ..Default::default()
    };
    let restored_metadata = f.program.resolve_reattach_metadata(&message);
    f.core
        .reattach(
            ReattachRequest {
                message,
                restored_metadata,
            },
            WrapperConnectionId(800 + f.core.snapshots().len() as u64),
            Timestamp::now(),
        )
        .await
        .unwrap()
        .binding
}

fn persisted(f: &Fixture, id: &str, parent_started: &str, child: i64, label: &str) -> RelayFile {
    let parent = f.core.details(f.parent.session).unwrap().snapshot;
    let board = f
        .program
        .boards
        .ensure(id, &parent, "restored synthetic", Timestamp::now())
        .unwrap();
    let body = request(f, "restored-plan", false, false);
    RelayFile {
        version: 1,
        orchestration_id: id.into(),
        board_path: board.to_string_lossy().into_owned(),
        parent_session_id: f.parent.session.0,
        parent_started_at: parent_started.into(),
        parent_provider: "codex".into(),
        parent_cwd: parent.cwd.clone(),
        plan_path: body.plan_path,
        mode: "same-tree".into(),
        max_rounds: 3,
        escalate_after: 2,
        state: "implementing".into(),
        active_implementer: IMPLEMENTATION.into(),
        roles: body
            .roles
            .into_iter()
            .filter_map(|(key, value)| value.map(|value| (key, value)))
            .collect(),
        child_cwd: parent.cwd,
        implementation_session_id: child,
        implementation_label: label.into(),
        ..Default::default()
    }
}
#[tokio::test]
async fn restored_children_do_not_adopt_recycled_parent_ids_and_preack_preserves_progress_identity()
{
    let f = fixture(8).await;
    let unrelated = cold_registration(&f, "unrelated", "2026-10-05T01:00:00Z").await;
    let file = persisted(
        &f,
        "r1-restored",
        "2026-10-04T00:00:00Z",
        unrelated.session.0,
        "old-worker",
    );
    f.program.store.save(&file).unwrap();
    let at = Timestamp::now();
    f.program.restore(at).await.unwrap();
    let child = cold_registration(&f, "old-worker", "2026-10-04T01:00:00Z").await;
    f.program.prepare_reattach(child, at).await.unwrap();
    let details = f.core.details(child.session).unwrap();
    assert_eq!(details.snapshot.orchestration_id.0, file.orchestration_id);
    assert_eq!(details.snapshot.parent_session_id.0, 0);
    let handle = lock(&f.program.state).runs[&file.orchestration_id].clone();
    {
        let run = handle.lock().await;
        assert_eq!(run.file.implementation_session_id, child.session.0);
        assert_eq!(run.file.implementation_progress_id, unrelated.session.0);
        assert!(!run.parent_attached);
    }
    std::fs::write(
        Path::new(&file.board_path)
            .parent()
            .unwrap()
            .join(format!("child-{}.md", unrelated.session.0)),
        "## DONE implementation\n",
    )
    .unwrap();
    f.program
        .poll(at + Duration::from_secs(2), TaskCancellation::default())
        .await
        .unwrap();
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
    assert!(f.core.details(unrelated.session).is_some());
    assert!(f.program.list(f.parent.session).unwrap().is_empty());
    let child_before_parent = f.core.details(child.session).unwrap();
    assert_eq!(child_before_parent.snapshot.launch_label, "old-worker");
    assert_eq!(
        child_before_parent.snapshot.orchestration_id.0,
        file.orchestration_id
    );
    {
        let run = handle.lock().await;
        assert!(run.reconnected.contains(IMPLEMENTATION));
        assert!(run.awaiting_reconnect);
        assert_eq!(run.file.child_id(IMPLEMENTATION), child.session.0);
        assert_eq!(run.file.child_label(IMPLEMENTATION), "old-worker");
    }
    let child_before_parent = f.core.details(child.session).unwrap();
    assert_eq!(
        child_before_parent.snapshot.orchestration_id.0,
        file.orchestration_id
    );
    assert_eq!(child_before_parent.snapshot.launch_label, "old-worker");
    let parent = cold_registration_with_cwd(
        &f,
        "restored-parent",
        "2026-10-04T00:00:00Z",
        &file.parent_cwd,
    )
    .await;
    assert_eq!(
        f.core.details(parent.session).unwrap().snapshot.cwd,
        file.parent_cwd
    );
    f.program.prepare_reattach(parent, at).await.unwrap();
    assert_eq!(
        f.core
            .details(child.session)
            .unwrap()
            .snapshot
            .parent_session_id,
        parent.session
    );
    let run = handle.lock().await;
    assert!(run.parent_attached);
    assert_eq!(run.file.parent_session_id, parent.session.0);
}
#[tokio::test]
async fn restored_unattached_timeout_remains_invisible_and_explicit_resume_adopts_it() {
    let f = fixture(8).await;
    // These resume a restored relay; confirmations are off so no dashboard is needed.
    tune(&f, |o| o.spawn_confirm_mode = "off".into());
    let file = persisted(
        &f,
        "r1-timeout",
        "2026-10-04T00:00:00Z",
        44,
        "missing-old-worker",
    );
    f.program.store.save(&file).unwrap();
    let at = Timestamp::now();
    f.program.restore(at).await.unwrap();
    f.program
        .poll(at + Duration::from_secs(121), TaskCancellation::default())
        .await
        .unwrap();
    assert!(f.program.list(f.parent.session).unwrap().is_empty());
    let adopted = f
        .program
        .resume_relay(
            f.parent.session,
            &file.orchestration_id,
            at + Duration::from_secs(122),
            TaskCancellation::default(),
        )
        .await
        .unwrap();
    assert_eq!(adopted.state, "implementing");
    assert!(adopted.implementation_session_id > 0);
    assert_eq!(f.program.list(f.parent.session).unwrap().len(), 1);
}
#[tokio::test]
async fn cold_preack_ignores_active_locked_relay_and_cannot_deadlock_registration() {
    let f = fixture(4).await;
    let active = start(&f, "active", false, false).await;
    let handle = lock(&f.program.state).runs[&active.orchestration_id].clone();
    let _guard = handle.lock().await;
    let child = f
        .core
        .details(LiveSessionId(active.implementation_session_id))
        .unwrap()
        .binding;
    tokio::time::timeout(
        Duration::from_millis(100),
        f.program.prepare_reattach(child, Timestamp::now()),
    )
    .await
    .expect("active relay must be excluded before its run lock")
    .unwrap();
}
#[cfg(unix)]
#[tokio::test]
async fn plan_symlink_escape_and_cleanup_alias_are_rejected_before_child_effects() {
    use std::os::unix::fs::symlink;
    let f = fixture(4).await;
    let outside = f._root.path().join("outside.md");
    std::fs::write(&outside, "private synthetic").unwrap();
    symlink(&outside, f.paths.root().join("escape.md")).unwrap();
    let mut body = request(&f, "safe", false, false);
    body.plan_path = "escape.md".into();
    assert!(
        f.program
            .start_relay(
                f.parent.session,
                body,
                Timestamp::now(),
                TaskCancellation::default()
            )
            .await
            .is_err()
    );
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
    let root = f.paths.root().join("trees");
    std::fs::create_dir(&root).unwrap();
    symlink(f._root.path(), root.join("escaped")).unwrap();
    let cfg = config::OrchestrationConfig {
        worktree_dir_root: root.to_string_lossy().into_owned(),
        ..Default::default()
    };
    assert!(
        f.program
            .git
            .validate_cleanup(f.paths.root(), &root.join("escaped"), &cfg)
            .is_err()
    );
}

fn start_http_request(f: &Fixture, name: &str) -> crate::hub::http::Request {
    let body = request(f, name, false, false);
    crate::hub::http::Request{path:format!("/api/sessions/{}/relay",f.parent.session.0),method:"POST".into(),body:serde_json::to_vec(&serde_json::json!({"plan_path":body.plan_path,"mode":body.mode,"roles":body.roles,"acknowledge_child_full_bypass":true})).unwrap(),..Default::default()}
}
#[tokio::test]
async fn http_disconnect_does_not_cancel_owned_launch_or_duplicate_registration() {
    let f = fixture(2).await;
    f.io.block.store(true, Ordering::SeqCst);
    let request = start_http_request(&f, "detached-http");
    let waiter = HttpWaitCancellation::default();
    let own_waiter = waiter.clone();
    let http = crate::hub::relay_routes::RelayHttp::new(f.program.clone());
    let task = tokio::spawn(async move {
        http.handle_authenticated(&request, &own_waiter, Timestamp::now())
            .await
            .unwrap()
    });
    tokio::time::timeout(Duration::from_secs(2), f.io.entered.notified())
        .await
        .unwrap();
    waiter.token().cancel();
    assert_eq!(task.await.unwrap().status, 503);
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
    f.io.release.notify_one();
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if f.program
                .list(f.parent.session)
                .unwrap()
                .first()
                .is_some_and(|item| item.relay.state == "implementing")
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 1);
    let (records, warnings) = f.program.store.load().unwrap();
    assert!(warnings.is_empty());
    assert_eq!(records[0].state, "implementing");
    assert!(records[0].implementation_session_id > 0);
}
#[tokio::test]
async fn hub_cancellation_leaves_recoverable_state_and_releases_reserved_capacity() {
    let f = fixture(2).await;
    f.io.block.store(true, Ordering::SeqCst);
    let request = start_http_request(&f, "cancel-owned");
    let http = crate::hub::relay_routes::RelayHttp::new(f.program.clone());
    let task = tokio::spawn(async move {
        http.handle_authenticated(&request, &HttpWaitCancellation::default(), Timestamp::now())
            .await
            .unwrap()
    });
    tokio::time::timeout(Duration::from_secs(2), f.io.entered.notified())
        .await
        .unwrap();
    f._tasks.stop_requests();
    f._tasks.drain_requests().await;
    f._tasks.stop_effects().unwrap();
    f._tasks.cancel_effects().unwrap();
    f._tasks.drain_effects().await;
    assert_eq!(task.await.unwrap().status, 503);
    let reservation = f
        .core
        .reserve_children(
            AdmissionRequest {
                parent: f.parent.session,
                slots: 2,
                origin: VerifiedSpawnOrigin::Autonomous,
                replace: None,
            },
            AdmissionLimits {
                max_children_per_parent: 2,
                max_total_sessions: 3,
            },
        )
        .unwrap();
    assert!(f.core.release_children(&reservation.id));
    let (records, warnings) = f.program.store.load().unwrap();
    assert!(warnings.is_empty());
    assert_eq!(records[0].state, "stopped");
    assert_eq!(records[0].reason, "hub_restart");
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
}
#[tokio::test]
async fn authenticated_router_enforces_token_method_host_origin_before_relay_body() {
    let f = fixture(4).await;
    let mut config = f.config.snapshot().unwrap();
    config.config.token = "synthetic-relay-token".into();
    f.config
        .publish_then_persist_legacy(config.revision, config.config)
        .unwrap();
    let router = crate::hub::router::ServiceRouter::new(
        f.config.clone(),
        f.paths.clone(),
        f.core.clone(),
        49668,
    )
    .unwrap()
    .with_task_owner(f._tasks.handle())
    .with_relay(Arc::new(crate::hub::relay_routes::RelayHttp::new(
        f.program.clone(),
    )));
    let mut request = crate::hub::http::Request {
        path: format!("/api/sessions/{}/relay", f.parent.session.0),
        method: "DELETE".into(),
        host: "evil.invalid".into(),
        remote_addr: "127.0.0.1:55000".into(),
        body: b"{".to_vec(),
        headers: vec![("Origin".into(), "https://evil.invalid".into())],
        ..Default::default()
    };
    let call = |request: crate::hub::http::Request| {
        let router = &router;
        async move {
            router
                .handle_owned_async_at(
                    &request,
                    Timestamp::now(),
                    &TaskCancellation::default(),
                    &HttpWaitCancellation::default(),
                )
                .await
                .response
        }
    };
    assert_eq!(call(request.clone()).await.status, 401);
    request.query = "token=synthetic-relay-token".into();
    assert_eq!(call(request.clone()).await.status, 405);
    request.method = "POST".into();
    let badhost = call(request.clone()).await;
    assert!(
        String::from_utf8(badhost.body)
            .unwrap()
            .contains("host not allowed")
    );
    request.host = "127.0.0.1:49668".into();
    let badorigin = call(request.clone()).await;
    assert!(
        String::from_utf8(badorigin.body)
            .unwrap()
            .contains("origin not allowed")
    );
    request.method = "GET".into();
    let get = call(request.clone()).await;
    assert_eq!(get.status, 200);
    request.method = "POST".into();
    request.headers.clear();
    assert_eq!(call(request).await.status, 400);
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
}

fn delivered(f: &Fixture, id: i64, at: Timestamp) {
    let binding = f.core.details(LiveSessionId(id)).unwrap().binding;
    f.core
        .record_initial_prompt_outcome(
            binding,
            &crate::orchestration::initial_prompt::InitialPromptOutcome::Delivered {
                evidence: crate::orchestration::initial_prompt::DeliveryEvidence::EchoObserved,
                attempts: 1,
                composer_enter_retried: false,
            },
            at,
        )
        .unwrap();
}
#[tokio::test]
async fn relay_timeout_keeps_live_child_state_and_never_uses_ordinary_timeout_respawn() {
    let f = fixture(4).await;
    let mut cfg = f.config.snapshot().unwrap();
    cfg.config.orchestration.child_timeout_seconds = 2;
    cfg.config.orchestration.timeout_respawn = true;
    cfg.config.orchestration.max_timeout_respawns = 3;
    f.config
        .publish_then_persist_legacy(cfg.revision, cfg.config)
        .unwrap();
    let initial = start(&f, "timeout-state", false, false).await;
    let now = Timestamp::now();
    delivered(&f, initial.implementation_session_id, now);
    let before = f
        .core
        .details(LiveSessionId(initial.implementation_session_id))
        .unwrap()
        .snapshot
        .state;
    f.program
        .poll(now + Duration::from_secs(3), TaskCancellation::default())
        .await
        .unwrap();
    assert_eq!(status(&f, &initial.orchestration_id).reason, "timeout");
    let child = f
        .core
        .details(LiveSessionId(initial.implementation_session_id))
        .unwrap();
    assert_eq!(child.snapshot.state, before);
    assert!(child.connected);
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 1);
}
#[tokio::test]
async fn relay_startup_failure_retains_evidence_without_marking_live_child_error() {
    let f = fixture(4).await;
    let mut cfg = f.config.snapshot().unwrap();
    cfg.config.orchestration.child_startup_fail = Some(true);
    cfg.config.orchestration.child_startup_grace_seconds = 1;
    cfg.config.orchestration.child_startup_kill = Some(false);
    f.config
        .publish_then_persist_legacy(cfg.revision, cfg.config)
        .unwrap();
    let initial = start(&f, "startup-evidence", false, false).await;
    let now = Timestamp::now();
    delivered(&f, initial.implementation_session_id, now);
    let binding = f
        .core
        .details(LiveSessionId(initial.implementation_session_id))
        .unwrap()
        .binding;
    f.core
        .mark_orchestration_child_state(binding, "standby", now)
        .unwrap();
    f.program
        .poll(now, TaskCancellation::default())
        .await
        .unwrap();
    f.program
        .poll(now + Duration::from_secs(2), TaskCancellation::default())
        .await
        .unwrap();
    assert_eq!(
        status(&f, &initial.orchestration_id).reason,
        "startup_failed"
    );
    assert_eq!(
        f.core.details(binding.session).unwrap().snapshot.state,
        "standby"
    );
    assert!(
        std::fs::read_to_string(f.program.boards.path(&initial.orchestration_id))
            .unwrap()
            .contains("screen tail:")
    );
    assert!(!lock(&f.io.effects).iter().any(
        |effect| matches!(effect,CoreEffect::CancelSession{binding:target,..} if *target==binding)
    ));
}

#[tokio::test]
async fn relay_parent_notice_obeys_soft_default_and_explicit_interrupt() {
    for mode in ["soft-notify", "interrupt"] {
        let f = fixture(4).await;
        let mut cfg = f.config.snapshot().unwrap();
        cfg.config.orchestration.board_notify_mode = mode.into();
        f.config
            .publish_then_persist_legacy(cfg.revision, cfg.config)
            .unwrap();
        let initial = start(&f, mode, false, false).await;
        f.program
            .stop_relay(
                f.parent.session,
                &initial.orchestration_id,
                Timestamp::now(),
            )
            .await
            .unwrap();
        let sent = lock(&f.io.sent)
            .iter()
            .any(|(id, _)| *id == f.parent.session);
        let snapshot = f.core.details(f.parent.session).unwrap().snapshot;
        if mode == "soft-notify" {
            assert!(!sent);
            assert!(snapshot.board_notify_pending);
        } else {
            assert!(sent);
            assert!(!snapshot.board_notify_pending);
        }
        assert!(
            !std::fs::read_to_string(f.program.boards.path(&initial.orchestration_id))
                .unwrap()
                .contains("event pending:")
        );
    }
}
#[tokio::test]
async fn ordinary_error_notifier_cannot_inject_into_relay_conductor() {
    let f = fixture(4).await;
    let _initial = start(&f, "relay-error", false, false).await;
    f._orchestration
        .notify_orchestration_error(
            f.parent,
            "depth",
            "synthetic limit",
            TaskCancellation::default(),
        )
        .await
        .unwrap();
    assert!(
        !f.core
            .details(f.parent.session)
            .unwrap()
            .snapshot
            .board_notify_pending
    );
    assert!(
        !lock(&f.io.sent)
            .iter()
            .any(|(id, _)| *id == f.parent.session)
    );
}

#[tokio::test]
async fn cleanup_claim_blocks_resume_and_duplicate_cleanup_and_releases_on_abort() {
    let f = fixture(8).await;
    // These resume a restored relay; confirmations are off so no dashboard is needed.
    tune(&f, |o| o.spawn_confirm_mode = "off".into());
    let initial = start(&f, "cleanup-race", false, false).await;
    f.program
        .stop_relay(
            f.parent.session,
            &initial.orchestration_id,
            Timestamp::now(),
        )
        .await
        .unwrap();
    let handle = lock(&f.program.state).runs[&initial.orchestration_id].clone();
    let tree = RelayGit::root(
        f.paths.root(),
        &f.config.snapshot().unwrap().config.orchestration,
    )
    .join("cleanup-race/relay");
    std::fs::create_dir_all(&tree).unwrap();
    let sentinel = tree.join("synthetic-user-work.txt");
    std::fs::write(&sentinel, "preserved synthetic work").unwrap();
    {
        let mut run = handle.lock().await;
        run.file.reason = "timeout".into();
        run.file.mode = "worktree".into();
        run.file.worktree_path = tree.to_string_lossy().into_owned();
        run.file.branch = "synthetic-branch".into();
    }
    f.io.block_effects.store(true, Ordering::SeqCst);
    let program = f.program.clone();
    let id = initial.orchestration_id.clone();
    let parent = f.parent.session;
    let cleanup = tokio::spawn(async move {
        program
            .cleanup_relay(parent, &id, Timestamp::now(), TaskCancellation::default())
            .await
    });
    tokio::time::timeout(Duration::from_secs(2), f.io.effect_entered.notified())
        .await
        .unwrap();
    assert!(
        f.core
            .details(LiveSessionId(initial.implementation_session_id))
            .is_none()
    );
    let label = lock(&f.io.specs)[0].label.clone();
    let late = f
        .core
        .reattach(
            ReattachRequest {
                message: proto::Message {
                    session_id: 777,
                    provider: "codex".into(),
                    cwd: f.paths.root().to_string_lossy().into_owned(),
                    label: label.clone(),
                    pid: 777,
                    ..Default::default()
                },
                restored_metadata: f.program.resolve_reattach_metadata(&proto::Message {
                    label: label.clone(),
                    ..Default::default()
                }),
            },
            WrapperConnectionId(777),
            Timestamp::now(),
        )
        .await;
    assert!(
        matches!(late, Err(SessionError::InvalidRequest(ref detail)) if detail == "session dismissed")
    );
    assert!(f.core.details(LiveSessionId(777)).is_none());
    let (saved, _) = f.program.store.load().unwrap();
    assert!(
        saved
            .iter()
            .find(|file| file.orchestration_id == initial.orchestration_id)
            .unwrap()
            .revoked_child_labels
            .contains(&label)
    );

    let resumed = f
        .program
        .resume_relay(
            parent,
            &initial.orchestration_id,
            Timestamp::now(),
            TaskCancellation::default(),
        )
        .await
        .err()
        .unwrap();
    assert_eq!(resumed.code, "relay_cleanup_in_progress");
    let duplicate = f
        .program
        .cleanup_relay(
            parent,
            &initial.orchestration_id,
            Timestamp::now(),
            TaskCancellation::default(),
        )
        .await
        .err()
        .unwrap();
    assert_eq!(duplicate.code, "relay_cleanup_in_progress");
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 1);
    assert_eq!(
        std::fs::read_to_string(&sentinel).unwrap(),
        "preserved synthetic work"
    );
    let fresh = fixture(8).await;
    let mut completed = persisted(&fresh, "completed-revoked", "old-parent", 0, "");
    completed.state = "completed".into();
    completed.revoked_child_labels = saved
        .iter()
        .find(|file| file.orchestration_id == initial.orchestration_id)
        .unwrap()
        .revoked_child_labels
        .clone();
    fresh.program.store.save(&completed).unwrap();
    fresh.program.restore(Timestamp::now()).await.unwrap();
    assert!(!fresh.program.owns(&completed.orchestration_id));
    let message = proto::Message {
        session_id: 778,
        label: label.clone(),
        provider: "codex".into(),
        cwd: fresh.paths.root().to_string_lossy().into_owned(),
        pid: 778,
        ..Default::default()
    };
    let metadata = fresh.program.resolve_reattach_metadata(&message);
    assert!(metadata.is_none());
    assert!(
        matches!(fresh.core.reattach(ReattachRequest { message, restored_metadata: metadata }, WrapperConnectionId(778), Timestamp::now()).await,
        Err(SessionError::InvalidRequest(ref detail)) if detail == "session dismissed")
    );
    cleanup.abort();
    assert!(cleanup.await.err().unwrap().is_cancelled());
    f.io.block_effects.store(false, Ordering::SeqCst);
    let retry = f
        .program
        .resume_relay(
            parent,
            &initial.orchestration_id,
            Timestamp::now(),
            TaskCancellation::default(),
        )
        .await
        .err()
        .unwrap();
    // This fixture intentionally has no Git executable. It reaches validation
    // after the cleanup claim is released; no process/provider ever runs.
    assert_eq!(retry.code, "spawn_error");
    assert_eq!(
        std::fs::read_to_string(&sentinel).unwrap(),
        "preserved synthetic work"
    );
}

#[tokio::test]
async fn interrupted_resume_persists_recoverable_state_before_child_launch() {
    let f = fixture(4).await;
    // These resume a restored relay; confirmations are off so no dashboard is needed.
    tune(&f, |o| o.spawn_confirm_mode = "off".into());
    let mut file = persisted(&f, "resume-interrupted", "2026-10-05T00:00:00Z", 0, "");
    file.state = "stopped".into();
    file.reason = "timeout".into();
    f.program.store.save(&file).unwrap();
    f.program.restore(Timestamp::now()).await.unwrap();
    f.io.block.store(true, Ordering::SeqCst);
    let program = f.program.clone();
    let id = file.orchestration_id.clone();
    let parent = f.parent.session;
    let resume = tokio::spawn(async move {
        program
            .resume_relay(parent, &id, Timestamp::now(), TaskCancellation::default())
            .await
    });
    tokio::time::timeout(Duration::from_secs(2), f.io.entered.notified())
        .await
        .unwrap();
    let (records, warnings) = f.program.store.load().unwrap();
    assert!(warnings.is_empty());
    let during = records
        .iter()
        .find(|r| r.orchestration_id == file.orchestration_id)
        .unwrap();
    assert_eq!(during.state, "stopped");
    assert_eq!(during.reason, "hub_restart");
    assert!(during.resumable());
    resume.abort();
    assert!(resume.await.err().unwrap().is_cancelled());
    let (records, _) = f.program.store.load().unwrap();
    let stopped = records
        .iter()
        .find(|r| r.orchestration_id == file.orchestration_id)
        .unwrap();
    assert_eq!(stopped.state, "stopped");
    assert_eq!(stopped.reason, "hub_restart");
    assert!(stopped.resumable());
    let reservation = f
        .core
        .reserve_children(
            AdmissionRequest {
                parent,
                slots: 4,
                origin: VerifiedSpawnOrigin::Autonomous,
                replace: None,
            },
            AdmissionLimits {
                max_children_per_parent: 4,
                max_total_sessions: 5,
            },
        )
        .unwrap();
    assert!(f.core.release_children(&reservation.id));
    // A fresh runtime owner must load the saved interrupted record rather than
    // silently dropping it as a stopped record with an empty reason.
    lock(&f.program.state).runs.clear();
    lock(&f.program.state).meta.clear();
    f.program.restore(Timestamp::now()).await.unwrap();
    assert!(f.program.owns(&file.orchestration_id));
}

#[tokio::test]
async fn resume_cannot_forget_prior_children_or_spawn_a_second_worktree_user() {
    let f = fixture(8).await;
    // These resume a restored relay; confirmations are off so no dashboard is needed.
    tune(&f, |o| o.spawn_confirm_mode = "off".into());
    let initial = start(&f, "retained-child", false, false).await;
    f.program
        .stop_relay(
            f.parent.session,
            &initial.orchestration_id,
            Timestamp::now(),
        )
        .await
        .unwrap();
    let handle = lock(&f.program.state).runs[&initial.orchestration_id].clone();
    {
        let mut run = handle.lock().await;
        run.file.reason = "timeout".into();
    }
    let error = f
        .program
        .resume_relay(
            f.parent.session,
            &initial.orchestration_id,
            Timestamp::now(),
            TaskCancellation::default(),
        )
        .await
        .err()
        .expect("prior live child must block resume");
    assert_eq!(error.code, "relay_children_active");
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 1);
    assert!(
        f.core
            .details(LiveSessionId(initial.implementation_session_id))
            .unwrap()
            .connected
    );
    assert_eq!(
        handle.lock().await.file.implementation_session_id,
        initial.implementation_session_id
    );
}

#[tokio::test]
async fn restored_numeric_child_ids_never_authorize_unrelated_dismissal_or_block_resume() {
    let f = fixture(8).await;
    // These resume a restored relay; confirmations are off so no dashboard is needed.
    tune(&f, |o| o.spawn_confirm_mode = "off".into());
    let mut file = persisted(
        &f,
        "recycled-cleanup",
        "2026-10-05T00:00:00Z",
        f.parent.session.0,
        "missing-old-child",
    );
    let tree = RelayGit::root(
        f.paths.root(),
        &f.config.snapshot().unwrap().config.orchestration,
    )
    .join("recycled/relay");
    std::fs::create_dir_all(&tree).unwrap();
    file.parent_started_at = f
        .core
        .details(f.parent.session)
        .unwrap()
        .snapshot
        .started_at;
    file.mode = "worktree".into();
    file.worktree_path = tree.to_string_lossy().into_owned();
    file.branch = "synthetic".into();
    file.state = "stopped".into();
    file.reason = "timeout".into();
    f.program.store.save(&file).unwrap();
    f.program.restore(Timestamp::now()).await.unwrap();
    f.program
        .prepare_reattach(f.parent, Timestamp::now())
        .await
        .unwrap();
    let error = f
        .program
        .cleanup_relay(
            f.parent.session,
            &file.orchestration_id,
            Timestamp::now(),
            TaskCancellation::default(),
        )
        .await
        .err()
        .unwrap();
    assert_eq!(error.code, "relay_cleanup_error"); // fixture has no Git executable
    assert!(f.core.details(f.parent.session).is_some());
    assert!(!lock(&f.io.effects).iter().any(|effect| matches!(effect, CoreEffect::CancelSession { binding, .. } if binding.session == f.parent.session)));
    let handle = lock(&f.program.state).runs[&file.orchestration_id].clone();
    {
        let mut run = handle.lock().await;
        run.file.mode = "same-tree".into();
        run.file.worktree_path.clear();
    }
    let resumed = f
        .program
        .resume_relay(
            f.parent.session,
            &file.orchestration_id,
            Timestamp::now(),
            TaskCancellation::default(),
        )
        .await
        .unwrap();
    assert_eq!(resumed.state, "implementing");
    assert_ne!(resumed.implementation_session_id, f.parent.session.0);
    assert!(f.core.details(f.parent.session).is_some());
}

#[tokio::test]
async fn resume_rejects_old_launch_identity_even_without_restored_relay_metadata() {
    let f = fixture(8).await;
    // These resume a restored relay; confirmations are off so no dashboard is needed.
    tune(&f, |o| o.spawn_confirm_mode = "off".into());
    let initial = start(&f, "metadata-free-old-child", false, false).await;
    let label = lock(&f.io.specs)[0].label.clone();
    f.program
        .stop_relay(
            f.parent.session,
            &initial.orchestration_id,
            Timestamp::now(),
        )
        .await
        .unwrap();
    let handle = lock(&f.program.state).runs[&initial.orchestration_id].clone();
    handle.lock().await.file.reason = "timeout".into();
    // This synthetic fixture has no persistence sink; release its ordered
    // dismissal ticket before admitting the replacement connection.
    drop(
        f.core
            .dismiss(
                LiveSessionId(initial.implementation_session_id),
                Timestamp::now(),
            )
            .unwrap(),
    );
    let message = proto::Message {
        session_id: 777,
        label,
        provider: "codex".into(),
        cwd: f.paths.root().to_string_lossy().into_owned(),
        pid: 777,
        ..Default::default()
    };
    let metadata = f.program.resolve_reattach_metadata(&message);
    assert!(metadata.is_none());
    let old = f
        .core
        .reattach(
            ReattachRequest {
                message,
                restored_metadata: metadata,
            },
            WrapperConnectionId(777),
            Timestamp::now(),
        )
        .await
        .unwrap();
    drop(old.after_reattached);
    assert!(
        f.core
            .details(old.binding.session)
            .unwrap()
            .snapshot
            .orchestration_id
            .0
            .is_empty()
    );
    let error = f
        .program
        .resume_relay(
            f.parent.session,
            &initial.orchestration_id,
            Timestamp::now(),
            TaskCancellation::default(),
        )
        .await
        .err()
        .unwrap();
    assert_eq!(error.code, "relay_children_active");
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 1);
    assert!(f.core.details(old.binding.session).unwrap().connected);
}

#[tokio::test]
async fn relay_finish_persists_before_completion_callbacks_even_when_launch_returns_error() {
    // P004-C-N01, relay-owner boundary only. The real application callbacks and
    // outbound notification manager are verified separately, not by this sink.
    for action in ["stop", "failed-start", "failed-resume"] {
        let f = fixture(6).await;
        tune(&f, |o| o.spawn_confirm_mode = "off".into());
        let ui = UiBinding {
            connection: UiConnectionId(1),
            auth_epoch: f.core.auth_epoch(),
        };
        f.core.attach_ui(ui, None, None).unwrap();
        assert!(f.core.finish_ui_priming(ui).unwrap().0.is_empty());
        let id = if action == "stop" {
            start(&f, action, false, false).await.orchestration_id
        } else if action == "failed-resume" {
            let parent = f.core.details(f.parent.session).unwrap().snapshot;
            let mut file = persisted(&f, action, &parent.started_at, 0, "");
            file.state = "stopped".into();
            file.reason = "hub_restart".into();
            f.program.store.save(&file).unwrap();
            f.program.restore(Timestamp::now()).await.unwrap();
            file.orchestration_id
        } else {
            String::new()
        };
        lock(&f.io.effects).clear();
        let callbacks = Arc::new(Mutex::new(Vec::new()));
        let seen = callbacks.clone();
        let owner = Arc::downgrade(&f.program);
        *lock(&f.io.completion_check) = Some(Box::new(move |event| {
            let (step, summary) = match event {
                CoreEvent::RoutineCompleted { summary, .. } => ("routine", summary),
                CoreEvent::CompletionRecord { summary, .. } => ("handoff", summary),
                CoreEvent::Completed { summary, .. } => ("completed", summary),
                _ => return,
            };
            if summary.kind != "relay" {
                return;
            }
            assert!(!summary.fallback);
            let owner = owner.upgrade().unwrap();
            let (records, warnings) = owner.store.load().unwrap();
            assert!(warnings.is_empty());
            assert_eq!(records.len(), 1);
            assert_eq!(records[0].state, "stopped");
            assert!(
                records[0]
                    .events
                    .iter()
                    .any(|event| event.kind == "stopped")
            );
            assert!(
                std::fs::read_to_string(&records[0].board_path)
                    .unwrap()
                    .contains("relay stopped")
            );
            lock(&seen).push(step);
        }));
        if action == "stop" {
            f.program
                .stop_relay(f.parent.session, &id, Timestamp::now())
                .await
                .unwrap();
        } else {
            f.io.fail.store(true, Ordering::SeqCst);
            let result = if action == "failed-start" {
                f.program
                    .start_relay(
                        f.parent.session,
                        request(&f, action, false, false),
                        Timestamp::now(),
                        TaskCancellation::default(),
                    )
                    .await
                    .map(|value| value.0)
            } else {
                f.program
                    .resume_relay(
                        f.parent.session,
                        &id,
                        Timestamp::now(),
                        TaskCancellation::default(),
                    )
                    .await
            };
            assert!(result.is_err(), "synthetic launch must report its failure");
        }
        assert_eq!(*lock(&callbacks), ["routine", "handoff", "completed"]);
        assert!(lock(&f.io.effects).iter().any(|effect| {
            matches!(effect, CoreEffect::SendUiBestEffort { message, .. } if message.r#type == "done_summary")
        }));
    }
}

#[tokio::test]
async fn relay_finish_without_parent_retains_state_but_omits_completion_callbacks() {
    // P004-C-N02 absent-binding gate. A queued summary is not a callback or
    // evidence that any external notification was admitted.
    let f = fixture(4).await;
    let initial = start(&f, "parent-disappears", false, false).await;
    let ui = UiBinding {
        connection: UiConnectionId(1),
        auth_epoch: f.core.auth_epoch(),
    };
    f.core.attach_ui(ui, None, None).unwrap();
    assert!(f.core.finish_ui_priming(ui).unwrap().0.is_empty());
    let handle = lock(&f.program.state).runs[&initial.orchestration_id].clone();
    f.io.apply(f.core.dismiss_bound(f.parent, Timestamp::now()).unwrap())
        .await
        .unwrap();
    lock(&f.io.effects).clear();
    let mut run = handle.lock().await;
    f.program
        .finish(
            &mut run,
            "stopped",
            "timeout",
            "synthetic timeout",
            Timestamp::now(),
        )
        .await;
    let (records, warnings) = f.program.store.load().unwrap();
    assert!(warnings.is_empty());
    assert_eq!(records[0].state, "stopped");
    assert_eq!(records[0].reason, "timeout");
    let effects = lock(&f.io.effects);
    assert!(!effects.iter().any(|effect| matches!(
        effect,
        CoreEffect::Notify(
            CoreEvent::RoutineCompleted { .. }
                | CoreEvent::CompletionRecord { .. }
                | CoreEvent::Completed { .. }
        )
    )));
    assert!(effects.iter().any(|effect| {
        matches!(effect, CoreEffect::SendUiBestEffort { message, .. } if message.r#type == "done_summary")
    }));
}

// Audit U27: with an attended child, relay text must never answer the child's
// pending approval. Synthetic screens only; no provider runs.
const APPROVAL_SCREEN: &str =
    "\x1b[2J\x1b[HRun: git push\r\nDo you want to proceed?\r\n❯ 1. Yes\r\n  2. No";
const WORK_SCREEN: &str = "\x1b[2J\x1b[Hworking on the synthetic plan";
fn paint(f: &Fixture, id: i64, total: &mut i64, text: &str) {
    let binding = f.core.details(LiveSessionId(id)).unwrap().binding;
    *total += text.len() as i64;
    f.core
        .observe_output(
            binding,
            OutputChunk {
                bytes: text.as_bytes().to_vec(),
                total_pty_bytes: *total,
            },
            Timestamp::now(),
        )
        .unwrap();
}
fn approval_open(f: &Fixture, id: i64) -> bool {
    f.core
        .details(LiveSessionId(id))
        .unwrap()
        .approval
        .record
        .is_some()
}
fn close_approval(f: &Fixture, id: i64, total: &mut i64) {
    // A native record vanishes after three changed screens without the prompt.
    for step in 0..8 {
        if !approval_open(f, id) {
            return;
        }
        paint(f, id, total, &format!("{WORK_SCREEN} {step}"));
    }
    assert!(!approval_open(f, id), "the synthetic approval must close");
}
fn typed(f: &Fixture, id: i64, needle: &str) -> usize {
    lock(&f.io.sent)
        .iter()
        .filter(|(session, data)| session.0 == id && String::from_utf8_lossy(data).contains(needle))
        .count()
}
fn board_text(f: &Fixture, status: &proto::RelayStatus) -> String {
    std::fs::read_to_string(f.program.boards.path(&status.orchestration_id)).unwrap()
}
fn ready(f: &Fixture, id: i64, at: Timestamp) {
    delivered(f, id, at);
    let binding = f.core.details(LiveSessionId(id)).unwrap().binding;
    f.core.clear_initial_gate_scoped(binding);
}

#[tokio::test]
async fn relay_reminder_is_never_typed_into_an_open_approval_and_waits_it_out() {
    let f = fixture(4).await;
    let mut cfg = f.config.snapshot().unwrap();
    cfg.config.orchestration.idle_done_threshold_sec = 2;
    cfg.config.orchestration.child_timeout_seconds = 5;
    f.config
        .publish_then_persist_legacy(cfg.revision, cfg.config)
        .unwrap();
    let initial = start(&f, "approval-reminder", false, false).await;
    let child = initial.implementation_session_id;
    let now = Timestamp::now();
    ready(&f, child, now);
    let mut total = 0;
    paint(&f, child, &mut total, APPROVAL_SCREEN);
    assert!(approval_open(&f, child));
    let reminder = "no update to your progress file";
    // Far past both the idle threshold and the child timeout.
    for seconds in [3, 8, 20] {
        f.program
            .poll(
                now + Duration::from_secs(seconds),
                TaskCancellation::default(),
            )
            .await
            .unwrap();
    }
    assert_eq!(
        typed(&f, child, reminder),
        0,
        "nothing may reach the prompt"
    );
    assert!(approval_open(&f, child), "the approval stays for the user");
    assert_eq!(
        status(&f, &initial.orchestration_id).state,
        "implementing",
        "waiting on the approval is not a timeout"
    );
    assert_eq!(
        board_text(&f, &initial)
            .matches("is waiting on an approval")
            .count(),
        1
    );
    close_approval(&f, child, &mut total);
    // The idle clock restarts when the approval closes.
    f.program
        .poll(now + Duration::from_secs(21), TaskCancellation::default())
        .await
        .unwrap();
    assert_eq!(typed(&f, child, reminder), 0);
    f.program
        .poll(now + Duration::from_secs(24), TaskCancellation::default())
        .await
        .unwrap();
    assert_eq!(
        typed(&f, child, reminder),
        1,
        "typed once after the approval"
    );
    f.program
        .poll(now + Duration::from_secs(25), TaskCancellation::default())
        .await
        .unwrap();
    assert_eq!(typed(&f, child, reminder), 1);
}

#[tokio::test]
async fn relay_instruction_is_held_while_the_child_waits_on_an_approval() {
    let f = fixture(6).await;
    let initial = start(&f, "approval-proceed", false, false).await;
    let implementer = initial.implementation_session_id;
    ready(&f, implementer, Timestamp::now());
    advance(&f, &initial, implementer, "## DONE implementation\n").await;
    let reviewing = status(&f, &initial.orchestration_id);
    assert_eq!(reviewing.state, "reviewing");
    let mut total = 0;
    paint(&f, implementer, &mut total, APPROVAL_SCREEN);
    assert!(approval_open(&f, implementer));
    advance(
        &f,
        &reviewing,
        reviewing.review_session_id,
        "verdict: pass\n## DONE review\n",
    )
    .await;
    assert_eq!(status(&f, &initial.orchestration_id).state, "implementing");
    let proceed = "passed. Continue with the next C";
    let held = |f: &Fixture| {
        f.program
            .store
            .load()
            .unwrap()
            .0
            .into_iter()
            .find(|file| file.orchestration_id == initial.orchestration_id)
            .unwrap()
            .held_input
    };
    assert_eq!(
        typed(&f, implementer, proceed),
        0,
        "nothing may reach the prompt"
    );
    assert!(
        held(&f).contains_key(IMPLEMENTATION),
        "kept in the relay record, so a Hub restart does not lose it"
    );
    f.program
        .poll(Timestamp::now(), TaskCancellation::default())
        .await
        .unwrap();
    assert_eq!(typed(&f, implementer, proceed), 0);
    assert!(approval_open(&f, implementer));
    close_approval(&f, implementer, &mut total);
    f.program
        .poll(Timestamp::now(), TaskCancellation::default())
        .await
        .unwrap();
    assert_eq!(typed(&f, implementer, proceed), 1, "typed once it can be");
    assert!(held(&f).is_empty());
    assert!(board_text(&f, &initial).contains("held instruction typed"));
}

fn registered_providers() -> crate::orchestration::child_options::RegisteredProviders {
    use crate::proto::provider::{Definition, HeadlessDefinition, LaunchDefinition};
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
    crate::orchestration::child_options::RegisteredProviders::from_registry(&Registry::build(
        Layers {
            embedded: Some(embedded_definitions().unwrap()),
            user: Some(vec![
                definition("fixture-headless", true),
                definition("fixture-plain", false),
            ]),
            ..Default::default()
        },
        &default_adapters(),
    ))
}
fn relay_roles(provider: &str, mode: &str) -> BTreeMap<String, Role> {
    [IMPLEMENTATION, REVIEW]
        .into_iter()
        .map(|role| {
            (
                role.to_owned(),
                Role {
                    provider: provider.into(),
                    model: "synthetic".into(),
                    execution_mode: mode.into(),
                    ..Default::default()
                },
            )
        })
        .collect()
}
#[test]
fn relay_accepts_registered_providers_by_the_same_rule_as_orchestrate_spawn() {
    let providers = registered_providers();
    let cfg = Config::default();
    // A registered provider with its own headless definition runs headless.
    let roles = validate_roles(
        relay_roles("fixture-headless", "headless"),
        &cfg,
        &providers,
    )
    .unwrap();
    assert_eq!(roles[IMPLEMENTATION].execution_mode, "headless");
    // Without one, headless is refused and auto falls back to interactive.
    let error = validate_roles(relay_roles("fixture-plain", "headless"), &cfg, &providers)
        .err()
        .unwrap();
    assert_eq!(error.code, "relay_execution_mode");
    let roles = validate_roles(relay_roles("fixture-plain", "auto"), &cfg, &providers).unwrap();
    assert_eq!(roles[IMPLEMENTATION].execution_mode, "interactive");
    // Built-ins are unchanged.
    assert!(validate_roles(relay_roles("claude", "headless"), &cfg, &providers).is_ok());
}
#[test]
fn relay_refuses_an_unknown_provider_and_lists_the_accepted_ones() {
    let providers = registered_providers();
    let error = validate_roles(relay_roles("nope", "auto"), &Config::default(), &providers)
        .err()
        .unwrap();
    assert_eq!(error.code, "relay_roles_missing");
    assert!(
        error.detail.contains(
            "valid providers are: claude, codex, copilot, cursor-agent, opencode, grok, command-code, fixture-headless, fixture-plain"
        ),
        "{}",
        error.detail
    );
    // Without registry knowledge the registered ids are refused too.
    let none = crate::orchestration::child_options::RegisteredProviders::default();
    assert!(
        validate_roles(
            relay_roles("fixture-headless", "auto"),
            &Config::default(),
            &none
        )
        .is_err()
    );
}

fn tune(f: &Fixture, change: impl FnOnce(&mut config::OrchestrationConfig)) {
    let mut cfg = f.config.snapshot().unwrap();
    change(&mut cfg.config.orchestration);
    f.config
        .publish_then_persist_legacy(cfg.revision, cfg.config)
        .unwrap();
}
async fn start_as(
    f: &Fixture,
    scoped: bool,
    body: RelayStartRequest,
) -> Result<(proto::RelayStatus, String), RelayError> {
    let at = Timestamp::now();
    if scoped {
        f.program
            .start_relay(f.parent, body, at, TaskCancellation::default())
            .await
    } else {
        f.program
            .start_relay(f.parent.session, body, at, TaskCancellation::default())
            .await
    }
}
/// Waits for the one pending confirmation of a relay and answers it.
async fn answer_relay_confirmation(
    f: &Fixture,
    approved: bool,
    dashboard: bool,
) -> Vec<RelayRoleDisclosure> {
    answer_with_ack(f, approved, dashboard, |listed| {
        Some(proto::core::relay_plan_ack(listed))
    })
    .await
    .unwrap()
}
/// Answers the pending relay confirmation, echoing whatever fingerprint `ack`
/// makes of the plan shown; the Hub may refuse the answer itself.
async fn answer_with_ack(
    f: &Fixture,
    approved: bool,
    dashboard: bool,
    ack: impl FnOnce(&[RelayRoleDisclosure]) -> Option<String>,
) -> Result<Vec<RelayRoleDisclosure>, SessionError> {
    let pending = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(p) = f.core.pending().into_iter().next() {
                break p;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the relay start put up no confirmation");
    let listed = pending.body.request().relay_gate.clone();
    let mut proof = VerifiedConfirmationRequest::after_server_authentication(f.core.auth_epoch());
    if dashboard {
        proof = proof.with_ui_origin(Some(VerifiedUiOrigin::after_server_verification(
            f.core.auth_epoch(),
        )));
    }
    let decision = f.core.clone().accept_decision(
        SpawnConfirmationResponse {
            confirmation_id: pending.id,
            approved,
            relay_plan_ack: ack(&listed),
            ..Default::default()
        },
        proof,
        Timestamp::now(),
    )?;
    let future = decision.run(TaskCancellation::default()).unwrap();
    tokio::spawn(future).await.unwrap();
    Ok(listed)
}
fn start_in_background(
    f: &Fixture,
    name: &str,
) -> tokio::task::JoinHandle<Result<(proto::RelayStatus, String), RelayError>> {
    let program = f.program.clone();
    let binding = f.parent;
    let body = request(f, name, false, false);
    tokio::spawn(async move {
        program
            .start_relay(binding, body, Timestamp::now(), TaskCancellation::default())
            .await
    })
}
#[tokio::test]
async fn a_relay_an_ai_starts_waits_for_the_dashboard_and_starts_once_approved() {
    let f = fixture(8).await;
    let started = start_in_background(&f, "approve");
    let listed = answer_relay_confirmation(&f, true, true).await;
    // The whole plan, with the tier each role really runs at.
    assert_eq!(
        listed.iter().map(|r| r.role.as_str()).collect::<Vec<_>>(),
        ["implementation", "review"]
    );
    assert!(
        listed
            .iter()
            .all(|r| r.provider == "codex" && r.tier == "full" && r.dangerous)
    );
    let parent_cwd = f.core.details(f.parent.session).unwrap().snapshot.cwd;
    assert!(listed.iter().all(|r| r.folder == parent_cwd));
    let (status, _) = started.await.unwrap().unwrap();
    assert!(status.implementation_session_id > 0);
    // Nothing is confirmed a second time for the children.
    assert!(f.core.pending().is_empty());
}
#[tokio::test]
async fn a_refused_relay_does_not_start_and_the_conductor_is_told() {
    let f = fixture(8).await;
    let started = start_in_background(&f, "deny");
    answer_relay_confirmation(&f, false, true).await;
    let error = started.await.unwrap().err().unwrap();
    assert_eq!((error.status, error.code.as_str()), (403, "relay_refused"));
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
    assert!(f.program.list(f.parent.session).unwrap().is_empty());
}
#[tokio::test]
async fn a_relay_nobody_answers_does_not_start() {
    let f = fixture(8).await;
    f.program
        .confirm_timeout_ms
        .store(50, std::sync::atomic::Ordering::Relaxed);
    let error = start_as(&f, true, request(&f, "timeout", false, false))
        .await
        .err()
        .unwrap();
    assert_eq!(
        (error.status, error.code.as_str()),
        (408, "relay_confirmation_timeout")
    );
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
    // The card leaves the dashboard and gives its slot back.
    assert!(f.core.pending().is_empty());
    assert!(
        f.program.reserve(f.parent.session, 8).is_ok(),
        "the confirmation slot was not released"
    );
    assert!(f.program.list(f.parent.session).unwrap().is_empty());
}
#[tokio::test]
async fn an_approval_without_the_dashboards_proof_does_not_start_a_relay() {
    let f = fixture(8).await;
    let started = start_in_background(&f, "token-only");
    answer_relay_confirmation(&f, true, false).await;
    let error = started.await.unwrap().err().unwrap();
    assert_eq!(
        (error.status, error.code.as_str()),
        (403, "relay_needs_dashboard")
    );
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
}
#[tokio::test]
async fn confirmation_off_and_a_dashboard_start_need_no_approval() {
    let f = fixture(8).await;
    // A person starting it from the relay dialog is the approval.
    start_as(&f, false, request(&f, "dashboard", false, false))
        .await
        .unwrap();
    assert!(f.core.pending().is_empty());
    // A person who turned confirmations off asked for this.
    tune(&f, |o| o.spawn_confirm_mode = "off".into());
    start_as(&f, true, request(&f, "scoped-off", false, false))
        .await
        .unwrap();
}
#[tokio::test]
async fn a_child_outside_what_was_approved_is_refused() {
    let f = fixture(8).await;
    let cwd = f.paths.root().to_string_lossy().into_owned();
    let approved = |role: &str, provider: &str, tier: &str, folder: &str| RelayRoleDisclosure {
        role: role.into(),
        provider: provider.into(),
        tier: tier.into(),
        folder: folder.into(),
        dangerous: tier == "full",
        ..Default::default()
    };
    let settings = |provider: &str, preset: &str| Role {
        provider: provider.into(),
        permission_preset: preset.into(),
        ..Default::default()
    };
    let run = |roles: Vec<RelayRoleDisclosure>, child_cwd: &str| {
        let approval = if roles.is_empty() {
            RelayApproval::Person
        } else {
            RelayApproval::Plan(roles)
        };
        lock(&f.program.approvals).insert("approval-synthetic".into(), approval);
        Run::new(
            RelayFile {
                orchestration_id: "approval-synthetic".into(),
                child_cwd: child_cwd.into(),
                ..Default::default()
            },
            Timestamp::now(),
        )
    };
    let check = |run: &Run, role: &str, settings: &Role| {
        f.program.check_approved_child(run, role, settings)
    };
    // Within the list: the same role, provider, tier and folder.
    let bounded = run(
        vec![approved("implementation", "codex", "bounded", &cwd)],
        &cwd,
    );
    assert!(check(&bounded, "implementation", &settings("codex", "bounded")).is_ok());
    assert!(check(&bounded, "implementation", &settings("codex", "attended")).is_ok());
    // A higher tier than approved (an escalation) is refused.
    for preset in ["full", ""] {
        let error = check(&bounded, "implementation", &settings("codex", preset)).unwrap_err();
        assert_eq!(error.code, "relay_child_not_approved", "{preset:?}");
    }
    // A role, a provider or a folder that was not listed is refused.
    assert!(check(&bounded, "review", &settings("codex", "bounded")).is_err());
    assert!(check(&bounded, "implementation", &settings("claude", "bounded")).is_err());
    let elsewhere = run(
        vec![approved("implementation", "codex", "bounded", &cwd)],
        "elsewhere-synthetic",
    );
    assert!(check(&elsewhere, "implementation", &settings("codex", "bounded")).is_err());
    // A relay a person started from the dashboard has no list to check.
    let human = run(Vec::new(), "anywhere");
    assert!(check(&human, "implementation", &settings("codex", "full")).is_ok());
}
#[tokio::test]
async fn relay_from_a_session_credential_with_a_tier_ceiling_still_asks() {
    let f = fixture(8).await;
    tune(&f, |o| o.child_permission_default = "bounded".into());
    let mut quiet = request(&f, "ceiling-quiet", false, false);
    quiet.acknowledge_child_full_bypass = false;
    let program = f.program.clone();
    let binding = f.parent;
    let started = tokio::spawn(async move {
        program
            .start_relay(
                binding,
                quiet,
                Timestamp::now(),
                TaskCancellation::default(),
            )
            .await
    });
    // Nothing runs above bounded, and it is shown as such, not as dangerous.
    let listed = answer_relay_confirmation(&f, true, true).await;
    assert!(listed.iter().all(|r| r.tier == "bounded" && !r.dangerous));
    started.await.unwrap().unwrap();
}
#[tokio::test]
async fn relay_refuses_a_permission_preset_the_schema_does_not_know() {
    let f = fixture(4).await;
    for bad in ["yolo", "FULL", "full;", "bounded "] {
        let mut body = request(&f, "unknown-preset", false, false);
        for role in body.roles.values_mut().flatten() {
            role.permission_preset = bad.into();
        }
        let result = start_as(&f, false, body).await;
        // Only surrounding spaces are tolerated (they are trimmed).
        if bad == "bounded " {
            assert!(result.is_ok(), "{bad:?}");
            continue;
        }
        let error = result
            .err()
            .unwrap_or_else(|| panic!("{bad:?} was accepted"));
        assert_eq!(
            (error.status, error.code.as_str()),
            (400, "bad_request"),
            "{bad:?}"
        );
    }
}
#[tokio::test]
async fn a_human_only_session_cannot_resume_a_relay() {
    use crate::proto::provider::{Definition, LaunchDefinition};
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
    let f = fixture_with(4, vec![person]).await;
    let session = f
        .core
        .register(
            RegisterRequest {
                message: proto::Message {
                    provider: "fixture-person".into(),
                    model: "synthetic".into(),
                    cwd: f.paths.root().to_string_lossy().into_owned(),
                    started_at: "2026-10-05T00:00:01Z".into(),
                    pid: 8,
                    cols: 100,
                    rows: 30,
                    ..Default::default()
                },
                spawn_proof: None,
            },
            WrapperConnectionId(2),
            Timestamp::now(),
        )
        .await
        .unwrap()
        .binding;
    let error = f
        .program
        .resume_relay(
            session.session,
            "",
            Timestamp::now(),
            TaskCancellation::default(),
        )
        .await
        .err()
        .unwrap();
    assert_eq!(
        (error.status, error.code.as_str()),
        (403, "automation_refused")
    );
}

#[test]
fn relay_refuses_an_acp_provider_as_a_role() {
    use crate::proto::provider::{Definition, LaunchDefinition};
    let acp = Definition {
        schema_version: 1,
        id: "fixture-acp".into(),
        display_name: "Fixture ACP".into(),
        connection: "acp".into(),
        launch: Some(LaunchDefinition {
            executable: "fixture-acp-bin".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    // A terminal provider declared `human_only` is refused the same way, with
    // its own reason.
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
    let providers =
        crate::orchestration::child_options::RegisteredProviders::from_registry(&Registry::build(
            Layers {
                embedded: Some(embedded_definitions().unwrap()),
                user: Some(vec![acp, person]),
                ..Default::default()
            },
            &default_adapters(),
        ));
    assert!(providers.is_human_only("fixture-acp"));
    assert!(providers.is_human_only("fixture-person"));
    assert!(!providers.is_valid("fixture-person"));
    for (id, reason) in [
        ("fixture-acp", crate::profile::declared::ACP_HUMAN_ONLY),
        ("fixture-person", crate::profile::declared::HUMAN_ONLY),
    ] {
        let error = validate_roles(relay_roles(id, "auto"), &Config::default(), &providers)
            .err()
            .unwrap();
        assert_eq!(
            (error.status, error.code.as_str()),
            (403, "automation_refused"),
            "{id}"
        );
        assert_eq!(error.detail, reason, "{id}");
    }
}
#[tokio::test]
async fn an_approval_that_does_not_carry_the_displayed_plan_is_refused() {
    for ack in [None, Some("0".repeat(64))] {
        let f = fixture(8).await;
        let started = start_in_background(&f, "no-ack");
        let answered = answer_with_ack(&f, true, true, |_| ack).await;
        assert!(
            matches!(&answered, Err(SessionError::InvalidRequest(d)) if d.starts_with("relay_plan_mismatch")),
            "{answered:?}"
        );
        // Still pending: the right answer then starts it.
        answer_relay_confirmation(&f, true, true).await;
        started.await.unwrap().unwrap();
    }
}
#[tokio::test]
async fn a_relay_without_a_hub_held_approval_is_refused_and_resume_asks_again() {
    let f = fixture(8).await;
    let cwd = f.paths.root().to_string_lossy().into_owned();
    let run = Run::new(
        RelayFile {
            orchestration_id: "after-restart".into(),
            child_cwd: cwd,
            ..Default::default()
        },
        Timestamp::now(),
    );
    let settings = Role {
        provider: "codex".into(),
        permission_preset: "bounded".into(),
        ..Default::default()
    };
    // Nothing is held for it (a restart, or an edited relay.json): not "no limit".
    let error = f
        .program
        .check_approved_child(&run, "implementation", &settings)
        .unwrap_err();
    assert_eq!(
        (error.status, error.code.as_str()),
        (503, "relay_approval_required")
    );
}
#[tokio::test]
async fn a_review_spawned_after_the_tier_was_raised_is_refused_through_the_real_spawn_path() {
    let f = fixture(8).await;
    tune(&f, |o| o.child_permission_default = "bounded".into());
    let started = start_in_background(&f, "raised");
    let listed = answer_relay_confirmation(&f, true, true).await;
    assert!(listed.iter().all(|r| r.tier == "bounded"));
    let (status, _) = started.await.unwrap().unwrap();
    let starts_before = f.io.starts.load(Ordering::SeqCst);
    // After the approval the default becomes full: the review would now run
    // above what the person approved.
    tune(&f, |o| o.child_permission_default = "full".into());
    progress(
        &f,
        &status,
        status.implementation_session_id,
        "## DONE implementation final=true\n",
    );
    let outcome = f
        .program
        .child_progress(
            &status.orchestration_id,
            LiveSessionId(status.implementation_session_id),
            "## DONE implementation final=true\n",
            Timestamp::now(),
            TaskCancellation::default(),
        )
        .await;
    let after = self::status(&f, &status.orchestration_id);
    // No review child was started, and the relay stopped with the spawn error.
    assert_eq!(
        f.io.starts.load(Ordering::SeqCst),
        starts_before,
        "{outcome:?}"
    );
    assert_eq!(after.review_session_id, 0);
    assert_eq!(after.state, "stopped");
    assert_eq!(after.reason, "spawn_error");
}
#[tokio::test]
async fn the_confirmation_slot_is_given_back_before_the_relay_reserves_its_own() {
    // Two children is the least a relay needs; the dialog's own slot must not
    // count against it.
    let f = fixture(2).await;
    let started = start_in_background(&f, "tight");
    answer_relay_confirmation(&f, true, true).await;
    started.await.unwrap().unwrap();
}
#[tokio::test]
async fn a_relay_in_the_home_folder_is_refused_before_anything_is_shown() {
    let f = fixture(8).await;
    // If the refusal were missing this would wait for a dashboard: fail fast instead.
    f.program
        .confirm_timeout_ms
        .store(200, std::sync::atomic::Ordering::Relaxed);
    let home = f.paths.root().join("users").join("home");
    std::fs::create_dir_all(&home).unwrap();
    let parent = f
        .core
        .register(
            RegisterRequest {
                message: proto::Message {
                    provider: "codex".into(),
                    model: "synthetic".into(),
                    cwd: home.to_string_lossy().into_owned(),
                    started_at: "2026-10-05T00:00:02Z".into(),
                    pid: 9,
                    cols: 100,
                    rows: 30,
                    ..Default::default()
                },
                spawn_proof: None,
            },
            WrapperConnectionId(3),
            Timestamp::now(),
        )
        .await
        .unwrap()
        .binding;
    let mut body = request(&f, "home", false, false);
    let plan = home.join("plan.md");
    std::fs::write(&plan, "# Synthetic plan\nC1\n").unwrap();
    body.plan_path = plan.to_string_lossy().into_owned();
    let error = f
        .program
        .start_relay(parent, body, Timestamp::now(), TaskCancellation::default())
        .await
        .err()
        .unwrap();
    assert_eq!(error.status, 400, "{error}");
    assert!(f.core.pending().is_empty());
    assert_eq!(f.io.starts.load(Ordering::SeqCst), 0);
}
#[tokio::test]
async fn a_registered_ai_cli_is_shown_as_deciding_its_own_tier_and_dangerous_when_its_arguments_bypass()
 {
    use crate::proto::provider::{Definition, LaunchDefinition};
    let definition = |id: &str, args: &[&str]| Definition {
        schema_version: 1,
        id: id.into(),
        display_name: id.into(),
        launch: Some(LaunchDefinition {
            executable: format!("{id}-bin"),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            ..Default::default()
        }),
        ..Default::default()
    };
    for (provider, dangerous) in [("fixture-yolo", true), ("fixture-plain", false)] {
        let f = fixture_with(
            8,
            vec![
                definition("fixture-yolo", &["--yolo"]),
                definition("fixture-plain", &[]),
            ],
        )
        .await;
        let mut body = request(&f, provider, false, false);
        for role in body.roles.values_mut().flatten() {
            role.provider = provider.into();
        }
        let program = f.program.clone();
        let binding = f.parent;
        let started = tokio::spawn(async move {
            program
                .start_relay(binding, body, Timestamp::now(), TaskCancellation::default())
                .await
        });
        let listed = answer_relay_confirmation(&f, true, true).await;
        assert!(!listed.is_empty());
        assert!(
            listed
                .iter()
                .all(|r| r.own_args && r.dangerous == dangerous),
            "{provider}: {listed:?}"
        );
        let _ = started.await;
    }
}
#[tokio::test]
async fn resume_after_a_restart_asks_the_dashboard_again_and_a_refusal_stops_it() {
    let f = fixture(8).await;
    let initial = start(&f, "restart-ask", false, false).await;
    f.program
        .stop_relay(
            f.parent.session,
            &initial.orchestration_id,
            Timestamp::now(),
        )
        .await
        .unwrap();
    let handle = lock(&f.program.state).runs[&initial.orchestration_id].clone();
    handle.lock().await.file.reason = "timeout".into();
    // A restart drops what the Hub held.
    lock(&f.program.approvals).clear();
    let program = f.program.clone();
    let parent = f.parent.session;
    let id = initial.orchestration_id.clone();
    let resumed = tokio::spawn(async move {
        program
            .resume_relay(parent, &id, Timestamp::now(), TaskCancellation::default())
            .await
    });
    let listed = answer_relay_confirmation(&f, false, true).await;
    assert!(!listed.is_empty());
    let error = resumed.await.unwrap().err().unwrap();
    assert_eq!((error.status, error.code.as_str()), (403, "relay_refused"));
}
#[tokio::test]
async fn a_relay_child_is_not_launched_in_a_folder_the_spawn_refusals_would_stop() {
    let f = fixture(8).await;
    let home = f.paths.root().join("users").join("home");
    std::fs::create_dir_all(&home).unwrap();
    let initial = start(&f, "moved-cwd", false, false).await;
    let starts_before = f.io.starts.load(Ordering::SeqCst);
    // The run's folder is now one a spawn-child would never accept (home).
    let handle = lock(&f.program.state).runs[&initial.orchestration_id].clone();
    handle.lock().await.file.child_cwd = home.to_string_lossy().into_owned();
    let _ = f
        .program
        .child_progress(
            &initial.orchestration_id,
            LiveSessionId(initial.implementation_session_id),
            "## DONE implementation final=true\n",
            Timestamp::now(),
            TaskCancellation::default(),
        )
        .await;
    assert_eq!(f.io.starts.load(Ordering::SeqCst), starts_before);
    assert_eq!(status(&f, &initial.orchestration_id).review_session_id, 0);
}
/// The confirmation's slot is released before the waiting relay is woken: with
/// the "closed" broadcast held back, the relay's own two-slot reservation still
/// finds the limit free.
#[tokio::test]
async fn the_confirmation_slot_is_free_before_the_relay_is_woken() {
    let f = fixture(2).await;
    f.io.closed_delay_ms.store(400, Ordering::SeqCst);
    let started = start_in_background(&f, "race");
    answer_relay_confirmation(&f, true, true).await;
    started.await.unwrap().unwrap();
}
