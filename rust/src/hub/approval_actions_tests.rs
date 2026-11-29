use super::*;
use crate::{
    approval::token::ONE_TAP_TTL,
    config::{Resource, RuntimePaths},
    proto::{self, core::*},
    storage::SqliteSessionStorage,
    terminal::{
        events::CoreEventBus,
        journal::{JournalOptions, SessionJournal},
        session::{EngineOptions, SessionEngine},
    },
};
use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::sync::Notify;

fn now() -> Timestamp {
    Timestamp::UNIX_EPOCH + Duration::from_secs(1_700_000_000)
}
type SendHook = Arc<dyn Fn(SessionBinding) + Send + Sync>;
#[derive(Default)]
struct Transport {
    frames: Mutex<Vec<proto::Message>>,
    fail: AtomicBool,
    pause: AtomicBool,
    entered: Notify,
    resume: Notify,
    hook: Mutex<Option<SendHook>>,
}
impl WrapperTransport for Transport {
    fn send<'a>(
        &'a self,
        binding: SessionBinding,
        message: proto::Message,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async move {
            if self.pause.swap(false, Ordering::SeqCst) {
                self.entered.notify_one();
                self.resume.notified().await;
            }
            if self.fail.swap(false, Ordering::SeqCst) {
                return Err(SessionError::Transport("synthetic write failure".into()));
            }
            self.frames.lock().unwrap().push(message);
            let hook = self.hook.lock().unwrap().clone();
            if let Some(hook) = hook {
                hook(binding);
            }
            Ok(())
        })
    }
}
struct Sink {
    journal: Arc<SessionJournal>,
    bus: CoreEventBus,
    messages: Mutex<Vec<proto::Message>>,
    consumed: AtomicUsize,
    pause: AtomicBool,
    fail: AtomicBool,
    entered: Notify,
    resume: Notify,
    completed: Notify,
}
impl CoreEffectSink for Sink {
    fn apply<'a>(&'a self, effects: CoreEffects) -> CoreFuture<'a, Result<(), CoreEffectFailure>> {
        Box::pin(async move {
            for (index, effect) in effects.0.into_iter().enumerate() {
                let consumed = matches!(
                    &effect,
                    CoreEffect::Persist(PersistenceEffect::ApprovalConsumed { .. })
                        | CoreEffect::PersistBound {
                            effect: PersistenceEffect::ApprovalConsumed { .. },
                            ..
                        }
                );
                if consumed {
                    self.consumed.fetch_add(1, Ordering::SeqCst);
                    if self.pause.swap(false, Ordering::SeqCst) {
                        self.entered.notify_one();
                        self.resume.notified().await;
                    }
                    if self.fail.swap(false, Ordering::SeqCst) {
                        return Err(CoreEffectFailure {
                            index,
                            error: SessionError::Transport("synthetic closure failure".into()),
                        });
                    }
                }
                let result = match effect {
                    CoreEffect::Persist(effect) => self.journal.apply(effect),
                    CoreEffect::PersistBound {
                        binding,
                        scope,
                        effect,
                        order,
                    } => {
                        order.wait().await;
                        let result = self.journal.apply_bound(binding, scope, effect);
                        drop(order);
                        result
                    }
                    CoreEffect::Notify(event) => self.bus.publish(event).map(|_| ()),
                    CoreEffect::SendUi { message, .. }
                    | CoreEffect::SendUiBestEffort { message, .. } => {
                        self.messages.lock().unwrap().push(message);
                        Ok(())
                    }
                    _ => panic!("unexpected effect in approval action fixture"),
                };
                if let Err(error) = result {
                    return Err(CoreEffectFailure { index, error });
                }
            }
            self.completed.notify_one();
            Ok(())
        })
    }
}
#[derive(Default)]
struct TaskOwner {
    tasks: Mutex<Vec<tokio::task::JoinHandle<()>>>,
}
impl ApprovalEffectOwner for TaskOwner {
    fn start(&self, job: CoreFuture<'static, ()>) -> CoreFuture<'static, Result<(), SessionError>> {
        let (done, waiter) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(async move {
            job.await;
            let _ = done.send(());
        });
        self.tasks.lock().unwrap().push(task);
        Box::pin(async move {
            waiter
                .await
                .map_err(|_| SessionError::Transport("synthetic effect task failed".into()))
        })
    }
    fn drain(&self) -> CoreFuture<'_, ()> {
        Box::pin(async move {
            let tasks = std::mem::take(&mut *self.tasks.lock().unwrap());
            for task in tasks {
                task.await.unwrap();
            }
        })
    }
}
struct NoSpawn;
impl WrappedSessionSpawner for NoSpawn {
    fn spawn_and_wait<'a>(
        &'a self,
        _: WrappedSpawnSpec,
        _: Duration,
        _: &'a HttpWaitCancellation,
    ) -> CoreFuture<'a, SpawnWaitOutcome> {
        Box::pin(async { SpawnWaitOutcome::Failed("synthetic test has no launcher".into()) })
    }
}
struct Fixture {
    core: Arc<SessionEngine>,
    sink: Arc<Sink>,
    transport: Arc<Transport>,
    store: Arc<SqliteSessionStorage>,
    manager: Arc<OneTapManager>,
    clock: Arc<Mutex<Timestamp>>,
    warnings: Arc<AtomicUsize>,
    http: Arc<ApprovalActionHttp>,
    tasks: Arc<TaskOwner>,
    /// The unanswered shell calls of each session's transcript, by the session's
    /// synthetic agent session id (see `open`).
    transcript: Arc<Mutex<HashMap<String, Vec<String>>>>,
    // Last: fields drop in this order, and on Windows the folder cannot be
    // removed while a field above still holds a file inside it.
    _root: tempfile::TempDir,
    _installed: tempfile::TempDir,
}
fn fixture() -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let installed = tempfile::tempdir().unwrap();
    let paths = RuntimePaths::trial(root.path(), 49122, installed.path()).unwrap();
    let store = Arc::new(
        SqliteSessionStorage::open(
            &paths,
            StorageOptions::baseline(paths.resource(Resource::Logs)),
        )
        .unwrap(),
    );
    let journal = Arc::new(SessionJournal::new(
        paths,
        Some(store.clone()),
        JournalOptions {
            session_enabled: true,
            max_bytes: 0,
        },
    ));
    let bus = CoreEventBus::new(100).unwrap();
    let sink = Arc::new(Sink {
        journal: journal.clone(),
        bus: bus.clone(),
        messages: Mutex::new(Vec::new()),
        consumed: AtomicUsize::new(0),
        pause: AtomicBool::new(false),
        fail: AtomicBool::new(false),
        entered: Notify::new(),
        resume: Notify::new(),
        completed: Notify::new(),
    });
    let transport = Arc::new(Transport::default());
    let transcript = Arc::new(Mutex::new(HashMap::<String, Vec<String>>::new()));
    let core = Arc::new(SessionEngine::new(
        EngineOptions {
            warning: Arc::new(|_, _| {}),
            pending_shell: Some(Arc::new({
                let transcript = transcript.clone();
                move |identity: crate::proto::core::TranscriptSessionIdentity| {
                    let pending = transcript
                        .lock()
                        .unwrap()
                        .get(&identity.agent_session_id)
                        .cloned()
                        .unwrap_or_default();
                    Box::pin(async move { Some(pending) })
                }
            })),
            ..Default::default()
        },
        journal,
        transport.clone(),
        sink.clone(),
        Arc::new(NoSpawn),
        bus,
    ));
    let manager = Arc::new(OneTapManager::new().unwrap());
    let clock = Arc::new(Mutex::new(now()));
    let warnings = Arc::new(AtomicUsize::new(0));
    let tasks = Arc::new(TaskOwner::default());
    let http = Arc::new(ApprovalActionHttp::new(
        core.clone(),
        sink.clone(),
        tasks.clone(),
        manager.clone(),
        Arc::new({
            let clock = clock.clone();
            move || *clock.lock().unwrap()
        }),
        Arc::new({
            let warnings = warnings.clone();
            move |_| {
                warnings.fetch_add(1, Ordering::SeqCst);
            }
        }),
    ));
    Fixture {
        _root: root,
        _installed: installed,
        core,
        sink,
        transport,
        store,
        manager,
        clock,
        warnings,
        http,
        tasks,
        transcript,
    }
}
fn output(command: &str, focus_yes: bool) -> OutputChunk {
    let bytes = format!(
        "\x1b[2J\x1b[HRun: {command}\r\nDo you want to proceed?\r\n{} 1. Yes\r\n{} 2. No",
        if focus_yes { "❯" } else { " " },
        if focus_yes { " " } else { "❯" }
    )
    .into_bytes();
    OutputChunk {
        total_pty_bytes: bytes.len() as i64,
        bytes,
    }
}
/// A prompt with no command heading: a person may answer it, by one tap too,
/// but a batch or a rule never does (audit N08).
async fn native(f: &Fixture, command: &str) -> SessionBinding {
    open(f, output(command, true)).await
}
/// Claude's Bash prompt with its call pending in the transcript: the only kind
/// of prompt a batch or a rule acts on.
async fn shell(f: &Fixture, command: &str) -> SessionBinding {
    pend_in_next_session(f, command, 0);
    let bytes = format!(
        "\x1b[2J\x1b[H Bash command\r\n\r\n   {command}\r\n   Synthetic description\r\n\r\nDo you want to proceed?\r\n❯ 1. Yes\r\n  2. No"
    )
    .into_bytes();
    open(
        f,
        OutputChunk {
            total_pty_bytes: bytes.len() as i64,
            bytes,
        },
    )
    .await
}
fn session_key(number: u64) -> String {
    format!("synthetic-agent-session-{number}")
}
/// Leaves `command` unanswered in the transcript of the session `open` will
/// register `ahead` sessions from now.
fn pend_in_next_session(f: &Fixture, command: &str, ahead: u64) {
    let number = f.core.snapshots().len() as u64 + 1 + ahead;
    f.transcript
        .lock()
        .unwrap()
        .entry(session_key(number))
        .or_default()
        .push(command.to_owned());
}
async fn open(f: &Fixture, prompt: OutputChunk) -> SessionBinding {
    let number = f.core.snapshots().len() as u64 + 1;
    let registration = f
        .core
        .register(
            RegisterRequest {
                message: proto::Message {
                    provider: "claude".into(),
                    cwd: "/synthetic/project".into(),
                    pid: 7,
                    cols: 120,
                    rows: 30,
                    agent_session_id: session_key(number),
                    ..Default::default()
                },
                spawn_proof: None,
            },
            WrapperConnectionId(number),
            now(),
        )
        .await
        .unwrap();
    f.sink.apply(registration.after_registered).await.unwrap();
    // Production reads the transcript before it records a heading prompt.
    f.core
        .refresh_pending_shell(registration.binding.session)
        .await;
    f.sink
        .apply(
            f.core
                .observe_output(registration.binding, prompt, now())
                .unwrap(),
        )
        .await
        .unwrap();
    let ui = UiBinding {
        connection: UiConnectionId(number),
        auth_epoch: f.core.auth_epoch(),
    };
    f.core.attach_ui(ui, None, None).unwrap();
    f.sink
        .apply(f.core.finish_ui_priming(ui).unwrap())
        .await
        .unwrap();
    registration.binding
}
async fn repaint(f: &Fixture, binding: SessionBinding, command: &str, focus_yes: bool) {
    f.sink
        .apply(
            f.core
                .observe_output(binding, output(command, focus_yes), now())
                .unwrap(),
        )
        .await
        .unwrap();
}
fn bound(f: &Fixture, session: SessionBinding) -> ApprovalActionBinding {
    let record = f
        .core
        .details(session.session)
        .unwrap()
        .approval
        .record
        .unwrap();
    let r = record.data();
    ApprovalActionBinding {
        session,
        candidate_key: r.candidate.key.clone(),
        source_epoch: r.candidate.source_epoch,
        sig: r.sig.clone(),
    }
}
fn issue(f: &Fixture, binding: SessionBinding, action: OneTapAction) -> String {
    let b = bound(f, binding);
    f.manager
        .issue(
            binding,
            &b.sig,
            &b.sig,
            b.source_epoch,
            action,
            *f.clock.lock().unwrap(),
        )
        .unwrap()
}
fn pending(f: &Fixture, binding: SessionBinding) -> bool {
    f.core
        .details(binding.session)
        .unwrap()
        .approval
        .record
        .is_some()
}
fn frames(f: &Fixture) -> Vec<Vec<u8>> {
    f.transport
        .frames
        .lock()
        .unwrap()
        .iter()
        .map(|m| m.data.clone())
        .collect()
}
fn body(response: &Response) -> serde_json::Value {
    serde_json::from_slice(&response.body).unwrap()
}
fn error(response: &Response, status: u16, code: &str) {
    assert_eq!(
        response.status,
        status,
        "{}",
        String::from_utf8_lossy(&response.body)
    );
    assert_eq!(body(response)["error"], code);
}
async fn call(f: &Fixture, token: &str) -> Response {
    let response = f
        .http
        .one_tap_guarded(token, &TaskCancellation::default())
        .await;
    f.tasks.drain().await;
    response
}

