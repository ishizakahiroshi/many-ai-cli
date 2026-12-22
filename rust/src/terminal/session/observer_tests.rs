use super::*;
use crate::{
    config::RuntimePaths,
    terminal::{events::CoreEventBus, journal::JournalOptions},
};
pub(super) struct Io;
impl WrapperTransport for Io {
    fn send<'a>(
        &'a self,
        _: SessionBinding,
        _: proto::Message,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async { Ok(()) })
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
        _: WrappedSpawnSpec,
        _: Duration,
        _: &'a HttpWaitCancellation,
    ) -> CoreFuture<'a, SpawnWaitOutcome> {
        Box::pin(async { SpawnWaitOutcome::Failed("synthetic no provider".into()) })
    }
}
pub(super) fn now() -> Timestamp {
    Timestamp::from_unix(1791158400, 0).unwrap()
}
fn fixture() -> (tempfile::TempDir, SessionEngine) {
    fixture_with(EngineOptions::default())
}
fn fixture_with(options: EngineOptions) -> (tempfile::TempDir, SessionEngine) {
    let root = tempfile::tempdir().unwrap();
    let runtime = root.path().join("trial");
    std::fs::create_dir(&runtime).unwrap();
    let paths = RuntimePaths::trial(&runtime, 49688, &root.path().join("installed")).unwrap();
    let core = SessionEngine::new(
        options,
        Arc::new(SessionJournal::new(paths, None, JournalOptions::default())),
        Arc::new(Io),
        Arc::new(Io),
        Arc::new(Io),
        CoreEventBus::new(64).unwrap(),
    );
    (root, core)
}
pub(super) async fn register(core: &SessionEngine, pid: i64) -> SessionBinding {
    core.register(
        RegisterRequest {
            message: proto::Message {
                provider: "claude".into(),
                pid,
                cwd: "synthetic-observation-cwd".into(),
                cols: 120,
                rows: 30,
                ..Default::default()
            },
            spawn_proof: None,
        },
        WrapperConnectionId(pid as u64),
        now(),
    )
    .await
    .unwrap()
    .binding
}
#[tokio::test]
async fn stop_bound_does_not_cancel_a_replacement_wrapper() {
    let (_root, core) = fixture();
    let old = register(&core, 1911).await;
    let previous = core.details(old.session).unwrap().snapshot;
    let reattached = core
        .reattach(
            ReattachRequest {
                restored_metadata: None,
                message: proto::Message {
                    session_id: old.session.0,
                    provider: previous.provider,
                    pid: 1911,
                    cwd: previous.cwd,
                    started_at: previous.started_at,
                    cols: 120,
                    rows: 30,
                    ..Default::default()
                },
            },
            WrapperConnectionId(1912),
            now(),
        )
        .await
        .unwrap();
    assert_eq!(reattached.binding.incarnation, old.incarnation);
    assert_ne!(reattached.binding.wrapper, old.wrapper);
    assert!(matches!(
        core.stop_bound(old, StopReason::Dismissed, now()),
        Err(SessionError::StaleBinding)
    ));
    let effects = core
        .stop_bound(reattached.binding, StopReason::Dismissed, now())
        .unwrap();
    assert!(effects.0.iter().any(|effect| matches!(
        effect,
        CoreEffect::CancelSession { binding, reason: StopReason::Dismissed }
            if *binding == reattached.binding
    )));
}
fn output(core: &SessionEngine, binding: SessionBinding, bytes: Vec<u8>) -> CoreEffects {
    core.observe_output(
        binding,
        OutputChunk {
            bytes,
            total_pty_bytes: 0,
        },
        now(),
    )
    .unwrap()
}

