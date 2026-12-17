use super::*;
use crate::{config::RuntimePaths, terminal::journal::JournalOptions};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

type SnapshotHook = Arc<dyn Fn() + Send + Sync>;
#[derive(Default)]
struct Executor {
    snapshot_fails: AtomicBool,
    refusal_fails: AtomicBool,
    forget_permission: AtomicBool,
    pause_spawn: AtomicBool,
    snapshots: AtomicUsize,
    spawns: AtomicUsize,
    refusals: AtomicUsize,
    notifications: AtomicUsize,
    entered: Notify,
    parent_seen: Mutex<Option<SessionBinding>>,
    subscription_seen: Mutex<Option<String>>,
    snapshot_hook: Mutex<Option<SnapshotHook>>,
}
impl ConfirmationExecutor for Executor {
    fn presentation(&self) -> Result<ConfirmationPresentation, SessionError> {
        self.snapshots.fetch_add(1, Ordering::SeqCst);
        let hook = lock(&self.snapshot_hook).take();
        if let Some(hook) = hook {
            hook();
        }
        if self.snapshot_fails.load(Ordering::SeqCst) {
            return Err(SessionError::Transport(
                "synthetic snapshot unavailable".into(),
            ));
        }
        let mut config = config::Config::default();
        config
            .user_prefs
            .spawn
            .role_permission
            .insert("worker".into(), "bounded".into());
        if self.forget_permission.load(Ordering::SeqCst) {
            config.user_prefs.spawn.role_permission.clear();
        }
        let profile = |id: &str, enabled: Option<bool>| config::SubscriptionProfile {
            id: id.into(),
            enabled,
            ..Default::default()
        };
        config.subscriptions.insert(
            "codex".into(),
            vec![
                profile("work", None),
                profile("personal", Some(true)),
                profile("paused", Some(false)),
            ],
        );
        config
            .subscriptions
            .insert("claude".into(), vec![profile("other", None)]);
        Ok(ConfirmationPresentation {
            config,
            trust_grant_providers: vec!["synthetic-trust-provider".into()],
            child_providers: Default::default(),
            billing: Default::default(),
        })
    }
    fn spawn<'a>(
        &'a self,
        request: ConfirmedChildRequest,
        cancel: TaskCancellation,
    ) -> CoreFuture<'a, Result<ChildSpawnResult, SessionError>> {
        Box::pin(async move {
            self.spawns.fetch_add(1, Ordering::SeqCst);
            *lock(&self.parent_seen) = Some(request.parent);
            *lock(&self.subscription_seen) =
                Some(request.body.request().subscription_profile_id.clone());
            self.entered.notify_one();
            if self.pause_spawn.load(Ordering::SeqCst) {
                cancel.token().cancelled().await;
                return Err(SessionError::Cancelled);
            }
            Err(SessionError::Transport(
                "synthetic preparation failed".into(),
            ))
        })
    }
    fn record_refusal<'a>(
        &'a self,
        _: &'a PendingSpawnConfirmation,
        _: TaskCancellation,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async move {
            self.refusals.fetch_add(1, Ordering::SeqCst);
            if self.refusal_fails.load(Ordering::SeqCst) {
                Err(SessionError::Transport(
                    "synthetic board write failed".into(),
                ))
            } else {
                Ok(())
            }
        })
    }
    fn notify_waiter_gone<'a>(
        &'a self,
        _: &'a PendingSpawnConfirmation,
        _: &'a Result<ChildSpawnResult, SessionError>,
        _: TaskCancellation,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async move {
            self.notifications.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    }
}
#[derive(Default)]
struct Sink {
    messages: Mutex<Vec<proto::Message>>,
}
impl CoreEffectSink for Sink {
    fn apply<'a>(&'a self, effects: CoreEffects) -> CoreFuture<'a, Result<(), CoreEffectFailure>> {
        Box::pin(async move {
            for effect in effects.0 {
                match effect {
                    CoreEffect::SendUi { message, .. }
                    | CoreEffect::SendUiBestEffort { message, .. } => {
                        lock(&self.messages).push(message);
                    }
                    CoreEffect::Broadcast(_) => panic!("unrouted confirmation broadcast"),
                    _ => {}
                }
            }
            Ok(())
        })
    }
}
struct NoTransport;
impl WrapperTransport for NoTransport {
    fn send<'a>(
        &'a self,
        _: SessionBinding,
        _: proto::Message,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async { Err(SessionError::Transport("no synthetic transport".into())) })
    }
}
struct NoSpawner;
impl WrappedSessionSpawner for NoSpawner {
    fn spawn_and_wait<'a>(
        &'a self,
        _: WrappedSpawnSpec,
        _: Duration,
        _: &'a HttpWaitCancellation,
    ) -> CoreFuture<'a, SpawnWaitOutcome> {
        Box::pin(async { SpawnWaitOutcome::Failed("no synthetic wrapper launcher".into()) })
    }
}
struct Fixture {
    engine: Arc<SessionEngine>,
    executor: Arc<Executor>,
    sink: Arc<Sink>,
    parent: SessionBinding,
    warnings: Arc<AtomicUsize>,
    // Last: fields drop in this order, and on Windows the folder cannot be
    // removed while a field above still holds a file inside it.
    _root: tempfile::TempDir,
    _installed: tempfile::TempDir,
}
fn now() -> Timestamp {
    Timestamp::UNIX_EPOCH + Duration::from_secs(100)
}
async fn fixture(available: bool) -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let installed = tempfile::tempdir().unwrap();
    let paths = RuntimePaths::trial(root.path(), 49129, installed.path()).unwrap();
    let journal = Arc::new(SessionJournal::new(paths, None, JournalOptions::default()));
    let executor = Arc::new(Executor::default());
    let sink = Arc::new(Sink::default());
    let warnings = Arc::new(AtomicUsize::new(0));
    let observed_warnings = warnings.clone();
    let engine = Arc::new(SessionEngine::new(
        EngineOptions {
            confirmation_executor: available
                .then(|| executor.clone() as Arc<dyn ConfirmationExecutor>),
            warning: Arc::new(move |_, _| {
                observed_warnings.fetch_add(1, Ordering::SeqCst);
            }),
            ..Default::default()
        },
        journal,
        Arc::new(NoTransport),
        sink.clone(),
        Arc::new(NoSpawner),
        CoreEventBus::new(32).unwrap(),
    ));
    let registration = engine
        .register(
            RegisterRequest {
                message: proto::Message {
                    provider: "codex".into(),
                    cwd: root.path().to_string_lossy().into_owned(),
                    pid: 17,
                    ..Default::default()
                },
                spawn_proof: None,
            },
            WrapperConnectionId(1),
            now(),
        )
        .await
        .unwrap();
    let parent = registration.binding;
    drop(registration.after_registered);
    let ui = UiBinding {
        connection: UiConnectionId(1),
        auth_epoch: engine.auth_epoch(),
    };
    engine.attach_ui(ui, None, None).unwrap();
    assert!(engine.finish_ui_priming(ui).unwrap().0.is_empty());
    Fixture {
        _root: root,
        _installed: installed,
        engine,
        executor,
        sink,
        parent,
        warnings,
    }
}
fn request(parent: LiveSessionId, role: &str) -> ConfirmationRequest {
    ConfirmationRequest {
        parent,
        requested_provider: "codex".into(),
        requested_at: now(),
        body: ResolvedChildSpawn::from_request(
            ChildSpawnRequest {
                role: role.into(),
                provider: "codex".into(),
                model: "synthetic".into(),
                cwd: "synthetic-project".into(),
                initial_prompt: "owned fixture".into(),
                effort: "high".into(),
                ..Default::default()
            },
            None,
            InternalSpawnGrants::default(),
        )
        .unwrap(),
    }
}
fn register(f: &Fixture, role: &str) -> ConfirmationRegistration {
    SpawnConfirmations::register(f.engine.as_ref(), request(f.parent.session, role)).unwrap()
}
fn response(id: &SpawnConfirmationId, approved: bool) -> SpawnConfirmationResponse {
    SpawnConfirmationResponse {
        confirmation_id: id.clone(),
        approved,
        ..Default::default()
    }
}
/// A decision sent from the dashboard (with its proof). A child at the
/// default tier runs with full access, which only such a decision approves.
fn dashboard(f: &Fixture) -> VerifiedConfirmationRequest {
    VerifiedConfirmationRequest::after_server_authentication(f.engine.auth_epoch()).with_ui_origin(
        Some(VerifiedUiOrigin::after_server_verification(
            f.engine.auth_epoch(),
        )),
    )
}
fn accept(f: &Fixture, id: &SpawnConfirmationId, approved: bool) -> Box<dyn AcceptedSpawnDecision> {
    f.engine
        .clone()
        .accept_decision(response(id, approved), dashboard(f), now())
        .unwrap()
}
fn messages(effects: &CoreEffects) -> Vec<&proto::Message> {
    effects
        .0
        .iter()
        .map(|effect| match effect {
            CoreEffect::SendUiBestEffort { message, .. } => message,
            _ => panic!("unexpected confirmation effect"),
        })
        .collect()
}
// Followups stage 0: a child that would run with full access or without a
// screen is approved only by a decision carrying the dashboard's proof. The Hub
// token alone gets 403 and the confirmation stays pending; a refusal and an
// attended child need no proof.
#[tokio::test]
async fn stage0_full_access_or_headless_children_need_the_dashboards_proof() {
    let f = fixture(true).await;
    let pending = register(&f, "worker");
    let id = pending.pending.id.clone();
    let token_only =
        || VerifiedConfirmationRequest::after_server_authentication(f.engine.auth_epoch());
    let decided = |preset: Option<&str>, mode: Option<&str>| SpawnConfirmationResponse {
        permission_preset: preset.map(Into::into),
        execution_mode: mode.map(Into::into),
        ..response(&id, true)
    };
    for (preset, mode) in [
        (None, None),
        (Some("full"), None),
        (Some("attended"), Some("headless")),
    ] {
        let refused = f
            .engine
            .clone()
            .accept_decision(decided(preset, mode), token_only(), now());
        match refused {
            Err(SessionError::ChildLaunch { status, code, .. }) => {
                assert_eq!(
                    (status, code.as_str()),
                    (403, "human_confirmation_required")
                )
            }
            other => panic!("{preset:?} {mode:?}: {:?}", other.err()),
        }
        assert_eq!(f.engine.pending().len(), 1, "{preset:?} {mode:?}");
    }
    assert_eq!(f.executor.spawns.load(Ordering::SeqCst), 0);
    // An attended child, or a refusal, is answered with the token alone.
    assert!(
        f.engine
            .clone()
            .accept_decision(decided(Some("attended"), None), token_only(), now())
            .is_ok()
    );
    let f = fixture(true).await;
    let pending = register(&f, "worker");
    assert!(
        f.engine
            .clone()
            .accept_decision(response(&pending.pending.id, false), token_only(), now())
            .is_ok()
    );
    // The dashboard's proof approves the full-access child.
    let f = fixture(true).await;
    let pending = register(&f, "worker");
    assert!(
        f.engine
            .clone()
            .accept_decision(response(&pending.pending.id, true), dashboard(&f), now())
            .is_ok()
    );
}
async fn wait(waiter: Box<dyn ConfirmationWaiter>) -> ConfirmationWaitOutcome {
    tokio::time::timeout(
        Duration::from_secs(2),
        waiter.wait(HttpWaitCancellation::default()),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn absent_executor_or_snapshot_fails_before_confirmation_capacity_or_publication() {
    for available in [false, true] {
        let f = fixture(available).await;
        f.executor.snapshot_fails.store(true, Ordering::SeqCst);
        assert!(matches!(
            SpawnConfirmations::register(f.engine.as_ref(), request(f.parent.session, "worker")),
            Err(AdmissionError::Unavailable)
        ));
        assert!(f.engine.pending().is_empty());
        assert_eq!(lock(&f.engine.state).next_confirmation, 0);
        assert!(
            lock(&f.engine.state)
                .admission
                .reserve_confirmation(f.parent.session, 256, None)
                .is_ok()
        );
        assert_eq!(f.warnings.load(Ordering::SeqCst), 1);
        assert!(lock(&f.sink.messages).is_empty());
    }
}
#[tokio::test]
async fn registration_uses_live_disclosure_and_negative_logical_millisecond_floor() {
    let f = fixture(true).await;
    let weak = Arc::downgrade(&f.engine);
    *lock(&f.executor.snapshot_hook) = Some(Arc::new(move || {
        assert!(weak.upgrade().unwrap().state.try_lock().is_ok());
    }));
    let mut req = request(f.parent.session, "worker");
    req.requested_at = Timestamp::from_unix(-1, 999_999_999).unwrap();
    let r = SpawnConfirmations::register(f.engine.as_ref(), req).unwrap();
    assert_eq!(r.pending.id.0, "sc--1-1");
    let wire = messages(&r.effects)[0];
    assert_eq!(wire.r#type, "spawn_confirmation_requested");
    assert_eq!(wire.spawn_requested_at_ms, -1);
    assert!(wire.remember_permission);
    assert_eq!(wire.trust_grant_providers, ["synthetic-trust-provider"]);
    assert!(!wire.spawn_child_approval.is_empty());
    assert!(
        f.engine
            .admission_matches(&r.pending.admission, f.parent.session, 1)
    );
}
/// The dialog is published before anyone approves, from the AI's autonomous
/// request. It must still disclose the launch the approval starts: a
/// registered CLI's bypassPermissions is risk-confirmed there (with
/// `child_full_bypass` on), so the dialog shows the high-risk warning too.
#[tokio::test]
async fn the_requested_dialog_discloses_the_risk_confirmation_of_the_approved_launch() {
    let f = fixture(true).await;
    let provider = "synthetic-registered";
    let mut req = request(f.parent.session, "worker");
    req.requested_provider = provider.into();
    let mut body = req.body.request().clone();
    body.provider = provider.into();
    body.effort.clear();
    body.permission_mode = "bypassPermissions".into();
    req.body =
        ResolvedChildSpawn::from_request(body, None, InternalSpawnGrants::default()).unwrap();
    assert!(!req.body.origin().is_human());
    let r = SpawnConfirmations::register(f.engine.as_ref(), req).unwrap();
    let wire = messages(&r.effects)[0];
    let presentation = f.executor.presentation().unwrap();
    assert!(
        presentation
            .config
            .orchestration
            .child_full_bypass_enabled()
    );
    let disclosed = wire.spawn_child_approval[provider]
        .as_ref()
        .expect("registered provider disclosed")[""]
        .risk_confirmed;
    assert!(disclosed);
    let launched = child_options::prepare_with(
        r.pending
            .body
            .clone()
            .approve(
                &response(&r.pending.id, true),
                VerifiedConfirmationRequest::after_server_authentication(f.engine.auth_epoch()),
            )
            .unwrap(),
        &presentation.config,
        &presentation.child_providers,
    )
    .unwrap();
    assert_eq!(launched.request().risk_confirmed, disclosed);
}
#[tokio::test]
async fn replacement_orders_close_before_request_and_completes_unstarted_waiter() {
    let f = fixture(true).await;
    let old = register(&f, "worker");
    let new = register(&f, "worker");
    let wire = messages(&new.effects);
    assert_eq!(wire.len(), 2);
    assert_eq!(wire[0].reason, "superseded");
    assert_eq!(wire[0].spawn_confirmation_id, old.pending.id.0);
    assert_eq!(wire[1].r#type, "spawn_confirmation_requested");
    assert_eq!(
        wait(old.waiter).await,
        ConfirmationWaitOutcome::Decided(ConfirmationOutcome::Superseded)
    );
    assert!(
        !f.engine
            .admission_matches(&old.pending.admission, f.parent.session, 1)
    );
    assert!(
        f.engine
            .admission_matches(&new.pending.admission, f.parent.session, 1)
    );
    assert_eq!(f.executor.refusals.load(Ordering::SeqCst), 0);
}
#[tokio::test]
async fn failed_admission_or_identity_allocation_preserves_old_pending_reservation() {
    let f = fixture(true).await;
    let old = register(&f, "worker");
    let occupied = lock(&f.engine.state)
        .admission
        .reserve_confirmation(f.parent.session, 255, None)
        .unwrap();
    assert!(matches!(
        SpawnConfirmations::register(f.engine.as_ref(), request(f.parent.session, "other")),
        Err(AdmissionError::ChildrenPerParent { maximum: 256, .. })
    ));
    let replacement = register(&f, "worker");
    assert_eq!(
        wait(old.waiter).await,
        ConfirmationWaitOutcome::Decided(ConfirmationOutcome::Superseded)
    );
    lock(&f.engine.state).next_confirmation = u64::MAX;
    assert!(matches!(
        SpawnConfirmations::register(f.engine.as_ref(), request(f.parent.session, "worker")),
        Err(AdmissionError::IdentityExhausted)
    ));
    assert_eq!(f.engine.pending()[0].id, replacement.pending.id);
    assert!(
        f.engine
            .admission_matches(&replacement.pending.admission, f.parent.session, 1)
    );
    f.engine.release_children(&occupied.id);
}
#[tokio::test]
async fn cancelled_and_dropped_waiters_leave_pending_admission_answerable() {
    let f = fixture(true).await;
    let first = register(&f, "worker");
    let cancel = HttpWaitCancellation::default();
    cancel.cancel();
    assert_eq!(
        first.waiter.wait(cancel).await,
        ConfirmationWaitOutcome::WaiterCancelled
    );
    assert!(f.engine.pending()[0].waiter_gone);
    assert!(
        f.engine
            .admission_matches(&first.pending.admission, f.parent.session, 1)
    );
    let second = register(&f, "other");
    drop(second.waiter.wait(HttpWaitCancellation::default()));
    assert!(f.engine.pending().iter().all(|p| p.waiter_gone));
}
#[tokio::test]
async fn accepted_guard_drop_releases_only_its_decision_lease() {
    let f = fixture(true).await;
    let r = register(&f, "worker");
    let accepted = accept(&f, &r.pending.id, true);
    assert!(
        f.engine
            .clone()
            .accept_decision(
                response(&r.pending.id, true),
                VerifiedConfirmationRequest::after_server_authentication(f.engine.auth_epoch()),
                now()
            )
            .is_err()
    );
    assert_eq!(f.executor.spawns.load(Ordering::SeqCst), 0);
    drop(accepted);
    assert!(
        f.engine
            .admission_matches(&r.pending.admission, f.parent.session, 1)
    );
    drop(accept(&f, &r.pending.id, true));
    assert_eq!(f.engine.pending().len(), 1);
}
#[tokio::test]
async fn dismiss_cannot_remove_a_parent_with_pending_or_leased_confirmation() {
    let f = fixture(true).await;
    let r = register(&f, "worker");
    let accepted = accept(&f, &r.pending.id, true);
    let effects = f.engine.dismiss(f.parent.session, now()).unwrap();
    assert_eq!(messages(&effects)[0].r#type, "session_dismiss_refused");
    assert!(f.engine.details(f.parent.session).is_some());
    assert_eq!(f.engine.pending()[0].id, r.pending.id);
    assert!(
        f.engine
            .admission_matches(&r.pending.admission, f.parent.session, 1)
    );
    drop(accepted);
    assert_eq!(f.executor.refusals.load(Ordering::SeqCst), 0);
}
#[tokio::test]
async fn superseded_or_expired_leases_never_restore_pending_on_drop_or_run() {
    let f = fixture(true).await;
    let old = register(&f, "worker");
    let accepted = accept(&f, &old.pending.id, true);
    let new = register(&f, "worker");
    assert!(accepted.run(TaskCancellation::default()).is_err());
    assert_eq!(f.engine.pending()[0].id, new.pending.id);
    let accepted = accept(&f, &new.pending.id, true);
    let effects = f.engine.parent_ended(f.parent.session);
    assert_eq!(messages(&effects)[0].reason, "parent_gone");
    drop(accepted);
    assert!(f.engine.pending().is_empty());
    assert_eq!(
        wait(new.waiter).await,
        ConfirmationWaitOutcome::Decided(ConfirmationOutcome::ParentEnded)
    );
    assert_eq!(f.executor.refusals.load(Ordering::SeqCst), 0);
}
#[tokio::test]
async fn validation_failure_keeps_pending_and_refusal_ignores_invalid_overrides() {
    let f = fixture(true).await;
    let r = register(&f, "worker");
    let mut choice = response(&r.pending.id, true);
    choice.execution_mode = Some("bad-mode".into());
    assert!(
        f.engine
            .clone()
            .accept_decision(
                choice.clone(),
                VerifiedConfirmationRequest::after_server_authentication(f.engine.auth_epoch()),
                now()
            )
            .is_err()
    );
    assert_eq!(f.engine.pending().len(), 1);
    choice.approved = false;
    f.executor.refusal_fails.store(true, Ordering::SeqCst);
    let accepted = f
        .engine
        .clone()
        .accept_decision(
            choice,
            VerifiedConfirmationRequest::after_server_authentication(f.engine.auth_epoch()),
            now(),
        )
        .unwrap();
    let future = accepted.run(TaskCancellation::default()).unwrap();
    assert!(f.engine.pending().is_empty());
    assert!(
        !f.engine
            .admission_matches(&r.pending.admission, f.parent.session, 1)
    );
    assert_eq!(future.await, ConfirmationOutcome::Refused);
    assert_eq!(
        wait(r.waiter).await,
        ConfirmationWaitOutcome::Decided(ConfirmationOutcome::Refused)
    );
    assert_eq!(f.executor.refusals.load(Ordering::SeqCst), 1);
    assert_eq!(f.executor.spawns.load(Ordering::SeqCst), 0);
    assert_eq!(f.warnings.load(Ordering::SeqCst), 1);
}
#[tokio::test]
async fn unpolled_committed_task_drop_fails_waiter_and_releases_capacity() {
    let f = fixture(true).await;
    let r = register(&f, "worker");
    let future = accept(&f, &r.pending.id, true)
        .run(TaskCancellation::default())
        .unwrap();
    assert!(f.engine.pending().is_empty());
    assert!(
        f.engine
            .admission_matches(&r.pending.admission, f.parent.session, 1)
    );
    drop(future);
    assert!(matches!(
        wait(r.waiter).await,
        ConfirmationWaitOutcome::Decided(ConfirmationOutcome::SpawnFailed(_))
    ));
    assert!(
        !f.engine
            .admission_matches(&r.pending.admission, f.parent.session, 1)
    );
    assert!(f.engine.pending().is_empty());
    assert_eq!(f.executor.spawns.load(Ordering::SeqCst), 0);
    assert_eq!(f.warnings.load(Ordering::SeqCst), 1);
}
#[tokio::test]
async fn committed_drop_cannot_release_a_new_same_role_reservation() {
    let f = fixture(true).await;
    let first = register(&f, "worker");
    let task = accept(&f, &first.pending.id, true)
        .run(TaskCancellation::default())
        .unwrap();
    let second = register(&f, "worker");
    drop(task);
    assert!(matches!(
        wait(first.waiter).await,
        ConfirmationWaitOutcome::Decided(ConfirmationOutcome::SpawnFailed(_))
    ));
    assert_eq!(f.engine.pending()[0].id, second.pending.id);
    assert!(
        f.engine
            .admission_matches(&second.pending.admission, f.parent.session, 1)
    );
    assert!(
        !f.engine
            .admission_matches(&first.pending.admission, f.parent.session, 1)
    );
}
#[tokio::test]
async fn snapshot_callback_replacement_is_revalidated_without_holding_state_lock() {
    let f = fixture(true).await;
    let r = register(&f, "worker");
    let weak = Arc::downgrade(&f.engine);
    let parent = f.parent.session;
    *lock(&f.executor.snapshot_hook) = Some(Arc::new(move || {
        let engine = weak.upgrade().unwrap();
        assert!(engine.state.try_lock().is_ok());
        let replacement =
            SpawnConfirmations::register(engine.as_ref(), request(parent, "worker")).unwrap();
        drop(replacement);
    }));
    assert!(
        f.engine
            .clone()
            .accept_decision(
                response(&r.pending.id, true),
                VerifiedConfirmationRequest::after_server_authentication(f.engine.auth_epoch()),
                now()
            )
            .is_err()
    );
    assert_eq!(
        wait(r.waiter).await,
        ConfirmationWaitOutcome::Decided(ConfirmationOutcome::Superseded)
    );
    assert_eq!(f.engine.pending().len(), 1);
}
#[tokio::test]
async fn auth_rotation_rejects_before_handoff_but_does_not_cancel_committed_task() {
    let f = fixture(true).await;
    let r = register(&f, "worker");
    let accepted = accept(&f, &r.pending.id, true);
    drop(f.engine.invalidate_all_ui());
    assert!(matches!(
        accepted.run(TaskCancellation::default()),
        Err(SessionError::AuthenticationExpired)
    ));
    let task = accept(&f, &r.pending.id, true)
        .run(TaskCancellation::default())
        .unwrap();
    drop(f.engine.invalidate_all_ui());
    assert!(matches!(task.await, ConfirmationOutcome::SpawnFailed(_)));
    assert_eq!(f.executor.spawns.load(Ordering::SeqCst), 1);
    assert!(matches!(
        wait(r.waiter).await,
        ConfirmationWaitOutcome::Decided(ConfirmationOutcome::SpawnFailed(_))
    ));
}

#[tokio::test]
async fn stale_epoch_at_confirmation_accept_preserves_pending_and_admission_before_fresh_retry() {
    for approved in [false, true] {
        let f = fixture(true).await;
        let registered = register(&f, "worker");
        let proof = VerifiedConfirmationRequest::after_server_authentication(f.engine.auth_epoch());
        let snapshots = f.executor.snapshots.load(Ordering::SeqCst);
        drop(f.engine.invalidate_all_ui());
        assert!(matches!(
            f.engine.clone().accept_decision(
                response(&registered.pending.id, approved),
                proof,
                now(),
            ),
            Err(SessionError::AuthenticationExpired)
        ));
        assert_eq!(f.executor.snapshots.load(Ordering::SeqCst), snapshots);
        assert_eq!(f.executor.spawns.load(Ordering::SeqCst), 0);
        assert_eq!(f.executor.refusals.load(Ordering::SeqCst), 0);
        assert_eq!(f.executor.notifications.load(Ordering::SeqCst), 0);
        assert_eq!(f.engine.pending()[0].id, registered.pending.id);
        assert!(
            f.engine
                .admission_matches(&registered.pending.admission, f.parent.session, 1,)
        );
        assert!(
            lock(&f.engine.state).confirmations[&registered.pending.id]
                .decision
                .is_none()
        );
        let outcome = accept(&f, &registered.pending.id, approved)
            .run(TaskCancellation::default())
            .unwrap()
            .await;
        if approved {
            assert!(matches!(outcome, ConfirmationOutcome::SpawnFailed(_)));
            assert_eq!(f.executor.spawns.load(Ordering::SeqCst), 1);
            assert_eq!(f.executor.refusals.load(Ordering::SeqCst), 0);
        } else {
            assert_eq!(outcome, ConfirmationOutcome::Refused);
            assert_eq!(f.executor.spawns.load(Ordering::SeqCst), 0);
            assert_eq!(f.executor.refusals.load(Ordering::SeqCst), 1);
        }
        assert_eq!(
            wait(registered.waiter).await,
            ConfirmationWaitOutcome::Decided(outcome)
        );
    }
}

#[tokio::test]
async fn rotation_during_confirmation_accept_snapshot_cannot_reserve_a_decision() {
    for approved in [false, true] {
        let f = fixture(true).await;
        let registered = register(&f, "worker");
        let proof = dashboard(&f);
        let weak = Arc::downgrade(&f.engine);
        *lock(&f.executor.snapshot_hook) = Some(Arc::new(move || {
            drop(weak.upgrade().unwrap().invalidate_all_ui());
        }));
        assert!(matches!(
            f.engine.clone().accept_decision(
                response(&registered.pending.id, approved),
                proof,
                now(),
            ),
            Err(SessionError::AuthenticationExpired)
        ));
        assert_eq!(f.executor.spawns.load(Ordering::SeqCst), 0);
        assert_eq!(f.executor.refusals.load(Ordering::SeqCst), 0);
        assert_eq!(f.executor.notifications.load(Ordering::SeqCst), 0);
        assert_eq!(f.engine.pending()[0].id, registered.pending.id);
        assert!(
            f.engine
                .admission_matches(&registered.pending.admission, f.parent.session, 1,)
        );
        assert!(
            lock(&f.engine.state).confirmations[&registered.pending.id]
                .decision
                .is_none()
        );
        let outcome = accept(&f, &registered.pending.id, approved)
            .run(TaskCancellation::default())
            .unwrap()
            .await;
        assert_eq!(
            wait(registered.waiter).await,
            ConfirmationWaitOutcome::Decided(outcome)
        );
        assert_eq!(
            f.executor.spawns.load(Ordering::SeqCst),
            usize::from(approved)
        );
        assert_eq!(
            f.executor.refusals.load(Ordering::SeqCst),
            usize::from(!approved)
        );
    }
}
#[tokio::test]
async fn pending_survives_disconnect_and_warm_reattach_uses_current_parent_binding() {
    let f = fixture(true).await;
    let r = register(&f, "worker");
    drop(f.engine.disconnected(f.parent, now()).unwrap());
    assert_eq!(f.engine.pending().len(), 1);
    let reattached = f
        .engine
        .reattach(
            ReattachRequest {
                restored_metadata: None,
                message: proto::Message {
                    session_id: f.parent.session.0,
                    provider: "codex".into(),
                    cwd: f._root.path().to_string_lossy().into_owned(),
                    pid: 17,
                    ..Default::default()
                },
            },
            WrapperConnectionId(2),
            now(),
        )
        .await
        .unwrap();
    let current = reattached.binding;
    drop(reattached.after_reattached);
    assert_eq!(current.session, f.parent.session);
    assert_ne!(current.wrapper, f.parent.wrapper);
    let task = accept(&f, &r.pending.id, true)
        .run(TaskCancellation::default())
        .unwrap();
    assert!(matches!(task.await, ConfirmationOutcome::SpawnFailed(_)));
    assert_eq!(*lock(&f.executor.parent_seen), Some(current));
}
#[tokio::test]
async fn waiter_gone_only_before_handoff_triggers_one_post_spawn_notification() {
    for gone_before in [true, false] {
        let f = fixture(true).await;
        let r = register(&f, "worker");
        let mut waiter = Some(r.waiter);
        if gone_before {
            drop(waiter.take());
        }
        let task = accept(&f, &r.pending.id, true)
            .run(TaskCancellation::default())
            .unwrap();
        if !gone_before {
            drop(waiter.take());
        }
        assert!(matches!(task.await, ConfirmationOutcome::SpawnFailed(_)));
        assert_eq!(
            f.executor.notifications.load(Ordering::SeqCst),
            usize::from(gone_before)
        );
        assert_eq!(f.executor.spawns.load(Ordering::SeqCst), 1);
    }
}
#[tokio::test]
async fn aborted_running_task_fails_waiter_without_resurrecting_accepted_decision() {
    let f = fixture(true).await;
    f.executor.pause_spawn.store(true, Ordering::SeqCst);
    let r = register(&f, "worker");
    let task = tokio::spawn(
        accept(&f, &r.pending.id, true)
            .run(TaskCancellation::default())
            .unwrap(),
    );
    tokio::time::timeout(Duration::from_secs(2), f.executor.entered.notified())
        .await
        .unwrap();
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert!(matches!(
        wait(r.waiter).await,
        ConfirmationWaitOutcome::Decided(ConfirmationOutcome::SpawnFailed(_))
    ));
    assert!(f.engine.pending().is_empty());
    assert!(
        !f.engine
            .admission_matches(&r.pending.admission, f.parent.session, 1)
    );
    assert_eq!(f.executor.spawns.load(Ordering::SeqCst), 1);
    assert_eq!(f.warnings.load(Ordering::SeqCst), 1);
}
#[tokio::test]
async fn active_task_cancellation_drains_executor_and_releases_once() {
    let f = fixture(true).await;
    f.executor.pause_spawn.store(true, Ordering::SeqCst);
    let r = register(&f, "worker");
    let cancel = TaskCancellation::default();
    let task = tokio::spawn(accept(&f, &r.pending.id, true).run(cancel.clone()).unwrap());
    tokio::time::timeout(Duration::from_secs(2), f.executor.entered.notified())
        .await
        .unwrap();
    cancel.cancel();
    assert!(matches!(
        task.await.unwrap(),
        ConfirmationOutcome::SpawnFailed(_)
    ));
    assert!(
        !f.engine
            .admission_matches(&r.pending.admission, f.parent.session, 1)
    );
    assert_eq!(f.executor.spawns.load(Ordering::SeqCst), 1);
    assert_eq!(f.warnings.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn reconnect_dialogs_use_one_live_snapshot_before_approval_and_keep_priming() {
    let f = fixture(true).await;
    let first = register(&f, "worker");
    assert!(messages(&first.effects)[0].remember_permission);
    let mut earlier = request(f.parent.session, "earlier");
    earlier.requested_at = now() - Duration::from_secs(1);
    let earlier = SpawnConfirmations::register(f.engine.as_ref(), earlier).unwrap();
    let before = f.executor.snapshots.load(Ordering::SeqCst);
    f.executor.forget_permission.store(true, Ordering::SeqCst);
    let weak = Arc::downgrade(&f.engine);
    *lock(&f.executor.snapshot_hook) = Some(Arc::new(move || {
        assert!(weak.upgrade().unwrap().state.try_lock().is_ok());
    }));
    let ui = UiBinding {
        connection: UiConnectionId(2),
        auth_epoch: f.engine.auth_epoch(),
    };
    let priming = f.engine.attach_ui(ui, None, None).unwrap();
    assert_eq!(f.executor.snapshots.load(Ordering::SeqCst), before + 1);
    assert_eq!(
        priming
            .ordered_frames
            .iter()
            .map(|m| m.r#type.as_str())
            .collect::<Vec<_>>(),
        [
            "spawn_confirmation_requested",
            "spawn_confirmation_requested",
            "approval_snapshot"
        ]
    );
    assert_eq!(
        priming.ordered_frames[0].spawn_confirmation_id,
        earlier.pending.id.0
    );
    assert_eq!(
        priming.ordered_frames[1].spawn_confirmation_id,
        first.pending.id.0
    );
    assert!(!priming.ordered_frames[1].remember_permission);
    let later = register(&f, "later");
    let drained = f.engine.finish_ui_priming(ui).unwrap();
    assert!(
        matches!(&drained.0[..], [CoreEffect::SendUi { message, .. }]
        if message.spawn_confirmation_id == later.pending.id.0)
    );
    assert!(lock(&f.engine.state).uis[&ui.connection].priming);
    assert!(f.engine.finish_ui_priming(ui).unwrap().0.is_empty());
    assert!(!lock(&f.engine.state).uis[&ui.connection].priming);
}

#[tokio::test]
async fn ordinary_ui_attach_needs_no_confirmation_executor_or_unused_snapshot() {
    for available in [false, true] {
        let f = fixture(available).await;
        f.executor.snapshot_fails.store(true, Ordering::SeqCst);
        let before = f.executor.snapshots.load(Ordering::SeqCst);
        let ui = UiBinding {
            connection: UiConnectionId(2),
            auth_epoch: f.engine.auth_epoch(),
        };
        assert!(f.engine.attach_ui(ui, None, None).is_ok());
        assert_eq!(f.executor.snapshots.load(Ordering::SeqCst), before);
    }
}

#[tokio::test]
async fn pending_disclosure_failure_leaves_ui_unattached_and_request_intact() {
    let f = fixture(true).await;
    let r = register(&f, "worker");
    f.executor.snapshot_fails.store(true, Ordering::SeqCst);
    let ui = UiBinding {
        connection: UiConnectionId(2),
        auth_epoch: f.engine.auth_epoch(),
    };
    assert!(f.engine.attach_ui(ui, None, None).is_err());
    assert!(!lock(&f.engine.state).uis.contains_key(&ui.connection));
    assert_eq!(f.engine.pending()[0].id, r.pending.id);
}

#[tokio::test]
async fn attach_rechecks_auth_and_pending_after_unlocked_snapshot_callback() {
    let f = fixture(true).await;
    let r = register(&f, "worker");
    let weak = Arc::downgrade(&f.engine);
    *lock(&f.executor.snapshot_hook) = Some(Arc::new(move || {
        drop(weak.upgrade().unwrap().invalidate_all_ui());
    }));
    let ui = UiBinding {
        connection: UiConnectionId(2),
        auth_epoch: f.engine.auth_epoch(),
    };
    assert!(matches!(
        f.engine.attach_ui(ui, None, None),
        Err(SessionError::AuthenticationExpired)
    ));
    assert!(!lock(&f.engine.state).uis.contains_key(&ui.connection));
    let weak = Arc::downgrade(&f.engine);
    *lock(&f.executor.snapshot_hook) = Some(Arc::new(move || {
        weak.upgrade().unwrap().shutdown_confirmations();
    }));
    f.executor.snapshot_fails.store(true, Ordering::SeqCst);
    let ui = UiBinding {
        auth_epoch: f.engine.auth_epoch(),
        ..ui
    };
    let priming = f.engine.attach_ui(ui, None, None).unwrap();
    assert_eq!(priming.ordered_frames.len(), 1);
    assert_eq!(priming.ordered_frames[0].r#type, "approval_snapshot");
    assert_eq!(wait(r.waiter).await, ConfirmationWaitOutcome::HubStopped);
}

#[tokio::test]
async fn shutdown_finishes_only_pending_waiters_and_leaves_committed_tasks_owned() {
    let f = fixture(true).await;
    let pending = register(&f, "pending");
    let lease = accept(&f, &pending.pending.id, true);
    let committed = register(&f, "committed");
    let task = accept(&f, &committed.pending.id, true)
        .run(TaskCancellation::default())
        .unwrap();
    f.engine.shutdown_confirmations();
    f.engine.shutdown_confirmations();
    assert_eq!(
        wait(pending.waiter).await,
        ConfirmationWaitOutcome::HubStopped
    );
    assert!(
        !f.engine
            .admission_matches(&pending.pending.admission, f.parent.session, 1)
    );
    assert!(
        f.engine
            .admission_matches(&committed.pending.admission, f.parent.session, 1)
    );
    assert!(matches!(
        lease.run(TaskCancellation::default()),
        Err(SessionError::Shutdown)
    ));
    assert!(f.engine.pending().is_empty());
    assert!(matches!(
        SpawnConfirmations::register(f.engine.as_ref(), request(f.parent.session, "late")),
        Err(AdmissionError::Unavailable)
    ));
    assert!(lock(&f.sink.messages).is_empty());
    drop(task);
    assert!(matches!(
        wait(committed.waiter).await,
        ConfirmationWaitOutcome::Decided(ConfirmationOutcome::SpawnFailed(_))
    ));
    assert!(
        !f.engine
            .admission_matches(&committed.pending.admission, f.parent.session, 1)
    );
}

#[tokio::test]
async fn shutdown_during_disclosure_cannot_publish_or_reserve_a_new_dialog() {
    let f = fixture(true).await;
    let weak = Arc::downgrade(&f.engine);
    *lock(&f.executor.snapshot_hook) = Some(Arc::new(move || {
        weak.upgrade().unwrap().shutdown_confirmations();
    }));
    assert!(matches!(
        SpawnConfirmations::register(f.engine.as_ref(), request(f.parent.session, "worker")),
        Err(AdmissionError::Unavailable)
    ));
    assert!(f.engine.pending().is_empty());
    assert_eq!(lock(&f.engine.state).next_confirmation, 0);
    assert!(
        lock(&f.engine.state)
            .admission
            .reserve_confirmation(f.parent.session, 256, None)
            .is_ok()
    );
}

#[tokio::test]
async fn served_confirmation_uses_ordinary_guard_and_transfers_to_the_real_task_owner() {
    use crate::hub::{
        ServiceRouter, confirmations::ConfirmationHttp, task_owner::HubTaskOwner, transport,
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let f = fixture(true).await;
    f.engine.detach_ui(UiBinding {
        connection: UiConnectionId(1),
        auth_epoch: f.engine.auth_epoch(),
    });
    let pending = register(&f, "worker");
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let paths = RuntimePaths::trial(f._root.path(), port, f._installed.path()).unwrap();
    let config = Arc::new(
        config::ConfigStore::load_or_create(paths.clone(), || Ok("synthetic-confirm-token".into()))
            .unwrap(),
    );
    let owner = HubTaskOwner::new(tokio::runtime::Handle::current());
    let services = Arc::new(
        ServiceRouter::new(config, paths, f.engine.clone(), port)
            .unwrap()
            .with_task_owner(owner.handle())
            .with_confirmations(Arc::new(ConfirmationHttp::new(f.engine.clone()))),
    );
    let cancel = crate::process::Cancellation::default();
    let server = tokio::spawn(transport::serve(
        listener,
        services,
        f.sink.clone(),
        cancel.clone(),
    ));
    // URL parent is validated but is not compared with the pending parent in
    // fixed Go handleSpawnConfirmation. Keep that inherited single-user behavior.
    let body = serde_json::to_vec(&response(&pending.pending.id, false)).unwrap();
    let mut client = tokio::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
        .await
        .unwrap();
    let header = format!(
        "POST /api/sessions/999999/spawn-confirm?token=synthetic-confirm-token HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    client.write_all(header.as_bytes()).await.unwrap();
    client.write_all(&body).await.unwrap();
    let mut bytes = vec![];
    tokio::time::timeout(Duration::from_secs(3), client.read_to_end(&mut bytes))
        .await
        .unwrap()
        .unwrap();
    assert!(String::from_utf8_lossy(&bytes).starts_with("HTTP/1.1 200"));
    assert_eq!(
        wait(pending.waiter).await,
        ConfirmationWaitOutcome::Decided(ConfirmationOutcome::Refused)
    );
    assert_eq!(f.executor.refusals.load(Ordering::SeqCst), 1);
    owner.stop_requests();
    assert_eq!(owner.drain_requests().await.completed, 1);
    f.engine.shutdown_confirmations();
    owner.stop_effects().unwrap();
    assert_eq!(owner.drain_effects().await.completed, 1);
    cancel.cancel();
    server.await.unwrap().unwrap();
}

#[tokio::test]
async fn served_confirmation_rejects_epoch_rotation_at_accept_before_same_id_fresh_retry() {
    use crate::hub::{
        ServiceRouter, confirmations::ConfirmationHttp, task_owner::HubTaskOwner, transport,
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    struct RotateBeforeAccept {
        core: Arc<SessionEngine>,
        config: Arc<config::ConfigStore>,
        rotate: AtomicBool,
        accepts: AtomicUsize,
    }
    impl SpawnConfirmations for RotateBeforeAccept {
        fn pending(&self) -> Vec<PendingSpawnConfirmation> {
            self.core.pending()
        }
        fn register(
            &self,
            request: ConfirmationRequest,
        ) -> Result<ConfirmationRegistration, AdmissionError> {
            SpawnConfirmations::register(self.core.as_ref(), request)
        }
        fn accept_decision(
            self: Arc<Self>,
            response: SpawnConfirmationResponse,
            proof: VerifiedConfirmationRequest,
            at: Timestamp,
        ) -> Result<Box<dyn AcceptedSpawnDecision>, SessionError> {
            self.accepts.fetch_add(1, Ordering::SeqCst);
            if self.rotate.swap(false, Ordering::SeqCst) {
                // Inject the interleaving after the actual router authenticated
                // and captured its proof, immediately before the real accept.
                // All acceptance and decision ownership remain with SessionEngine.
                let mut snapshot = self.config.snapshot().unwrap();
                snapshot.config.token = "synthetic-confirm-fresh".into();
                self.config
                    .persist(snapshot.revision, snapshot.config)
                    .unwrap();
                drop(self.core.invalidate_all_ui());
            }
            self.core.clone().accept_decision(response, proof, at)
        }
        fn parent_ended(&self, parent: LiveSessionId) -> CoreEffects {
            self.core.parent_ended(parent)
        }
    }
    struct ServerGuard {
        cancel: crate::process::Cancellation,
        task: Option<tokio::task::JoinHandle<std::io::Result<()>>>,
    }
    impl Drop for ServerGuard {
        fn drop(&mut self) {
            self.cancel.cancel();
            if let Some(task) = self.task.take() {
                task.abort();
            }
        }
    }
    async fn post(port: u16, token: &str, body: &[u8]) -> Vec<u8> {
        let mut client = tokio::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        // Deliberately use a different positive URL parent: the stored
        // confirmation ID remains the source of the actual target.
        client.write_all(format!(
            "POST /api/sessions/999999/spawn-confirm?token={token} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len(),
        ).as_bytes()).await.unwrap();
        client.write_all(body).await.unwrap();
        let mut reply = Vec::new();
        tokio::time::timeout(Duration::from_secs(3), client.read_to_end(&mut reply))
            .await
            .unwrap()
            .unwrap();
        reply
    }

    for approved in [false, true] {
        let f = fixture(true).await;
        let pending = register(&f, "worker");
        let id = pending.pending.id.clone();
        let initial_epoch = f.engine.auth_epoch();
        let snapshots = f.executor.snapshots.load(Ordering::SeqCst);
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let paths = RuntimePaths::trial(f._root.path(), port, f._installed.path()).unwrap();
        let config = Arc::new(
            config::ConfigStore::load_or_create(paths, || Ok("synthetic-confirm-old".into()))
                .unwrap(),
        );
        let boundary = Arc::new(RotateBeforeAccept {
            core: f.engine.clone(),
            config: config.clone(),
            rotate: AtomicBool::new(true),
            accepts: AtomicUsize::new(0),
        });
        let paths = RuntimePaths::trial(f._root.path(), port, f._installed.path()).unwrap();
        let owner = HubTaskOwner::new(tokio::runtime::Handle::current());
        let services = Arc::new(
            ServiceRouter::new(config.clone(), paths, f.engine.clone(), port)
                .unwrap()
                .with_task_owner(owner.handle())
                .with_confirmations(Arc::new(ConfirmationHttp::new(boundary.clone()))),
        );
        let cancel = crate::process::Cancellation::default();
        let mut server = ServerGuard {
            cancel: cancel.clone(),
            task: Some(tokio::spawn(transport::serve(
                listener,
                services,
                f.sink.clone(),
                cancel,
            ))),
        };
        // An attended child: the token alone (this route without the dashboard's
        // proof) may approve it, so the rotation is what this test shows.
        let body = serde_json::to_vec(&SpawnConfirmationResponse {
            permission_preset: approved.then(|| "attended".to_owned()),
            ..response(&id, approved)
        })
        .unwrap();

        let rejected = post(port, "synthetic-confirm-old", &body).await;
        assert!(String::from_utf8_lossy(&rejected).starts_with("HTTP/1.1 401"));
        assert_eq!(boundary.accepts.load(Ordering::SeqCst), 1);
        assert_ne!(f.engine.auth_epoch(), initial_epoch);
        assert_eq!(f.executor.snapshots.load(Ordering::SeqCst), snapshots);
        assert_eq!(f.executor.spawns.load(Ordering::SeqCst), 0);
        assert_eq!(f.executor.refusals.load(Ordering::SeqCst), 0);
        assert_eq!(f.executor.notifications.load(Ordering::SeqCst), 0);
        assert!(lock(&f.sink.messages).is_empty());
        assert_eq!(f.engine.pending().len(), 1);
        assert_eq!(f.engine.pending()[0].id, id);
        assert!(lock(&f.engine.state).confirmations[&id].decision.is_none());
        assert!(
            f.engine
                .admission_matches(&pending.pending.admission, f.parent.session, 1)
        );
        let effects = owner.snapshot().effects;
        assert_eq!(
            (effects.unstarted, effects.running, effects.completed),
            (0, 0, 0)
        );
        let rotated_revision = config.snapshot().unwrap().revision;

        let stale_credential = post(port, "synthetic-confirm-old", &body).await;
        assert!(String::from_utf8_lossy(&stale_credential).starts_with("HTTP/1.1 401"));
        assert_eq!(boundary.accepts.load(Ordering::SeqCst), 1);
        assert_eq!(config.snapshot().unwrap().revision, rotated_revision);
        assert_eq!(f.engine.pending()[0].id, id);
        assert!(lock(&f.engine.state).confirmations[&id].decision.is_none());
        assert!(
            f.engine
                .admission_matches(&pending.pending.admission, f.parent.session, 1)
        );
        assert_eq!(f.executor.spawns.load(Ordering::SeqCst), 0);
        assert_eq!(f.executor.refusals.load(Ordering::SeqCst), 0);

        let accepted = post(port, "synthetic-confirm-fresh", &body).await;
        assert!(String::from_utf8_lossy(&accepted).starts_with("HTTP/1.1 200"));
        assert_eq!(boundary.accepts.load(Ordering::SeqCst), 2);
        let outcome = wait(pending.waiter).await;
        if approved {
            assert!(matches!(
                outcome,
                ConfirmationWaitOutcome::Decided(ConfirmationOutcome::SpawnFailed(_))
            ));
            assert_eq!(*lock(&f.executor.parent_seen), Some(f.parent));
        } else {
            assert_eq!(
                outcome,
                ConfirmationWaitOutcome::Decided(ConfirmationOutcome::Refused)
            );
        }
        assert_eq!(
            f.executor.spawns.load(Ordering::SeqCst),
            usize::from(approved)
        );
        assert_eq!(
            f.executor.refusals.load(Ordering::SeqCst),
            usize::from(!approved)
        );
        assert_eq!(f.executor.notifications.load(Ordering::SeqCst), 0);
        assert!(f.engine.pending().is_empty());
        assert!(
            !f.engine
                .admission_matches(&pending.pending.admission, f.parent.session, 1)
        );
        assert_eq!(config.snapshot().unwrap().revision, rotated_revision);
        owner.stop_requests();
        let requests = tokio::time::timeout(Duration::from_secs(3), owner.drain_requests())
            .await
            .unwrap();
        assert_eq!(requests.completed, 2);
        assert_eq!((requests.panicked, requests.cancelled), (0, 0));
        f.engine.shutdown_confirmations();
        owner.stop_effects().unwrap();
        let effects = tokio::time::timeout(Duration::from_secs(3), owner.drain_effects())
            .await
            .unwrap();
        assert_eq!(effects.completed, 1);
        assert_eq!((effects.panicked, effects.cancelled), (0, 0));
        server.cancel.cancel();
        tokio::time::timeout(Duration::from_secs(3), server.task.take().unwrap())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    }
}
async fn approve_with_subscription(
    provider: &str,
    subscription: Option<&str>,
) -> (Fixture, Result<Option<String>, SessionError>) {
    let f = fixture(true).await;
    let r = register(&f, "worker");
    let mut choice = response(&r.pending.id, true);
    choice.provider = provider.into();
    choice.subscription_profile_id = subscription.map(str::to_owned);
    let accepted = f
        .engine
        .clone()
        .accept_decision(choice, dashboard(&f), now());
    let result = match accepted {
        Ok(accepted) => {
            let task = accepted.run(TaskCancellation::default()).unwrap();
            assert!(matches!(task.await, ConfirmationOutcome::SpawnFailed(_)));
            Ok(lock(&f.executor.subscription_seen).clone())
        }
        Err(error) => Err(error),
    };
    (f, result)
}
#[tokio::test]
async fn chosen_subscription_reaches_the_child_launch() {
    let (f, seen) = approve_with_subscription("", Some(" work ")).await;
    assert_eq!(seen.unwrap(), Some("work".into()));
    assert_eq!(f.executor.spawns.load(Ordering::SeqCst), 1);
    let (_, seen) = approve_with_subscription("claude", Some("other")).await;
    assert_eq!(seen.unwrap(), Some("other".into()));
}
#[tokio::test]
async fn absent_or_default_subscription_keeps_the_unspecified_launch() {
    for choice in [None, Some(""), Some("  ")] {
        let (f, seen) = approve_with_subscription("", choice).await;
        assert_eq!(seen.unwrap(), Some(String::new()));
        assert_eq!(f.executor.spawns.load(Ordering::SeqCst), 1);
    }
}
#[tokio::test]
async fn unknown_disabled_or_other_cli_subscription_is_refused_before_launch() {
    for (provider, id) in [
        ("", "missing"),
        ("", "paused"),
        ("", "other"),
        ("claude", "work"),
        ("shell", "work"),
    ] {
        let (f, seen) = approve_with_subscription(provider, Some(id)).await;
        assert!(
            matches!(seen, Err(SessionError::InvalidRequest(_))),
            "{provider}/{id} must be refused"
        );
        assert_eq!(f.executor.spawns.load(Ordering::SeqCst), 0);
        assert_eq!(f.engine.pending().len(), 1, "confirmation stays answerable");
    }
}