#[test]
fn path_validation_is_available_before_method_and_host_guards() {
    for path in [
        "/api/approval-action/",
        "/api/approval-action/a/b",
        "/other",
    ] {
        error(
            &one_tap_token(path).unwrap_err(),
            401,
            "invalid_action_token",
        );
    }
    assert_eq!(one_tap_token("/api/approval-action/a.b").unwrap(), "a.b");
}

#[tokio::test]
async fn successful_one_tap_commits_shared_core_ledger_ui_and_nonce_once() {
    let f = fixture();
    let session = native(&f, "git status").await;
    let token = issue(&f, session, OneTapAction::Approve);
    let claim = f.manager.verify(&token, now()).unwrap();
    let response = call(&f, &token).await;
    assert_eq!(response.status, 200);
    assert_eq!(
        body(&response),
        json!({"ok":true,"session_id":session.session.0,"action":"approve"})
    );
    assert_eq!(frames(&f), vec![b"\r".to_vec()]);
    assert!(!pending(&f, session));
    assert_eq!(f.manager.consume(&claim, now()), Err(TokenError::Consumed));
    f.tasks.drain().await;
    let rows = f
        .store
        .approvals_by_live_session(session.session, 10, false)
        .unwrap()
        .unwrap();
    assert_eq!(rows[0].selected_text, "\r");
    assert_eq!(rows[0].state, "resolved");
    assert_eq!(f.sink.consumed.load(Ordering::SeqCst), 1);
    assert!(f.sink.messages.lock().unwrap().iter().any(|m| {
        m.approval_state
            .as_ref()
            .is_some_and(|a| a.close.as_ref().is_some_and(|c| c.reason == "answered"))
    }));
    // Go checks the pending record before consuming: ordinary successful replay
    // reports no pending approval, rather than action_already_used.
    error(&call(&f, &token).await, 409, "approval_not_pending");
    assert_eq!(frames(&f).len(), 1);
}