#[tokio::test]
async fn reattach_only_restart_event_follows_existing_registered_in_after_ack_effects() {
    let (_root, core) = fixture();
    let registration = core
        .register(
            RegisterRequest {
                message: proto::Message {
                    provider: "claude".into(),
                    pid: 1711,
                    cwd: "synthetic-observation-cwd".into(),
                    cols: 120,
                    rows: 30,
                    ..Default::default()
                },
                spawn_proof: None,
            },
            WrapperConnectionId(1711),
            now(),
        )
        .await
        .unwrap();
    assert_eq!(registration.registered.r#type, "registered");
    assert!(registration.after_registered.0.iter().any(|effect|matches!(effect,CoreEffect::Notify(CoreEvent::Registered{binding,resumed:false}) if *binding==registration.binding)));
    assert!(
        !registration
            .after_registered
            .0
            .iter()
            .any(|effect| matches!(effect, CoreEffect::Notify(CoreEvent::Reattached(_))))
    );
    let binding = registration.binding;
    let started = registration.snapshot.started_at.clone();
    // Release the first receipt's ordered persistence permit before reattach.
    drop(registration);
    let receipt = core
        .reattach(
            ReattachRequest {
                restored_metadata: None,
                message: proto::Message {
                    session_id: binding.session.0,
                    provider: "claude".into(),
                    pid: 1711,
                    cwd: "synthetic-observation-cwd".into(),
                    started_at: started,
                    cols: 120,
                    rows: 30,
                    ..Default::default()
                },
            },
            WrapperConnectionId(1811),
            now(),
        )
        .await
        .unwrap();
    assert_eq!(receipt.reattached.r#type, "reattach_ack");
    assert_eq!(receipt.binding.incarnation, binding.incarnation);
    assert_ne!(receipt.binding.wrapper, binding.wrapper);
    let events = receipt
        .after_reattached
        .0
        .iter()
        .filter_map(|effect| {
            if let CoreEffect::Notify(event) = effect {
                Some(event)
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert!(
        matches!(events.as_slice(),[CoreEvent::Registered{binding:first,resumed:true},CoreEvent::Reattached(second)] if *first==receipt.binding&&*second==receipt.binding)
    );
    assert!(
        matches!(receipt.after_reattached.0.last(),Some(CoreEffect::Notify(CoreEvent::Reattached(current))) if *current==receipt.binding)
    );
}
fn role(core: &SessionEngine, binding: SessionBinding, parent: LiveSessionId, role: &str) {
    let mut state = lock(&core.state);
    let s = state.session(binding).unwrap();
    s.snapshot.orchestration_id = OrchestrationId("synthetic-orch".into());
    s.snapshot.parent_session_id = parent;
    s.snapshot.role = role.into();
}
async fn submit(core: &SessionEngine, binding: SessionBinding, at: Timestamp) {
    let ui = UiBinding {
        connection: UiConnectionId(99),
        auth_epoch: core.auth_epoch(),
    };
    if !lock(&core.state).uis.contains_key(&ui.connection) {
        core.attach_ui(ui, None, None).unwrap();
    }
    let receipt = core
        .submit(
            binding,
            InputRequest {
                bytes: b"confirmed task\r".to_vec(),
                authority: InputAuthority::Ui(ui),
            },
            at,
            &TaskCancellation::default(),
        )
        .await;
    assert!(matches!(
        receipt.disposition,
        InputDisposition::TransportWritten { .. }
    ));
}
#[tokio::test]
async fn atomic_scrollback_view_and_turn_admission_allow_new_output_but_reject_next_turn() {
    let (_root, core) = fixture();
    let binding = register(&core, 801).await;
    let lines = (0..250)
        .map(|n| format!("line-{n}\r\n"))
        .collect::<String>();
    output(&core, binding, lines.into_bytes());
    let view = core.session_observation_snapshot(binding).unwrap();
    assert_eq!(view.tail.len(), 200);
    assert!(view.tail.iter().any(|s| s.contains("line-249")));
    assert_eq!(view.output_generation, 1);
    output(&core, binding, b"new output same turn".to_vec());
    core.apply_observation_for_turn(
        binding,
        view.confirmed_turn,
        SessionObservation::Workflow(proto::WorkflowProgress::default()),
        now(),
    )
    .unwrap();
    submit(&core, binding, now() + Duration::from_secs(5)).await;
    assert!(matches!(
        core.apply_observation_for_turn(
            binding,
            view.confirmed_turn,
            SessionObservation::Workflow(proto::WorkflowProgress::default()),
            now()
        ),
        Err(SessionError::StaleBinding)
    ));
    let stale = SessionBinding {
        wrapper: WrapperConnectionId(999),
        ..binding
    };
    assert!(matches!(
        core.session_observation_snapshot(stale),
        Err(SessionError::StaleBinding)
    ));
}
#[tokio::test(start_paused = true)]
async fn running_children_keep_cutoff_while_unknown_children_allow_next_actual_submit() {
    let (_root, core) = fixture();
    let binding = register(&core, 811).await;
    core.apply_observation(
        binding,
        SessionObservation::Subagents(proto::SubagentTree {
            nodes: vec![proto::SubagentNode {
                state: "running".into(),
                ..Default::default()
            }],
            ..Default::default()
        }),
        now(),
    )
    .unwrap();
    submit(&core, binding, now() + Duration::from_secs(5)).await;
    let view = core.session_observation_snapshot(binding).unwrap();
    assert_eq!(view.confirmed_turn, 1);
    assert_eq!(view.turn_started_at, now());
    core.apply_observation_for_turn(
        binding,
        view.confirmed_turn,
        SessionObservation::Subagents(proto::SubagentTree {
            nodes: vec![proto::SubagentNode {
                state: "unknown".into(),
                ..Default::default()
            }],
            ..Default::default()
        }),
        now(),
    )
    .unwrap();
    submit(&core, binding, now() + Duration::from_secs(10)).await;
    assert_eq!(
        core.session_observation_snapshot(binding)
            .unwrap()
            .turn_started_at,
        now() + Duration::from_secs(10)
    );
}
#[tokio::test]
async fn vt_header_redirect_masking_duplicate_reset_and_last_50_are_canonical() {
    let (_root, core) = fixture();
    let conductor = register(&core, 821).await;
    let receiver = register(&core, 822).await;
    role(&core, conductor, LiveSessionId(0), "conductor");
    role(&core, receiver, conductor.session, "reviewer");
    let header = format!("Message from sk-{}", "A".repeat(40));
    let effects = output(&core, receiver, header.as_bytes().to_vec());
    assert!(effects.0.iter().any(|e|matches!(e,CoreEffect::Notify(CoreEvent::CrossSessionMessage{binding,..}) if *binding==conductor)));
    assert!(
        core.snapshot(receiver.session)
            .unwrap()
            .cross_session_messages
            .is_empty()
    );
    let messages = core
        .snapshot(conductor.session)
        .unwrap()
        .cross_session_messages;
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].receiver_session_id, receiver.session.0);
    assert_eq!(messages[0].receiver_role, "reviewer");
    assert!(!messages[0].text.contains(&"A".repeat(40)));
    output(&core, receiver, b"\r".to_vec());
    assert_eq!(
        core.snapshot(conductor.session)
            .unwrap()
            .cross_session_messages
            .len(),
        1
    );
    output(
        &core,
        receiver,
        b"\x1b[2J\x1b[HMessage from second".to_vec(),
    );
    output(
        &core,
        receiver,
        format!("\x1b[2J\x1b[H{header}").into_bytes(),
    );
    assert_eq!(
        core.snapshot(conductor.session)
            .unwrap()
            .cross_session_messages
            .len(),
        3
    );
    for n in 0..55 {
        core.apply_observation(
            receiver,
            SessionObservation::CrossSessionMessage(proto::CrossSessionMessage {
                text: format!("Message from sender-{n}"),
                sender: "forged".into(),
                receiver_session_id: 999,
                ..Default::default()
            }),
            now(),
        )
        .unwrap();
    }
    let messages = core
        .snapshot(conductor.session)
        .unwrap()
        .cross_session_messages;
    assert_eq!(messages.len(), 50);
    assert_eq!(messages[0].sender, "sender-5");
    assert_eq!(messages[49].sender, "sender-54");
    assert!(
        messages
            .iter()
            .all(|m| m.receiver_session_id == receiver.session.0)
    );
    core.apply_observation(
        receiver,
        SessionObservation::CrossSessionMessage(proto::CrossSessionMessage {
            text: "Message from sender-54".into(),
            ..Default::default()
        }),
        now(),
    )
    .unwrap();
    assert_eq!(
        core.snapshot(conductor.session)
            .unwrap()
            .cross_session_messages
            .len(),
        50
    );
}
#[tokio::test]
async fn missing_orchestration_or_parent_never_records_body_or_redirects_elsewhere() {
    let (_root, core) = fixture();
    let receiver = register(&core, 831).await;
    output(&core, receiver, b"Message from teammate".to_vec());
    assert!(
        core.snapshot(receiver.session)
            .unwrap()
            .cross_session_messages
            .is_empty()
    );
    role(&core, receiver, LiveSessionId(9999), "child");
    output(
        &core,
        receiver,
        b"\x1b[2J\x1b[HMessage from another".to_vec(),
    );
    assert!(
        core.snapshot(receiver.session)
            .unwrap()
            .cross_session_messages
            .is_empty()
    );
    role(&core, receiver, LiveSessionId(0), "conductor");
    core.apply_observation(
        receiver,
        SessionObservation::CrossSessionMessage(proto::CrossSessionMessage {
            text: "ordinary private body".into(),
            ..Default::default()
        }),
        now(),
    )
    .unwrap();
    assert!(
        core.snapshot(receiver.session)
            .unwrap()
            .cross_session_messages
            .is_empty()
    );
}

#[tokio::test]
async fn empty_native_tree_clears_canonical_state_and_initial_ui_replay() {
    let (_root, core) = fixture();
    let binding = register(&core, 1911).await;
    core.apply_observation(
        binding,
        SessionObservation::Subagents(proto::SubagentTree {
            nodes: vec![proto::SubagentNode {
                id: "child".into(),
                state: "running".into(),
                ..Default::default()
            }],
            ..Default::default()
        }),
        now(),
    )
    .unwrap();
    assert!(core.details(binding.session).unwrap().subagents.is_some());
    let effects = core
        .apply_observation(
            binding,
            SessionObservation::Subagents(proto::SubagentTree::default()),
            now(),
        )
        .unwrap();
    assert!(effects.0.iter().any(|effect| matches!(effect, CoreEffect::Notify(CoreEvent::SubagentsChanged { tree, .. }) if tree.nodes.is_empty())));
    assert!(core.details(binding.session).unwrap().subagents.is_none());
    let ui = core
        .attach_ui(
            UiBinding {
                connection: UiConnectionId(1911),
                auth_epoch: core.auth_epoch(),
            },
            None,
            None,
        )
        .unwrap();
    assert!(
        !ui.ordered_frames
            .iter()
            .any(|frame| frame.r#type == "subagent_tree")
    );
}

#[tokio::test]
async fn terminal_workflow_frame_is_timeout_once_without_completion_notification() {
    for disconnect in [false, true] {
        let (_root, core) = fixture();
        let binding = register(&core, 1921).await;
        let ui = UiBinding {
            connection: UiConnectionId(1921),
            auth_epoch: core.auth_epoch(),
        };
        core.attach_ui(ui, None, None).unwrap();
        core.finish_ui_priming(ui).unwrap();
        let original = proto::WorkflowProgress {
            detected: true,
            source: "journal".into(),
            done: 1,
            total: 3,
            running: 1,
            pending: 1,
            waiting_dynamic: 2,
            percent: 33,
            ..Default::default()
        };
        core.apply_observation(
            binding,
            SessionObservation::Workflow(original.clone()),
            now(),
        )
        .unwrap();
        let effects = if disconnect {
            core.disconnected(binding, now()).unwrap()
        } else {
            core.observe_end(
                binding,
                SessionEnd {
                    declared_state: "completed".into(),
                    exit_code: 0,
                    reason: String::new(),
                },
                now(),
            )
            .unwrap()
        };
        let stored = core.details(binding.session).unwrap().workflow.unwrap();
        assert!(stored.settled);
        assert_eq!(stored.settled_by, "timeout");
        assert_eq!(
            (stored.running, stored.pending, stored.waiting_dynamic),
            (0, 0, 0)
        );
        assert_eq!((stored.done, stored.total, stored.percent), (1, 3, 33));
        assert!(effects.0.iter().any(|effect| matches!(effect, CoreEffect::SendUiBestEffort { message: frame, .. } if frame.r#type == "workflow_progress" && frame.workflow_progress.as_ref() == Some(&stored))));
        assert!(!effects.0.iter().any(|effect| matches!(
            effect,
            CoreEffect::Notify(CoreEvent::WorkflowChanged { .. })
        )));
        assert!(matches!(
            core.apply_observation_for_turn(
                binding,
                0,
                SessionObservation::Workflow(original),
                now()
            ),
            Err(SessionError::StaleBinding)
        ));
        let repeated = core.disconnected(binding, now()).unwrap();
        assert!(!repeated.0.iter().any(|effect| matches!(effect, CoreEffect::SendUiBestEffort { message: frame, .. } if frame.r#type == "workflow_progress")));
    }
}

#[tokio::test]
async fn partial_profile_mirror_failure_reloads_successful_phrase_into_actual_detector() {
    let (root, core) = fixture();
    let core = Arc::new(core);
    let paths = RuntimePaths::trial(
        &root.path().join("trial"),
        49688,
        &root.path().join("installed"),
    )
    .unwrap();
    let config = Arc::new(
        crate::config::ConfigStore::new(paths.clone(), crate::config::Config::default()).unwrap(),
    );
    let warnings = Arc::new(std::sync::Mutex::new(Vec::new()));
    let captured = warnings.clone();
    let owner = crate::application::approval_patterns::ApprovalPatterns::new(
        &paths,
        config,
        Arc::downgrade(&core),
        Arc::new(move |warning| captured.lock().unwrap().push(warning)),
    )
    .unwrap();
    owner.sync().unwrap();
    let prompt = b"synthetic decisive gate\r\n\xe2\x9d\xaf 1. Yes\r\n  2. No\r\n";
    let before = register(&core, 2041).await;
    let effects = output(&core, before, prompt.to_vec());
    assert!(
        !effects
            .0
            .iter()
            .any(|effect| matches!(effect, CoreEffect::Notify(CoreEvent::ApprovalOpened { .. })))
    );
    // Release the inspected persistence ticket before the next registration
    // waits for its ordered lane; the fixture does not apply these effects.
    drop(effects);
    let folder = paths.root().join("approval-patterns");
    std::fs::write(
        folder.join(format!("{}.{}.json", "claude", "official")),
        b"[\"synthetic decisive gate\"]",
    )
    .unwrap();
    std::fs::write(
        folder.join(format!("{}.{}.json", "codex", "official")),
        b"malformed later profile",
    )
    .unwrap();
    owner.refresh();
    assert!(
        warnings
            .lock()
            .unwrap()
            .contains(&"approval pattern mirrors unavailable")
    );
    assert_eq!(
        serde_json::from_slice::<Vec<String>>(&owner.asset("claude.json").unwrap()).unwrap(),
        vec!["synthetic decisive gate"]
    );
    let after = register(&core, 2042).await;
    let effects = output(&core, after, prompt.to_vec());
    assert!(effects.0.iter().any(|effect|matches!(effect,CoreEffect::Notify(CoreEvent::ApprovalOpened { session,record }) if *session==after.session && record.data().question=="synthetic decisive gate")));
}

async fn register_as(
    core: &SessionEngine,
    pid: i64,
    provider: &str,
    usage_probe: bool,
) -> SessionBinding {
    core.register(
        RegisterRequest {
            message: proto::Message {
                provider: provider.into(),
                pid,
                cwd: "synthetic-observation-cwd".into(),
                cols: 120,
                rows: 30,
                usage_probe,
                ..Default::default()
            },
            spawn_proof: None,
        },
        WrapperConnectionId(pid as u64),
        now(),
    )
    .await
    .unwrap()
    .binding
}
fn approval_opened(effects: &CoreEffects) -> bool {
    effects
        .0
        .iter()
        .any(|effect| matches!(effect, CoreEffect::Notify(CoreEvent::ApprovalOpened { .. })))
}
/// Reads every chunk at once (the unit-test default). A test of a safety check
/// uses `redraw_options` instead (see there).
fn custom_options() -> EngineOptions {
    EngineOptions {
        approval_phrases: [(
            "fixture-agent-x".to_owned(),
            vec!["synthetic decisive gate".to_owned()],
        )]
        .into(),
        ..Default::default()
    }
}
const GATE: &[u8] = b"synthetic decisive gate\r\n\xe2\x9d\xaf 1. Yes\r\n  2. No\r\n";

#[tokio::test]
async fn custom_provider_session_output_opens_a_native_approval() {
    let (_root, core) = fixture_with(custom_options());
    let binding = register_as(&core, 2101, "fixture-agent-x", false).await;
    assert!(approval_opened(&output(&core, binding, GATE.to_vec())));
}

#[tokio::test]
async fn custom_provider_plain_question_opens_after_idle() {
    let (_root, core) = fixture_with(custom_options());
    // The built-in claude is the control: same screen, same outcome.
    for (pid, provider) in [(2102, "claude"), (2106, "fixture-agent-x")] {
        let binding = register_as(&core, pid, provider, false).await;
        let effects = output(
            &core,
            binding,
            b"Shall I run the tests? (Y:1/N:0)\r\n".to_vec(),
        );
        assert!(!approval_opened(&effects), "{provider}");
        let effects = core.evaluate_idle(now() + Duration::from_secs(4));
        let opened = effects.0.iter().any(|effect| {
            matches!(effect, CoreEffect::Notify(CoreEvent::ApprovalOpened { session, .. })
                if *session == binding.session)
        });
        assert!(opened, "{provider}");
    }
}

#[tokio::test]
async fn shell_and_usage_probe_sessions_never_open_an_approval() {
    let (_root, core) = fixture_with(custom_options());
    let shell = register_as(&core, 2103, "shell", false).await;
    assert!(!approval_opened(&output(&core, shell, GATE.to_vec())));
    let probe = register_as(&core, 2104, "fixture-agent-x", true).await;
    assert!(!approval_opened(&output(&core, probe, GATE.to_vec())));
    let _ = core.evaluate_idle(now() + Duration::from_secs(4));
}

#[tokio::test]
async fn builtin_provider_native_approval_is_unchanged() {
    let mut options = custom_options();
    options
        .approval_phrases
        .insert("claude".into(), vec!["synthetic decisive gate".into()]);
    let (_root, core) = fixture_with(options);
    let binding = register_as(&core, 2105, "claude", false).await;
    assert!(approval_opened(&output(&core, binding, GATE.to_vec())));
}

// ---- redraw / settle (approval popups must not follow a CLI's redraw) ----

/// Longer than the engine's native-settle window, so one `evaluate_idle` call
/// stands for "the screen has been quiet since the last chunk".
const SETTLED: Duration = Duration::from_millis(1500);

/// Write a test of a safety check (input held back, a proof required, an
/// approval counted as open) with these options, not `custom_options` or the
/// default: production reads the screen only once it settles, and a check that
/// passes with the default can still be open inside that window. Two holes
/// hid this way: audit N1, and stage 0's `high_risk_approval_open` (found in
/// C9, 2026-12-16).
fn redraw_options() -> EngineOptions {
    let mut options = custom_options();
    // The production setting; the unit-test default reads every chunk.
    options.native_settle = super::NATIVE_SETTLE;
    options
        .approval_phrases
        .insert("claude".into(), vec!["synthetic decisive gate".into()]);
    options
}
fn out_at(core: &SessionEngine, b: SessionBinding, bytes: &[u8], at: Timestamp) -> CoreEffects {
    core.observe_output(
        b,
        OutputChunk {
            bytes: bytes.to_vec(),
            total_pty_bytes: 0,
        },
        at,
    )
    .unwrap()
}
fn prompt(label: &str) -> Vec<u8> {
    format!("synthetic decisive gate {label}\r\n\u{276f} 1. Yes\r\n  2. No\r\n").into_bytes()
}
fn filler(n: usize) -> Vec<u8> {
    (0..n)
        .flat_map(|i| format!("history line {i}\r\n").into_bytes())
        .collect()
}
fn opened_questions(effects: &CoreEffects) -> Vec<String> {
    effects
        .0
        .iter()
        .filter_map(|effect| match effect {
            CoreEffect::Notify(CoreEvent::ApprovalOpened { record, .. }) => {
                Some(record.data().question.clone())
            }
            _ => None,
        })
        .collect()
}
fn awaiting(core: &SessionEngine, b: SessionBinding) -> bool {
    core.details(b.session)
        .unwrap()
        .snapshot
        .activity
        .awaiting_approval
}
/// Feeds chunks 50 ms apart and ticks `evaluate_idle` between them, as the
/// Hub's 200 ms ticker does while a CLI streams. Returns every effect.
fn stream(
    core: &SessionEngine,
    b: SessionBinding,
    start: Timestamp,
    chunks: &[Vec<u8>],
) -> (Vec<String>, Timestamp) {
    let mut opened = Vec::new();
    let mut at = start;
    for chunk in chunks {
        at = at + Duration::from_millis(50);
        opened.extend(opened_questions(&out_at(core, b, chunk, at)));
        opened.extend(opened_questions(
            &core.evaluate_idle(at + Duration::from_millis(25)),
        ));
    }
    (opened, at)
}

#[tokio::test]
async fn redraw_through_old_prompts_opens_only_the_final_one() {
    for (pid, provider) in [(2201, "fixture-agent-x"), (2202, "claude")] {
        let (_root, core) = fixture_with(redraw_options());
        let b = register_as(&core, pid, provider, false).await;
        let mut chunks = vec![prompt("OLD-0")];
        for n in 1..=3 {
            chunks.push(filler(14));
            chunks.push(prompt(&format!("OLD-{n}")));
        }
        chunks.push(filler(14));
        chunks.push(prompt("CURRENT"));
        let (mut opened, at) = stream(&core, b, now(), &chunks);
        opened.extend(opened_questions(&core.evaluate_idle(at + SETTLED)));
        assert_eq!(
            opened,
            vec!["synthetic decisive gate CURRENT".to_owned()],
            "{provider}"
        );
    }
}

#[tokio::test]
async fn resize_redraw_does_not_close_or_replace_the_open_record() {
    for (pid, provider) in [(2203, "fixture-agent-x"), (2204, "claude")] {
        let (_root, core) = fixture_with(redraw_options());
        let b = register_as(&core, pid, provider, false).await;
        let ui = UiBinding {
            connection: UiConnectionId(9),
            auth_epoch: core.auth_epoch(),
        };
        core.attach_ui(ui, None, None).unwrap();
        let mut first = opened_questions(&out_at(&core, b, &filler(14), now()));
        first.extend(opened_questions(&out_at(
            &core,
            b,
            &prompt("CURRENT"),
            now(),
        )));
        first.extend(opened_questions(&core.evaluate_idle(now() + SETTLED)));
        assert_eq!(first.len(), 1, "{provider}");
        assert!(awaiting(&core, b), "{provider}");
        let t = now() + SETTLED + Duration::from_secs(1);
        core.claim_ui_session(
            ui,
            b.session,
            Some(TerminalSize {
                cols: 100,
                rows: 40,
            }),
            t,
        )
        .unwrap();
        let mut chunks = vec![
            b"\x1b[2J\x1b[H".to_vec(),
            prompt("OLD-1"),
            filler(14),
            prompt("OLD-2"),
        ];
        chunks.push(filler(14));
        chunks.push(prompt("CURRENT"));
        let (mut opened, at) = stream(&core, b, t, &chunks);
        assert!(awaiting(&core, b), "{provider}: closed while redrawing");
        opened.extend(opened_questions(&core.evaluate_idle(at + SETTLED)));
        assert!(opened.is_empty(), "{provider}: replaced {opened:?}");
        assert!(awaiting(&core, b), "{provider}: closed after settling");
    }
}

#[tokio::test]
async fn old_prompt_above_ordinary_work_output_opens_nothing() {
    for (pid, provider) in [(2205, "fixture-agent-x"), (2206, "claude")] {
        let (_root, core) = fixture_with(redraw_options());
        let b = register_as(&core, pid, provider, false).await;
        let mut work = Vec::new();
        for i in 0..10 {
            work.extend(format!("Reading file number {i} of the repository\r\n").into_bytes());
        }
        // One chunk: the screen the CLI settles on (old prompt above, work below).
        let mut screen = prompt("OLD");
        screen.extend(work);
        let mut opened = opened_questions(&out_at(&core, b, &screen, now()));
        opened.extend(opened_questions(&core.evaluate_idle(now() + SETTLED)));
        assert!(opened.is_empty(), "{provider}: {opened:?}");
        assert!(!awaiting(&core, b), "{provider}");
    }
}

/// Audit N1 (2026-12-16): a prompt drawn inside the settle window is on the
/// screen before the settled read counts it. The Hub's own text checks the
/// screen once at the write, so its Enter does not answer the prompt; the
/// settled read still opens the record, once. Ordinary output is not held.
#[tokio::test]
async fn a_prompt_inside_the_settle_window_holds_the_hubs_own_input() {
    for (pid, provider) in [(2209, "fixture-agent-x"), (2210, "claude")] {
        let (_root, core) = fixture_with(redraw_options());
        let b = register_as(&core, pid, provider, false).await;
        assert!(opened_questions(&out_at(&core, b, GATE, now())).is_empty());
        // The ticker runs 100 ms later, before the screen has settled.
        let soon = now() + Duration::from_millis(100);
        assert!(opened_questions(&core.evaluate_idle(soon)).is_empty());
        assert_eq!(
            core.guarded_input_block(b),
            Some(INPUT_BLOCKED_BY_APPROVAL),
            "{provider}"
        );
        assert_eq!(
            core.approval_input_block(b),
            Some(INPUT_BLOCKED_BY_APPROVAL),
            "{provider}"
        );
        let receipt = core
            .submit(
                b,
                InputRequest {
                    bytes: b"next synthetic instruction\r".to_vec(),
                    authority: InputAuthority::GuardedInternal,
                },
                soon,
                &TaskCancellation::default(),
            )
            .await;
        assert!(
            matches!(&receipt.disposition, InputDisposition::Failed { detail, .. } if detail == INPUT_BLOCKED_BY_APPROVAL),
            "{provider}: {:?}",
            receipt.disposition
        );
        assert_eq!(
            opened_questions(&core.evaluate_idle(now() + SETTLED)),
            vec!["synthetic decisive gate".to_owned()],
            "{provider}"
        );
    }
    for (pid, provider) in [(2211, "fixture-agent-x"), (2212, "claude")] {
        let (_root, core) = fixture_with(redraw_options());
        let b = register_as(&core, pid, provider, false).await;
        let _ = out_at(&core, b, &filler(5), now());
        let _ = core.evaluate_idle(now() + Duration::from_millis(100));
        assert_eq!(core.guarded_input_block(b), None, "{provider}");
    }
}

/// An approval marker as an AI prints it. The open/close tokens come from the
/// constants so this file never carries them literally.
fn marker_block(label: &str) -> Vec<u8> {
    use crate::approval::marker::{CLOSE, OPEN};
    format!(
        "{OPEN}\r\nsynthetic marker question {label}?\r\n1. Yes (Recommended)\r\n2. No\r\nN. User specifies\r\n{CLOSE}\r\n"
    )
    .into_bytes()
}
fn opened_marker_labels(effects: &CoreEffects) -> Vec<String> {
    effects
        .0
        .iter()
        .filter_map(|effect| match effect {
            CoreEffect::Notify(CoreEvent::ApprovalOpened { record, .. })
                if record.data().origin == "marker" =>
            {
                let block = &record.data().block;
                let at = block.find("question ")? + "question ".len();
                Some(block[at..].split('?').next()?.to_owned())
            }
            _ => None,
        })
        .collect()
}
/// `stream` for markers: chunks 50 ms apart with the 200 ms ticker between.
fn stream_markers(
    core: &SessionEngine,
    b: SessionBinding,
    start: Timestamp,
    chunks: &[Vec<u8>],
) -> (Vec<String>, Timestamp) {
    let mut opened = Vec::new();
    let mut at = start;
    for chunk in chunks {
        at = at + Duration::from_millis(50);
        opened.extend(opened_marker_labels(&out_at(core, b, chunk, at)));
        opened.extend(opened_marker_labels(
            &core.evaluate_idle(at + Duration::from_millis(25)),
        ));
    }
    (opened, at)
}

/// Antigravity repaints its whole conversation, so every answered marker
/// passes through the screen again. Read mid-redraw, each became a new record
/// at the current epoch and the popup reopened after it was folded.
#[tokio::test]
async fn redraw_through_old_markers_opens_only_the_final_one() {
    let (_root, core) = fixture_with(redraw_options());
    let b = register_as(&core, 2209, "fixture-agent-x", false).await;
    let mut chunks = vec![marker_block("OLD-0")];
    for n in 1..=3 {
        chunks.push(filler(14));
        chunks.push(marker_block(&format!("OLD-{n}")));
    }
    chunks.push(filler(14));
    chunks.push(marker_block("CURRENT"));
    let (mut opened, at) = stream_markers(&core, b, now(), &chunks);
    opened.extend(opened_marker_labels(&core.evaluate_idle(at + SETTLED)));
    assert_eq!(opened, vec!["CURRENT".to_owned()]);
    assert!(awaiting(&core, b));
}

#[tokio::test]
async fn redraw_through_old_markers_keeps_the_open_marker_record() {
    let (_root, core) = fixture_with(redraw_options());
    let b = register_as(&core, 2210, "fixture-agent-x", false).await;
    let mut first = opened_marker_labels(&out_at(&core, b, &marker_block("CURRENT"), now()));
    first.extend(opened_marker_labels(&core.evaluate_idle(now() + SETTLED)));
    assert_eq!(first, vec!["CURRENT".to_owned()]);
    let t = now() + SETTLED + Duration::from_secs(1);
    let chunks = vec![
        b"\x1b[2J\x1b[H".to_vec(),
        marker_block("OLD-1"),
        filler(14),
        marker_block("OLD-2"),
        filler(14),
        marker_block("CURRENT"),
    ];
    let (mut opened, at) = stream_markers(&core, b, t, &chunks);
    opened.extend(opened_marker_labels(&core.evaluate_idle(at + SETTLED)));
    assert!(opened.is_empty(), "replaced by {opened:?}");
    assert!(awaiting(&core, b));
}

#[tokio::test]
async fn single_marker_still_opens_once_the_screen_settles() {
    let (_root, core) = fixture_with(redraw_options());
    let b = register_as(&core, 2211, "fixture-agent-x", false).await;
    let early = opened_marker_labels(&out_at(&core, b, &marker_block("ONLY"), now()));
    assert!(
        early.is_empty(),
        "read before the screen settled: {early:?}"
    );
    let settled = opened_marker_labels(&core.evaluate_idle(now() + SETTLED));
    assert_eq!(settled, vec!["ONLY".to_owned()]);
}

#[tokio::test]
async fn single_prompt_still_opens_once_the_screen_settles() {
    for (pid, provider) in [(2207, "fixture-agent-x"), (2208, "claude")] {
        let (_root, core) = fixture_with(redraw_options());
        let b = register_as(&core, pid, provider, false).await;
        let mut opened = opened_questions(&out_at(&core, b, GATE, now()));
        opened.extend(opened_questions(&core.evaluate_idle(now() + SETTLED)));
        assert_eq!(
            opened,
            vec!["synthetic decisive gate".to_owned()],
            "{provider}"
        );
    }
}

// Followups stage 0: the Hub tells a high-risk approval on the screen from an
// ordinary one, so a dashboard socket without its proof does not answer it.
#[tokio::test]
async fn stage0_a_high_risk_prompt_is_told_from_an_ordinary_one() {
    for (pid, command, high) in [
        (2301, "git -C . reset --hard", true),
        (2302, "ls -la", false),
    ] {
        let (_root, core) = fixture_with(custom_options());
        let b = register_as(&core, pid, "fixture-agent-x", false).await;
        assert!(!core.high_risk_approval_open(b.session), "{command}");
        let screen = format!(
            "Bash command\r\n  {command}\r\nsynthetic decisive gate\r\n\u{276f} 1. Yes\r\n  2. No\r\n"
        );
        let _ = out_at(&core, b, screen.as_bytes(), now());
        assert_eq!(core.high_risk_approval_open(b.session), high, "{command}");
    }
}

// Stage 0 inside the settle window of audit N1 (found in C9, 2026-12-16): with
// the production setting a prompt drawn just now is not counted until the
// screen settles. A socket without the dashboard's proof must not be able to
// answer a high-risk prompt in that window, so the check reads the unsettled
// screen first, as the Hub's own text does.
#[tokio::test]
async fn stage0_a_high_risk_prompt_counts_inside_the_settle_window() {
    for (pid, provider, command, high) in [
        (2303, "fixture-agent-x", "git -C . reset --hard", true),
        (2304, "claude", "git -C . reset --hard", true),
        (2305, "claude", "ls -la", false),
    ] {
        let (_root, core) = fixture_with(redraw_options());
        let b = register_as(&core, pid, provider, false).await;
        let screen = format!(
            "Bash command\r\n  {command}\r\nsynthetic decisive gate\r\n\u{276f} 1. Yes\r\n  2. No\r\n"
        );
        assert!(opened_questions(&out_at(&core, b, screen.as_bytes(), now())).is_empty());
        assert_eq!(
            core.high_risk_approval_open(b.session),
            high,
            "{provider}: {command}"
        );
    }
}

/// Splitting a single native prompt across two chunks separated by < SETTLED
/// must not open prematurely on the partial first chunk; it opens once settled.
#[tokio::test]
async fn mid_prompt_chunk_split_opens_once_after_final_chunk_settles() {
    let (_root, core) = fixture_with(redraw_options());
    let b = register_as(&core, 2212, "command-code", false).await;
    let part1 =
        b"Tool Permission\r\nCommand Code needs to run powershell.\r\n\r\n\xe2\x9d\xaf 1. Yes\r\n";
    let part2 = b"  2. No, tell Command Code what to do differently\r\n\r\nenter select\r\n";
    let t0 = now();
    let early1 = opened_questions(&out_at(&core, b, part1, t0));
    assert!(early1.is_empty(), "opened before settle: {early1:?}");
    let t1 = t0 + Duration::from_millis(50);
    let early2 = opened_questions(&out_at(&core, b, part2, t1));
    assert!(
        early2.is_empty(),
        "opened before settle on chunk 2: {early2:?}"
    );
    let settled = opened_questions(&core.evaluate_idle(t1 + SETTLED));
    assert_eq!(settled.len(), 1);
    assert!(awaiting(&core, b));
}

/// A single transient repaint miss must not close an open native approval;
/// two consecutive settled misses close it as vanished.
#[tokio::test]
async fn native_prompt_survives_one_transient_clear_and_closes_after_two() {
    let (_root, core) = fixture_with(redraw_options());
    let b = register_as(&core, 2213, "command-code", false).await;
    let prompt = b"Tool Permission\r\nCommand Code needs to run read_file.\r\n\xe2\x9d\xaf 1. Yes\r\n  2. No\r\nenter select\r\n";
    let t0 = now();
    let _ = out_at(&core, b, prompt, t0);
    let _ = core.evaluate_idle(t0 + SETTLED);
    assert!(awaiting(&core, b));

    // Clear #1: transient repaint clears the screen once -> record stays open.
    let t1 = t0 + SETTLED + Duration::from_secs(1);
    let _ = out_at(&core, b, b"\x1b[2J\x1b[HWorking...\r\n", t1);
    let _ = core.evaluate_idle(t1 + SETTLED);
    assert!(
        awaiting(&core, b),
        "first settled miss must not vanish the record"
    );

    // Clear #2: still gone on the second settled scan -> closes as vanished.
    let t2 = t1 + SETTLED + Duration::from_secs(1);
    let _ = out_at(&core, b, b"Still working...\r\n", t2);
    let _ = core.evaluate_idle(t2 + SETTLED);
    assert!(
        !awaiting(&core, b),
        "second settled miss must close the record"
    );
}

/// Multi-provider smoke across settled VT screens (B5).
#[tokio::test]
async fn settled_vt_prompts_open_across_providers() {
    let cases: &[(&str, &[u8])] = &[
        (
            "codex",
            b"Would you like to run?\r\nApprove (y)\r\nDeny (n)\r\n",
        ),
        (
            "copilot",
            b"Requires confirmation\r\nAllow (y)\r\nDeny (n)\r\n",
        ),
        (
            "cursor-agent",
            b"Run this command?\r\n- Run once (y)\r\n- Skip (esc or n)\r\n",
        ),
        (
            "opencode",
            b"Permission required\r\nAllow once  Always allow  Reject\r\nenter confirm\r\n",
        ),
        (
            "grok",
            b"Approval\r\n1 (\xe2\x80\xa2) Yes, proceed\r\n2 (\xe2\x97\x8b) No, reject\r\n",
        ),
        (
            "command-code",
            b"Tool Permission\r\n\xe2\x9d\xaf 1. Yes\r\n  2. No\r\nenter select\r\n",
        ),
    ];
    for (idx, (provider, bytes)) in cases.iter().enumerate() {
        let (_root, core) = fixture_with(redraw_options());
        let b = register_as(&core, 2220 + idx as i64, provider, false).await;
        let _ = out_at(&core, b, bytes, now());
        let opened = opened_questions(&core.evaluate_idle(now() + SETTLED));
        assert_eq!(opened.len(), 1, "provider {provider} did not open once");
        assert!(awaiting(&core, b), "provider {provider} not awaiting");
    }
}