#[tokio::test]
async fn invalid_expired_and_mismatched_tokens_never_send_or_consume() {
    let f = fixture();
    let session = native(&f, "git status").await;
    let token = issue(&f, session, OneTapAction::Approve);
    for invalid in ["".to_string(), "bad.token".into(), format!("{token}x")] {
        error(&call(&f, &invalid).await, 401, "invalid_action_token");
    }
    let b = bound(&f, session);
    for (sid, aid, sig, epoch) in [
        (session.session, "different", b.sig.as_str(), b.source_epoch),
        (session.session, "wrong", "wrong", b.source_epoch),
        (
            LiveSessionId(987),
            b.sig.as_str(),
            b.sig.as_str(),
            b.source_epoch,
        ),
        (
            session.session,
            b.sig.as_str(),
            b.sig.as_str(),
            ApprovalSourceEpoch(b.source_epoch.0 + 1),
        ),
    ] {
        let token = f
            .manager
            .issue(
                SessionBinding {
                    session: sid,
                    ..session
                },
                aid,
                sig,
                epoch,
                OneTapAction::Approve,
                now(),
            )
            .unwrap();
        error(&call(&f, &token).await, 409, "approval_not_pending");
        let claim = f.manager.verify(&token, now()).unwrap();
        f.manager.consume(&claim, now()).unwrap();
    }
    *f.clock.lock().unwrap() = now() + ONE_TAP_TTL;
    error(&call(&f, &token).await, 401, "invalid_action_token");
    assert!(frames(&f).is_empty());
    assert!(pending(&f, session));
}

#[tokio::test]
async fn failed_send_leaves_nonce_and_reservation_retryable() {
    let f = fixture();
    let session = native(&f, "git status").await;
    let token = issue(&f, session, OneTapAction::Reject);
    f.transport.fail.store(true, Ordering::SeqCst);
    error(&call(&f, &token).await, 409, "action_not_applied");
    assert!(frames(&f).is_empty());
    assert!(pending(&f, session));
    assert_eq!(call(&f, &token).await.status, 200);
    assert_eq!(frames(&f), vec![b"2\r".to_vec()]);
}

#[tokio::test]
async fn high_risk_approval_requires_hub_but_rejection_is_allowed() {
    let f = fixture();
    let session = native(&f, "rm -rf /synthetic/owned-output").await;
    let approve = issue(&f, session, OneTapAction::Approve);
    error(
        &call(&f, &approve).await,
        403,
        "high_risk_requires_in_app_confirmation",
    );
    assert!(frames(&f).is_empty());
    assert!(pending(&f, session));
    let reject = issue(&f, session, OneTapAction::Reject);
    assert_eq!(call(&f, &reject).await.status, 200);
    assert_eq!(frames(&f), vec![b"2\r".to_vec()]);
}

#[tokio::test]
async fn expiry_is_rechecked_after_successful_send_and_releases_the_lease() {
    for (after, succeeds) in [
        (now() + ONE_TAP_TTL - Duration::from_nanos(1), true),
        (now() + ONE_TAP_TTL, false),
    ] {
        let f = fixture();
        let session = native(&f, "git status").await;
        let token = issue(&f, session, OneTapAction::Approve);
        *f.transport.hook.lock().unwrap() = Some(Arc::new({
            let clock = f.clock.clone();
            move |_| *clock.lock().unwrap() = after
        }));
        let response = call(&f, &token).await;
        assert_eq!(frames(&f), vec![b"\r".to_vec()]);
        if succeeds {
            assert_eq!(response.status, 200);
            assert!(!pending(&f, session));
        } else {
            error(&response, 401, "invalid_action_token");
            assert!(pending(&f, session));
            *f.transport.hook.lock().unwrap() = None;
            // The original claim was not consumed, although input was sent.
            let claim = f.manager.verify(&token, now()).unwrap();
            f.manager.consume(&claim, now()).unwrap();
            let fresh = issue(&f, session, OneTapAction::Reject);
            assert_eq!(call(&f, &fresh).await.status, 200);
        }
    }
}

#[tokio::test]
async fn consumed_nonce_with_still_pending_record_is_checked_only_after_send() {
    let f = fixture();
    let session = native(&f, "git status").await;
    let token = issue(&f, session, OneTapAction::Approve);
    let claim = f.manager.verify(&token, now()).unwrap();
    f.manager.consume(&claim, now()).unwrap();
    error(&call(&f, &token).await, 409, "action_already_used");
    assert_eq!(frames(&f), vec![b"\r".to_vec()]);
    assert!(pending(&f, session));
    let fresh = issue(&f, session, OneTapAction::Reject);
    assert_eq!(call(&f, &fresh).await.status, 200);
}

#[tokio::test]
async fn replacement_during_send_survives_and_the_old_nonce_stays_consumed() {
    let f = fixture();
    let session = native(&f, "git status").await;
    let before = bound(&f, session);
    let token = issue(&f, session, OneTapAction::Approve);
    let claim = f.manager.verify(&token, now()).unwrap();
    *f.transport.hook.lock().unwrap() = Some(Arc::new({
        let core = f.core.clone();
        move |binding| {
            // Drop only the un-applied replacement effects in this focused race;
            // the shared core retains its actual replacement candidate.
            drop(
                core.observe_output(binding, output("git diff", true), now())
                    .unwrap(),
            );
        }
    }));
    error(&call(&f, &token).await, 409, "approval_not_pending");
    assert_ne!(bound(&f, session).candidate_key, before.candidate_key);
    assert!(pending(&f, session));
    assert_eq!(f.manager.consume(&claim, now()), Err(TokenError::Consumed));
    *f.transport.hook.lock().unwrap() = None;
    let fresh = issue(&f, session, OneTapAction::Reject);
    assert_eq!(call(&f, &fresh).await.status, 200);
}

#[tokio::test]
async fn one_tap_resolves_focus_after_the_actual_core_input_fifo() {
    let f = fixture();
    let session = native(&f, "git status").await;
    let before = bound(&f, session);
    let token = issue(&f, session, OneTapAction::Approve);
    let cancel = TaskCancellation::default();
    let predecessor = f.core.submit(
        session,
        InputRequest {
            bytes: b"not sent".to_vec(),
            authority: InputAuthority::Internal,
        },
        now(),
        &cancel,
    );
    let mut action = Box::pin(f.http.one_tap_guarded(&token, &cancel));
    assert!(futures_util::poll!(&mut action).is_pending());
    repaint(&f, session, "git status", false).await;
    assert_eq!(bound(&f, session), before);
    drop(predecessor);
    assert_eq!(action.await.status, 200);
    f.tasks.drain().await;
    assert_eq!(frames(&f), vec![b"1\r".to_vec()]);
}

#[tokio::test]
async fn cancelled_queued_action_can_be_retried_with_the_same_token() {
    let f = fixture();
    let session = native(&f, "git status").await;
    let token = issue(&f, session, OneTapAction::Approve);
    let cancel = TaskCancellation::default();
    let predecessor = f.core.submit(
        session,
        InputRequest {
            bytes: b"not sent".to_vec(),
            authority: InputAuthority::Internal,
        },
        now(),
        &cancel,
    );
    let mut action = Box::pin(f.http.one_tap_guarded(&token, &cancel));
    assert!(futures_util::poll!(&mut action).is_pending());
    cancel.cancel();
    error(&action.await, 409, "action_not_applied");
    drop(predecessor);
    assert!(frames(&f).is_empty());
    assert_eq!(call(&f, &token).await.status, 200);
}

#[tokio::test]
async fn dropped_send_future_releases_actual_core_reservation_without_consuming() {
    let f = fixture();
    let session = native(&f, "git status").await;
    let token = issue(&f, session, OneTapAction::Approve);
    f.transport.pause.store(true, Ordering::SeqCst);
    let cancel = TaskCancellation::default();
    let mut action = Box::pin(f.http.one_tap_guarded(&token, &cancel));
    assert!(futures_util::poll!(&mut action).is_pending());
    f.transport.entered.notified().await;
    drop(action);
    assert!(pending(&f, session));
    assert!(frames(&f).is_empty());
    assert_eq!(call(&f, &token).await.status, 200);
}

#[tokio::test]
async fn post_send_cancellation_and_http_drop_do_not_discard_committed_effects() {
    let f = fixture();
    let session = native(&f, "git status").await;
    let token = issue(&f, session, OneTapAction::Approve);
    f.sink.pause.store(true, Ordering::SeqCst);
    // Clear the notifications left by fixture setup before checking this drain.
    while futures_util::poll!(Box::pin(f.sink.completed.notified())).is_ready() {}
    let cancel = TaskCancellation::default();
    *f.transport.hook.lock().unwrap() = Some(Arc::new({
        let cancel = cancel.clone();
        move |_| cancel.cancel()
    }));
    let mut action = Box::pin(f.http.one_tap_guarded(&token, &cancel));
    assert!(futures_util::poll!(&mut action).is_pending());
    f.sink.entered.notified().await;
    assert!(!pending(&f, session));
    drop(action);
    f.sink.resume.notify_one();
    tokio::time::timeout(Duration::from_secs(5), f.sink.completed.notified())
        .await
        .unwrap();
    f.tasks.drain().await;
    let rows = f
        .store
        .approvals_by_live_session(session.session, 10, false)
        .unwrap()
        .unwrap();
    assert_eq!(rows[0].state, "resolved");
    assert_eq!(f.sink.consumed.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn committed_action_reports_effect_failure_without_retry_or_false_rollback() {
    let f = fixture();
    let session = native(&f, "git status").await;
    let token = issue(&f, session, OneTapAction::Approve);
    f.sink.fail.store(true, Ordering::SeqCst);
    assert_eq!(call(&f, &token).await.status, 200);
    assert!(!pending(&f, session));
    assert_eq!(f.warnings.load(Ordering::SeqCst), 1);
    assert_eq!(f.sink.consumed.load(Ordering::SeqCst), 1);
    assert_eq!(frames(&f).len(), 1);
}

#[tokio::test]
async fn dropping_the_returned_action_lease_releases_it_before_another_action() {
    let f = fixture();
    let session = native(&f, "git status").await;
    let cancel = TaskCancellation::default();
    let request = NativeActionRequest {
        binding: bound(&f, session),
        selection: NativeActionSelection::ApproveOnce,
        origin: NativeActionOrigin::OneTap {
            nonce: "synthetic".into(),
        },
    };
    let action = f
        .core
        .prepare_and_send(request.clone(), &cancel)
        .await
        .unwrap();
    drop(ActionLease::new(f.core.clone(), action));
    let retry = f.core.prepare_and_send(request, &cancel).await.unwrap();
    f.core.release(retry);
    assert!(pending(&f, session));
}

#[derive(Default)]
struct Rules {
    calls: Mutex<Vec<(String, String)>>,
    error: Mutex<Option<String>>,
}
impl ApprovalBatchRules for Rules {
    fn add_and_reload(&self, command: &str, cwd: &str) -> Result<ApprovalAutoRule, String> {
        self.calls
            .lock()
            .unwrap()
            .push((command.into(), cwd.into()));
        if let Some(error) = self.error.lock().unwrap().clone() {
            return Err(error);
        }
        Ok(ApprovalAutoRule {
            id: "synthetic-rule".into(),
            command: command.into(),
            risk: vec!["low".into()],
            working_dir: cwd.into(),
        })
    }
}
fn signature(f: &Fixture, session: SessionBinding) -> String {
    let detail = f.core.details(session.session).unwrap();
    batch_signature(
        &detail.snapshot.provider,
        &detail.snapshot.cwd,
        &detail.approval.record.unwrap().data().summary,
    )
}
async fn batch(f: &Fixture, rules: &Rules, body: Vec<u8>) -> Response {
    let result = f
        .http
        .batch_authenticated(
            &Request {
                method: "POST".into(),
                path: "/api/approval/batch".into(),
                body,
                ..Default::default()
            },
            rules,
            &TaskCancellation::default(),
        )
        .await;
    f.tasks.drain().await;
    result
}

#[tokio::test]
async fn batch_only_approves_matching_low_risk_and_retains_other_risks() {
    let f = fixture();
    let low = shell(&f, "git status").await;
    let other_low = shell(&f, "git status").await;
    let mid = shell(&f, "git commit -m synthetic").await;
    let high = shell(&f, "rm -rf /synthetic/owned-output").await;
    let rules = Rules::default();
    let response = batch(
        &f,
        &rules,
        serde_json::to_vec(&json!({"signature":signature(&f, low),"action":"approve"})).unwrap(),
    )
    .await;
    assert_eq!(body(&response), json!({"ok":true,"matched":2,"applied":2}));
    assert!(!pending(&f, low));
    assert!(!pending(&f, other_low));
    for session in [mid, high] {
        let response = batch(
            &f,
            &rules,
            serde_json::to_vec(&json!({"signature":signature(&f, session),"action":"approve"}))
                .unwrap(),
        )
        .await;
        assert_eq!(body(&response), json!({"ok":true,"matched":1,"applied":0}));
        assert!(pending(&f, session));
    }
    assert!(rules.calls.lock().unwrap().is_empty());
    assert_eq!(frames(&f).len(), 2);
}

#[tokio::test]
async fn audit_n08_n01_batch_and_add_rule_act_only_on_a_confirmed_unmasked_low_command() {
    let f = fixture();
    let rules = Rules::default();
    // N08: a `Run:` line above a prompt with no heading. Two sessions show the
    // same text, and the transcript holds a pending call of that text as well.
    pend_in_next_session(&f, "git status", 0);
    pend_in_next_session(&f, "git status", 1);
    let inline = native(&f, "git status").await;
    let other_inline = native(&f, "git status").await;
    // N01: confirmed by the transcript, but the part shown as [REDACTED] is a
    // second command. Its masked text alone would be low.
    let masked = shell(&f, "git status token=x|./run.sh").await;
    for (session, matched) in [(inline, 2), (masked, 1)] {
        let summary = f
            .core
            .details(session.session)
            .unwrap()
            .approval
            .record
            .unwrap()
            .data()
            .summary
            .clone();
        assert_eq!(summary.risk, "mid", "{}", summary.command);
        assert!(!summary.command.contains("run.sh"));
        let sig = signature(&f, session);
        let response = batch(
            &f,
            &rules,
            serde_json::to_vec(&json!({"signature":sig,"action":"approve"})).unwrap(),
        )
        .await;
        assert_eq!(
            body(&response),
            json!({"ok":true,"matched":matched,"applied":0})
        );
        let response = batch(
            &f,
            &rules,
            serde_json::to_vec(&json!({"signature":sig,"action":"auto_rule"})).unwrap(),
        )
        .await;
        error(&response, 403, "auto_rule_requires_low_risk");
    }
    for session in [inline, other_inline, masked] {
        assert!(pending(&f, session));
    }
    assert!(rules.calls.lock().unwrap().is_empty());
    assert!(frames(&f).is_empty());
}

#[tokio::test]
async fn deny_session_preserves_the_source_or_signature_matching_quirk() {
    let f = fixture();
    let target = native(&f, "git status").await;
    let by_signature = native(&f, "git diff").await;
    let untouched = native(&f, "git log").await;
    let response = batch(&f, &Rules::default(), serde_json::to_vec(&json!({
        "signature": signature(&f, by_signature), "action":"deny_session", "session_id":target.session.0,
    })).unwrap()).await;
    assert_eq!(body(&response), json!({"ok":true,"matched":2,"applied":2}));
    assert!(!pending(&f, target));
    assert!(!pending(&f, by_signature));
    assert!(pending(&f, untouched));
    assert_eq!(frames(&f), vec![b"2\r".to_vec(), b"2\r".to_vec()]);
}

#[tokio::test]
async fn batch_keeps_disconnected_after_matching_count_but_excludes_stale_screens() {
    let f = fixture();
    let first = shell(&f, "git status").await;
    let disconnected = shell(&f, "git status").await;
    let stale = shell(&f, "git status").await;
    let sig = signature(&f, first);
    *f.transport.hook.lock().unwrap() = Some(Arc::new({
        let core = f.core.clone();
        move |_| {
            // The snapshot already counted both live records. Normal disconnect
            // closes the second, but must not retroactively reduce matched.
            drop(core.disconnected(disconnected, now()).unwrap());
        }
    }));
    let bytes = b"\x1b[2J\x1b[Hno prompt here".to_vec();
    f.sink
        .apply(
            f.core
                .observe_output(
                    stale,
                    OutputChunk {
                        total_pty_bytes: bytes.len() as i64,
                        bytes,
                    },
                    now(),
                )
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(
        pending(&f, stale),
        "one missing redraw does not close the record yet"
    );
    let response = batch(
        &f,
        &Rules::default(),
        serde_json::to_vec(&json!({"signature":sig,"action":"approve"})).unwrap(),
    )
    .await;
    *f.transport.hook.lock().unwrap() = None;
    assert_eq!(body(&response), json!({"ok":true,"matched":2,"applied":1}));
    assert_eq!(frames(&f), vec![b"\r".to_vec()]);
    assert!(!pending(&f, first));
    assert!(!pending(&f, disconnected));
    assert!(pending(&f, stale));
}

#[tokio::test]
async fn batch_auto_rule_requires_live_low_risk_and_propagates_real_adapter_result() {
    let f = fixture();
    let mid = shell(&f, "git commit -m synthetic").await;
    let rules = Rules::default();
    let response = batch(
        &f,
        &rules,
        serde_json::to_vec(&json!({"signature":signature(&f, mid),"action":"auto_rule"})).unwrap(),
    )
    .await;
    error(&response, 403, "auto_rule_requires_low_risk");
    assert!(rules.calls.lock().unwrap().is_empty());
    let low = shell(&f, "git status").await;
    let request =
        serde_json::to_vec(&json!({"signature":signature(&f, low),"action":"auto_rule"})).unwrap();
    *rules.error.lock().unwrap() = Some("synthetic policy save failed".into());
    let response = batch(&f, &rules, request.clone()).await;
    error(&response, 400, "auto_rule_not_added");
    assert_eq!(body(&response)["detail"], "synthetic policy save failed");
    *rules.error.lock().unwrap() = None;
    let response = batch(&f, &rules, request).await;
    assert_eq!(response.status, 200);
    assert_eq!(
        body(&response),
        json!({"ok":true,"matched":1,"rule":{"id":"synthetic-rule","command":"git status","risk":["low"],"working_dir":"/synthetic/project"}})
    );
    assert_eq!(rules.calls.lock().unwrap().len(), 2);
    assert!(pending(&f, low));
    assert!(frames(&f).is_empty());
}

#[tokio::test]
async fn malformed_or_oversized_batch_has_no_side_effects_and_first_value_is_accepted() {
    let f = fixture();
    let rules = Rules::default();
    for input in [
        b"{".to_vec(),
        b"[]".to_vec(),
        b"{\"session_id\":1.5}".to_vec(),
    ] {
        error(&batch(&f, &rules, input).await, 400, "bad_request");
    }
    for input in [b"null".as_slice(), b"{}", b"{\"action\":\"other\"}"] {
        error(
            &batch(&f, &rules, input.to_vec()).await,
            400,
            "invalid_batch_request",
        );
    }
    let mut large = b"{\"signature\":\"a\",\"action\":\"auto_rule\",\"unknown\":\"".to_vec();
    large.extend(std::iter::repeat_n(
        b'x',
        super::super::http::JSON_BODY_LIMIT,
    ));
    large.extend_from_slice(b"\"}");
    error(&batch(&f, &rules, large).await, 400, "bad_request");
    let response = batch(
        &f,
        &rules,
        b"{\"SIGNATURE\":\"a\",\"ACTION\":\"approve\",\"SESSION_ID\":null} {malformed trailing"
            .to_vec(),
    )
    .await;
    assert_eq!(body(&response), json!({"ok":true,"matched":0,"applied":0}));
    error(
        &batch(
            &f,
            &rules,
            b"{\"action\":\"deny_session\",\"session_id\":0}".to_vec(),
        )
        .await,
        400,
        "invalid_batch_action",
    );
    assert!(rules.calls.lock().unwrap().is_empty());
    assert!(frames(&f).is_empty());
}

fn oracle() -> serde_json::Value {
    serde_json::from_str(include_str!(
        "../../tests/fixtures/services/approval-actions/go_oracle.json"
    ))
    .unwrap()
}

#[test]
fn error_status_and_body_match_extracted_fixed_go_writer() {
    let oracle = oracle();
    for case in oracle["errors"].as_array().unwrap() {
        let response = match case["name"].as_str().unwrap() {
            "invalid" => token_error(TokenError::Invalid),
            "expired" => token_error(TokenError::Expired),
            "consumed" => token_error(TokenError::Consumed),
            "high_risk" => action_error(ApprovalActionError::HighRisk),
            "not_pending" => action_error(ApprovalActionError::StaleCandidate),
            "other" => action_error(ApprovalActionError::Reserved),
            _ => panic!("unexpected oracle error case"),
        };
        assert_eq!(response.status, case["status"].as_u64().unwrap() as u16);
        assert_eq!(body(&response), case["body"]);
    }
}

#[test]
fn batch_decode_and_signatures_match_extracted_fixed_go_helpers() {
    let oracle = oracle();
    for case in oracle["decode"].as_array().unwrap() {
        let result = decode_json::<BatchRequest>(&Request {
            body: case["input"].as_str().unwrap().as_bytes().to_vec(),
            ..Default::default()
        });
        assert_eq!(result.is_ok(), case["ok"].as_bool().unwrap(), "{case}");
        if let Ok(request) = result {
            assert_eq!(request.signature, case["signature"]);
            assert_eq!(request.action, case["action"]);
            assert_eq!(request.session_id, case["session_id"]);
        }
    }
    for case in oracle["signatures"].as_array().unwrap() {
        let summary = proto::ApprovalSummary {
            command: case["command"].as_str().unwrap().into(),
            risk: case["risk"].as_str().unwrap().into(),
            ..Default::default()
        };
        assert_eq!(
            batch_signature(
                case["provider"].as_str().unwrap(),
                case["cwd"].as_str().unwrap(),
                &summary
            ),
            case["signature"]
        );
    }
}

#[test]
fn nanosecond_expiry_boundary_matches_extracted_fixed_go_consumption() {
    let oracle = oracle();
    for case in oracle["expiry"].as_array().unwrap() {
        let manager = OneTapManager::new().unwrap();
        let token = manager
            .issue(
                SessionBinding {
                    session: LiveSessionId(1),
                    incarnation: SessionIncarnation(1),
                    wrapper: WrapperConnectionId(1),
                },
                "sig",
                "sig",
                ApprovalSourceEpoch(1),
                OneTapAction::Approve,
                now(),
            )
            .unwrap();
        let claim = manager.verify(&token, now()).unwrap();
        let offset = case["offset_nanos"].as_i64().unwrap();
        let expires = now() + ONE_TAP_TTL;
        let after = if offset < 0 {
            expires - Duration::from_nanos(offset.unsigned_abs())
        } else {
            expires + Duration::from_nanos(offset as u64)
        };
        let result = manager.consume(&claim, after);
        assert_eq!(result.is_ok(), case["result"] == "ok");
        assert_eq!(manager.consume(&claim, now()).is_err(), case["used"] == 1);
    }
}

#[tokio::test]
async fn served_one_tap_ignores_body_and_survives_http_disconnect_until_effect_drain() {
    use crate::hub::{ServiceRouter, task_owner::HubTaskOwner, transport};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let f = fixture();
    let binding = native(&f, "git status").await;
    let token = issue(&f, binding, OneTapAction::Approve);
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let paths = RuntimePaths::trial(f._root.path(), port, f._installed.path()).unwrap();
    let config = Arc::new(
        crate::config::ConfigStore::load_or_create(paths.clone(), || {
            Ok("synthetic-http-token".into())
        })
        .unwrap(),
    );
    let owner = HubTaskOwner::new(tokio::runtime::Handle::current());
    let actions = Arc::new(ApprovalActionHttp::new(
        f.core.clone(),
        f.sink.clone(),
        Arc::new(owner.approval_effects()),
        f.manager.clone(),
        Arc::new(now),
        Arc::new(|_| {}),
    ));
    let router = Arc::new(
        ServiceRouter::new(config, paths, f.core.clone(), port)
            .unwrap()
            .with_approval_actions(actions, Arc::new(Rules::default()))
            .with_task_owner(owner.handle()),
    );
    let cancel = crate::process::Cancellation::default();
    let server = tokio::spawn(transport::serve(
        listener,
        router,
        f.sink.clone(),
        cancel.clone(),
    ));
    // Source one-tap ignores a body, including a declared body that never arrives.
    let mut invalid = tokio::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
        .await
        .unwrap();
    invalid.write_all(b"GET /api/approval-action/ HTTP/1.1\r\nHost: invalid.example\r\nContent-Length: 900000\r\nConnection: close\r\n\r\n").await.unwrap();
    let mut reply = [0u8; 256];
    let n = tokio::time::timeout(Duration::from_secs(3), invalid.read(&mut reply))
        .await
        .unwrap()
        .unwrap();
    assert!(String::from_utf8_lossy(&reply[..n]).starts_with("HTTP/1.1 401"));
    drop(invalid);
    f.transport.pause.store(true, Ordering::SeqCst);
    let mut client = tokio::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
        .await
        .unwrap();
    client.write_all(format!("POST /api/approval-action/{token} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: 900000\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
    tokio::time::timeout(Duration::from_secs(3), f.transport.entered.notified())
        .await
        .unwrap();
    assert_eq!(owner.snapshot().requests.running, 1);
    drop(client);
    owner.stop_requests();
    f.transport.resume.notify_one();
    let requests = tokio::time::timeout(Duration::from_secs(3), owner.drain_requests())
        .await
        .unwrap();
    assert_eq!(requests.completed, 1);
    assert_eq!(requests.cancelled, 0);
    owner.stop_effects().unwrap();
    let effects = owner.drain_effects().await;
    assert_eq!(effects.completed, 1);
    assert_eq!(effects.cancelled, 0);
    assert_eq!(frames(&f), vec![b"\r".to_vec()]);
    assert!(!pending(&f, binding));
    let rows = f
        .store
        .approvals_by_live_session(binding.session, 10, false)
        .unwrap()
        .unwrap();
    assert_eq!(rows[0].state, "resolved");
    assert_eq!(rows[0].selected_text, "\r");
    cancel.cancel();
    server.await.unwrap().unwrap();
}

struct ServedOneTap {
    port: u16,
    client: reqwest::Client,
    owner: crate::hub::task_owner::HubTaskOwner,
    cancel: crate::process::Cancellation,
    server: Option<tokio::task::JoinHandle<std::io::Result<()>>>,
}
impl Drop for ServedOneTap {
    fn drop(&mut self) {
        // Assertion failures must not leave a detached loopback server running.
        self.cancel.cancel();
        if let Some(server) = self.server.take() {
            server.abort();
        }
    }
}
impl ServedOneTap {
    async fn start(f: &Fixture) -> Self {
        use crate::hub::{ServiceRouter, task_owner::HubTaskOwner, transport};
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let paths = RuntimePaths::trial(f._root.path(), port, f._installed.path()).unwrap();
        let config = Arc::new(
            crate::config::ConfigStore::load_or_create(paths.clone(), || {
                Ok("synthetic-one-tap-ordinary-token".into())
            })
            .unwrap(),
        );
        let owner = HubTaskOwner::new(tokio::runtime::Handle::current());
        let router = Arc::new(
            ServiceRouter::new(config, paths, f.core.clone(), port)
                .unwrap()
                .with_approval_actions(f.http.clone(), Arc::new(Rules::default()))
                .with_task_owner(owner.handle()),
        );
        let cancel = crate::process::Cancellation::default();
        let server = tokio::spawn(transport::serve(
            listener,
            router,
            f.sink.clone(),
            cancel.clone(),
        ));
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap();
        Self {
            port,
            client,
            owner,
            cancel,
            server: Some(server),
        }
    }
    async fn post(&self, f: &Fixture, token: &str) -> (u16, serde_json::Value) {
        // Deliberately omit ordinary Hub credentials: only the signed capability
        // authorizes this route. The client has no proxy, redirect or cookie jar.
        let response = self
            .client
            .post(format!(
                "http://127.0.0.1:{}/api/approval-action/{token}",
                self.port
            ))
            .send()
            .await
            .unwrap();
        let status = response.status().as_u16();
        let body = response.json().await.unwrap();
        f.tasks.drain().await;
        (status, body)
    }
    async fn stop(mut self) {
        self.owner.stop_requests();
        tokio::time::timeout(Duration::from_secs(3), self.owner.drain_requests())
            .await
            .unwrap();
        self.owner.stop_effects().unwrap();
        tokio::time::timeout(Duration::from_secs(3), self.owner.drain_effects())
            .await
            .unwrap();
        self.cancel.cancel();
        tokio::time::timeout(Duration::from_secs(3), self.server.take().unwrap())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    }
}

#[tokio::test]
async fn served_one_tap_rejects_each_tampered_signed_field_without_consuming_the_valid_token() {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    let f = fixture();
    let binding = native(&f, "git status").await;
    let original = bound(&f, binding);
    let token = issue(&f, binding, OneTapAction::Approve);
    let (encoded, signature) = token.split_once('.').unwrap();
    let claim: serde_json::Value =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(encoded).unwrap()).unwrap();
    let served = ServedOneTap::start(&f).await;
    let messages = f.sink.messages.lock().unwrap().len();
    let rows_before = f
        .store
        .approvals_by_live_session(binding.session, 10, false)
        .unwrap()
        .unwrap();
    for (field, value) in [
        ("v", json!(3)),
        ("sid", json!(binding.session.0 + 1)),
        ("inc", json!(binding.incarnation.0 + 1)),
        ("aid", json!("different-approval")),
        ("sig", json!("different-signature")),
        ("ep", json!(original.source_epoch.0 + 1)),
        ("act", json!("reject")),
        ("exp", json!(1_800_000_000)),
        ("n", json!("different-nonce")),
    ] {
        let mut altered = claim.clone();
        altered[field] = value;
        let invalid = format!(
            "{}.{signature}",
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(&altered).unwrap())
        );
        let (status, body) = served.post(&f, &invalid).await;
        assert_eq!(status, 401, "signed field {field}");
        assert_eq!(
            body["error"], "invalid_action_token",
            "signed field {field}"
        );
        assert_eq!(bound(&f, binding), original, "signed field {field}");
        assert!(frames(&f).is_empty(), "signed field {field}");
        assert_eq!(f.sink.consumed.load(Ordering::SeqCst), 0);
        assert_eq!(f.sink.messages.lock().unwrap().len(), messages);
        let rows = f
            .store
            .approvals_by_live_session(binding.session, 10, false)
            .unwrap()
            .unwrap();
        assert_eq!(rows.len(), rows_before.len());
        assert_eq!(rows[0].state, rows_before[0].state);
        assert_eq!(rows[0].selected_text, rows_before[0].selected_text);
    }
    let mut signature_bytes = URL_SAFE_NO_PAD.decode(signature).unwrap();
    signature_bytes[0] ^= 1;
    let invalid = format!("{encoded}.{}", URL_SAFE_NO_PAD.encode(signature_bytes));
    assert_eq!(served.post(&f, &invalid).await.0, 401);
    *f.clock.lock().unwrap() = now() + ONE_TAP_TTL;
    assert_eq!(served.post(&f, &token).await.0, 401);
    assert!(frames(&f).is_empty());
    assert_eq!(bound(&f, binding), original);
    *f.clock.lock().unwrap() = now();
    assert_eq!(served.post(&f, &token).await.0, 200);
    assert_eq!(frames(&f), vec![b"\r".to_vec()]);
    assert_eq!(f.sink.consumed.load(Ordering::SeqCst), 1);
    assert_eq!(served.post(&f, &token).await.0, 409);
    assert_eq!(frames(&f).len(), 1);
    served.stop().await;
}

#[tokio::test]
async fn served_one_tap_rejects_independently_signed_candidate_mismatches_before_valid_action() {
    let f = fixture();
    let binding = native(&f, "git status").await;
    let original = bound(&f, binding);
    let served = ServedOneTap::start(&f).await;
    for (sid, aid, sig, epoch) in [
        (
            LiveSessionId(987),
            original.sig.as_str(),
            original.sig.as_str(),
            original.source_epoch,
        ),
        (
            binding.session,
            "different-approval",
            original.sig.as_str(),
            original.source_epoch,
        ),
        (
            binding.session,
            original.sig.as_str(),
            "different-signature",
            original.source_epoch,
        ),
        (
            binding.session,
            original.sig.as_str(),
            original.sig.as_str(),
            ApprovalSourceEpoch(original.source_epoch.0 + 1),
        ),
    ] {
        let token = f
            .manager
            .issue(
                SessionBinding {
                    session: sid,
                    ..binding
                },
                aid,
                sig,
                epoch,
                OneTapAction::Approve,
                now(),
            )
            .unwrap();
        let (status, body) = served.post(&f, &token).await;
        assert_eq!(status, 409);
        assert_eq!(body["error"], "approval_not_pending");
        assert!(frames(&f).is_empty());
        assert_eq!(bound(&f, binding), original);
        assert_eq!(f.sink.consumed.load(Ordering::SeqCst), 0);
        // A rejected correctly signed capability was not consumed.
        let claim = f.manager.verify(&token, now()).unwrap();
        f.manager.consume(&claim, now()).unwrap();
    }
    let valid = issue(&f, binding, OneTapAction::Reject);
    assert_eq!(served.post(&f, &valid).await.0, 200);
    assert_eq!(frames(&f), vec![b"2\r".to_vec()]);
    served.stop().await;
}

#[tokio::test]
async fn served_one_tap_rejects_a_previous_incarnation_before_dispatching_to_the_replacement() {
    let f = fixture();
    let old = native(&f, "git status").await;
    let old_approval = bound(&f, old);
    let old_token = issue(&f, old, OneTapAction::Approve);
    // Removing a connected session deliberately permits its wrapper to reattach
    // cold under the same live ID; the real core assigns a fresh incarnation.
    // Effects are not executed here: no real process is cancelled or UI opened.
    drop(f.core.dismiss(old.session, now()).unwrap());
    let replacement = f
        .core
        .reattach(
            ReattachRequest {
                restored_metadata: None,
                message: proto::Message {
                    session_id: old.session.0,
                    provider: "claude".into(),
                    cwd: "/synthetic/project".into(),
                    pid: 7,
                    cols: 120,
                    rows: 30,
                    ..Default::default()
                },
            },
            WrapperConnectionId(2),
            now(),
        )
        .await
        .unwrap();
    assert_eq!(replacement.binding.session, old.session);
    assert_ne!(replacement.binding.incarnation, old.incarnation);
    drop(replacement.after_reattached);
    repaint(&f, replacement.binding, "git status", true).await;
    let replacement_approval = bound(&f, replacement.binding);
    // Keep every existing signed candidate field equal, isolating incarnation.
    assert_eq!(replacement_approval.sig, old_approval.sig);
    assert_eq!(replacement_approval.source_epoch, old_approval.source_epoch);
    let served = ServedOneTap::start(&f).await;
    let (status, _) = served.post(&f, &old_token).await;
    assert_eq!(
        status, 409,
        "a prior incarnation cannot authorize its replacement"
    );
    assert!(frames(&f).is_empty());
    assert_eq!(bound(&f, replacement.binding), replacement_approval);
    assert_eq!(f.sink.consumed.load(Ordering::SeqCst), 0);
    let fresh = issue(&f, replacement.binding, OneTapAction::Reject);
    assert_eq!(served.post(&f, &fresh).await.0, 200);
    assert_eq!(frames(&f), vec![b"2\r".to_vec()]);
    served.stop().await;
}

#[tokio::test]
async fn served_one_tap_preserves_authority_across_a_warm_wrapper_reattach() {
    let f = fixture();
    let old = native(&f, "git status").await;
    let old_approval = bound(&f, old);
    let token = issue(&f, old, OneTapAction::Approve);
    let replacement = f
        .core
        .reattach(
            ReattachRequest {
                restored_metadata: None,
                message: proto::Message {
                    session_id: old.session.0,
                    provider: "claude".into(),
                    cwd: "/synthetic/project".into(),
                    pid: 7,
                    cols: 120,
                    rows: 30,
                    ..Default::default()
                },
            },
            WrapperConnectionId(2),
            now(),
        )
        .await
        .unwrap();
    assert_eq!(replacement.binding.session, old.session);
    assert_eq!(replacement.binding.incarnation, old.incarnation);
    assert_ne!(replacement.binding.wrapper, old.wrapper);
    drop(replacement.after_reattached);
    let current = bound(&f, replacement.binding);
    assert_eq!(current.sig, old_approval.sig);
    assert_eq!(current.source_epoch, old_approval.source_epoch);
    let served = ServedOneTap::start(&f).await;
    let (status, body) = served.post(&f, &token).await;
    assert_eq!(status, 200);
    assert_eq!(body["session_id"], old.session.0);
    assert_eq!(frames(&f), vec![b"\r".to_vec()]);
    assert!(!pending(&f, replacement.binding));
    assert_eq!(f.sink.consumed.load(Ordering::SeqCst), 1);
    served.stop().await;
}

#[tokio::test]
async fn served_batch_keeps_all_matched_items_after_the_socket_waiter_disappears() {
    use crate::hub::{ServiceRouter, task_owner::HubTaskOwner, transport};
    use tokio::io::AsyncWriteExt;
    let f = fixture();
    let one = shell(&f, "git status").await;
    let two = shell(&f, "git status").await;
    let candidates = f.core.pending_native_approval_actions();
    let selected = candidates
        .iter()
        .find(|c| c.binding.session == one)
        .unwrap();
    let signature = batch_signature(&selected.provider, &selected.cwd, &selected.summary);
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let paths = RuntimePaths::trial(f._root.path(), port, f._installed.path()).unwrap();
    let config = Arc::new(
        crate::config::ConfigStore::load_or_create(paths.clone(), || {
            Ok("synthetic-batch-token".into())
        })
        .unwrap(),
    );
    let owner = HubTaskOwner::new(tokio::runtime::Handle::current());
    let actions = Arc::new(ApprovalActionHttp::new(
        f.core.clone(),
        f.sink.clone(),
        Arc::new(owner.approval_effects()),
        f.manager.clone(),
        Arc::new(now),
        Arc::new(|_| {}),
    ));
    let router = Arc::new(
        ServiceRouter::new(config, paths, f.core.clone(), port)
            .unwrap()
            .with_approval_actions(actions, Arc::new(Rules::default()))
            .with_task_owner(owner.handle()),
    );
    let cancel = crate::process::Cancellation::default();
    let server = tokio::spawn(transport::serve(
        listener,
        router,
        f.sink.clone(),
        cancel.clone(),
    ));
    f.transport.pause.store(true, Ordering::SeqCst);
    let body = serde_json::json!({"signature":signature,"action":"approve"}).to_string();
    let mut client = tokio::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
        .await
        .unwrap();
    client.write_all(format!("POST /api/approval/batch?token=synthetic-batch-token HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
    tokio::time::timeout(Duration::from_secs(3), f.transport.entered.notified())
        .await
        .unwrap();
    drop(client);
    owner.stop_requests();
    f.transport.resume.notify_one();
    let requests = tokio::time::timeout(Duration::from_secs(3), owner.drain_requests())
        .await
        .unwrap();
    assert_eq!(requests.completed, 1);
    assert_eq!(requests.cancelled, 0);
    owner.stop_effects().unwrap();
    let effects = owner.drain_effects().await;
    assert_eq!(effects.completed, 2);
    assert_eq!(effects.cancelled, 0);
    assert!(!pending(&f, one));
    assert!(!pending(&f, two));
    assert_eq!(frames(&f), vec![b"\r".to_vec(), b"\r".to_vec()]);
    cancel.cancel();
    server.await.unwrap().unwrap();
}
