//! Synthetic caller transactions using the real SessionEngine and journal.
use super::*;
use many_ai_cli::approval::shell_authority::CommandAuthority;
use many_ai_cli::approval::token::{ONE_TAP_TTL, OneTapAction, OneTapManager, TokenError};

async fn native_session(f: &Fixture, command: &str, yes: &str, focus_yes: bool) -> SessionBinding {
    let registered = f
        .engine
        .register(
            RegisterRequest {
                message: proto::Message {
                    provider: "claude".into(),
                    cwd: "/fixture/project".into(),
                    pid: 7,
                    cols: 120,
                    rows: 30,
                    ..Default::default()
                },
                spawn_proof: None,
            },
            WrapperConnectionId(1),
            now(),
        )
        .await
        .unwrap();
    f.sink.apply(registered.after_registered).await.unwrap();
    repaint(f, registered.binding, command, yes, focus_yes).await;
    registered.binding
}
/// Claude's Bash prompt with its call pending in the transcript. Batch and
/// automatic approval act on nothing else (audits U23 and N08), and production
/// reads the transcript before it records a prompt with this heading.
async fn repaint(f: &Fixture, binding: SessionBinding, command: &str, yes: &str, focus_yes: bool) {
    *f.transcript.lock().unwrap() = vec![command.to_owned()];
    f.engine.refresh_pending_shell(binding.session).await;
    let text = format!(
        "\x1b[2J\x1b[H Bash command\r\n\r\n   {command}\r\n   Synthetic description\r\n\r\nDo you want to proceed?\r\n{} 1. {yes}\r\n{} 2. No",
        if focus_yes { "❯" } else { " " },
        if focus_yes { " " } else { "❯" }
    );
    f.sink
        .apply(
            f.engine
                .observe_output(
                    binding,
                    OutputChunk {
                        total_pty_bytes: text.len() as i64,
                        bytes: text.into_bytes(),
                    },
                    now(),
                )
                .unwrap(),
        )
        .await
        .unwrap();
}
fn binding(f: &Fixture, session: SessionBinding) -> ApprovalActionBinding {
    let record = f
        .engine
        .details(session.session)
        .unwrap()
        .approval
        .record
        .unwrap();
    let data = record.data();
    ApprovalActionBinding {
        session,
        candidate_key: data.candidate.key.clone(),
        source_epoch: data.candidate.source_epoch,
        sig: data.sig.clone(),
    }
}
fn request(
    binding: ApprovalActionBinding,
    selection: NativeActionSelection,
) -> NativeActionRequest {
    NativeActionRequest {
        binding,
        selection,
        origin: NativeActionOrigin::Batch,
    }
}
fn pending(f: &Fixture, session: SessionBinding) -> bool {
    f.engine
        .details(session.session)
        .unwrap()
        .approval
        .record
        .is_some()
}
fn sent(f: &Fixture) -> Vec<Vec<u8>> {
    f.transport
        .frames
        .lock()
        .unwrap()
        .iter()
        .map(|(_, frame)| frame.data.clone())
        .collect()
}

#[tokio::test]
async fn ui_approval_key_and_epoch_mismatches_never_fall_back_to_plain_input() {
    let f = fixture();
    let session = native_session(&f, "git status", "Yes", true).await;
    let ui = ui(&f, 71);
    let bound = binding(&f, session);
    let before = f.engine.snapshot(session.session).unwrap();
    let history = || {
        f.store
            .approvals_by_live_session(session.session, 10, false)
            .unwrap()
            .unwrap()
            .into_iter()
            .map(|row| (row.state, row.selected_text))
            .collect::<Vec<_>>()
    };
    let before_history = history();
    let identity = CandidateIdentity {
        key: bound.candidate_key.clone(),
        source_epoch: bound.source_epoch,
        shape: String::new(),
    };
    let cancel = TaskCancellation::default();
    for wrong_epoch in [false, true] {
        let mut stale = identity.clone();
        if wrong_epoch {
            stale.source_epoch.0 += 1;
        } else {
            stale.key.push_str("-different-candidate");
        }
        let receipt = f
            .engine
            .submit(
                session,
                InputRequest {
                    bytes: b"1\r".to_vec(),
                    authority: InputAuthority::UiApproval {
                        ui,
                        answer: "Yes".into(),
                        identity: stale,
                    },
                },
                now(),
                &cancel,
            )
            .await;
        assert_eq!(receipt.disposition, InputDisposition::StaleBinding);
        assert!(sent(&f).is_empty());
        assert_eq!(binding(&f, session), bound);
        assert_eq!(history(), before_history);
        assert_eq!(
            f.engine.snapshot(session.session).unwrap().first_message,
            before.first_message
        );
    }
    let accepted = f
        .engine
        .submit(
            session,
            InputRequest {
                bytes: b"1\r".to_vec(),
                authority: InputAuthority::UiApproval {
                    ui,
                    answer: "Yes".into(),
                    identity,
                },
            },
            now(),
            &cancel,
        )
        .await;
    assert!(
        matches!(
            accepted.disposition,
            InputDisposition::TransportWritten { .. }
        ),
        "positive control failed: {accepted:?}"
    );
    assert_eq!(sent(&f), vec![b"1\r".to_vec()]);
    assert!(!pending(&f, session));
    assert_ne!(history(), before_history);
}

#[tokio::test]
async fn one_shot_intent_uses_focus_observed_after_fifo_acquisition() {
    for (selection, focus_before, focus_after, expected) in [
        (
            NativeActionSelection::ApproveOnce,
            true,
            false,
            b"1\r".as_slice(),
        ),
        (
            NativeActionSelection::RejectOnce,
            false,
            true,
            b"2\r".as_slice(),
        ),
    ] {
        let f = fixture();
        let session = native_session(&f, "git status", "Yes", focus_before).await;
        let bound = binding(&f, session);
        let cancel = TaskCancellation::default();
        // Reserving this earlier input without polling it gives deterministic
        // FIFO ordering without sleeps or a second queue in the caller.
        let predecessor = f.engine.submit(
            session,
            InputRequest {
                bytes: b"unsent predecessor".to_vec(),
                authority: InputAuthority::Internal,
            },
            now(),
            &cancel,
        );
        let mut action = f
            .engine
            .prepare_and_send(request(bound.clone(), selection), &cancel);
        assert!(matches!(
            futures_util::poll!(&mut action),
            std::task::Poll::Pending
        ));
        repaint(&f, session, "git status", "Yes", focus_after).await;
        assert_eq!(
            binding(&f, session),
            bound,
            "focus must not create another candidate or epoch"
        );
        drop(predecessor);
        let reserved = action.await.unwrap();
        assert_eq!(sent(&f), vec![expected.to_vec()]);
        assert_eq!(reserved.selected_text.as_bytes(), expected);
        assert!(pending(&f, session));
        f.engine.release(reserved);
    }
}

#[tokio::test]
async fn only_human_exact_selection_carries_supplied_text_and_persistent_option() {
    let f = fixture();
    let session = native_session(&f, "git status", "Yes, and don't ask again", true).await;
    let bound = binding(&f, session);
    let cancel = TaskCancellation::default();
    let exact = NativeActionSelection::Exact {
        selected_text: "human-selected persistent permission".into(),
        send_text: "\r".into(),
    };
    for origin in [
        NativeActionOrigin::Batch,
        NativeActionOrigin::OneTap {
            nonce: "synthetic-unused".into(),
        },
        NativeActionOrigin::Automatic {
            rule_id: "synthetic-rule".into(),
        },
    ] {
        assert!(matches!(
            f.engine
                .prepare_and_send(
                    NativeActionRequest {
                        binding: bound.clone(),
                        selection: exact.clone(),
                        origin,
                    },
                    &cancel
                )
                .await,
            Err(ApprovalActionError::PersistentOption)
        ));
    }
    assert!(matches!(
        f.engine
            .prepare_and_send(
                request(bound.clone(), NativeActionSelection::ApproveOnce),
                &cancel
            )
            .await,
        Err(ApprovalActionError::PersistentOption)
    ));
    assert!(sent(&f).is_empty());
    let reserved = f
        .engine
        .prepare_and_send(
            NativeActionRequest {
                binding: bound,
                selection: exact,
                origin: NativeActionOrigin::User,
            },
            &cancel,
        )
        .await
        .unwrap();
    assert_eq!(sent(&f), vec![b"\r".to_vec()]);
    f.sink
        .apply(f.engine.commit(reserved, now()).unwrap())
        .await
        .unwrap();
    let rows = f
        .store
        .approvals_by_live_session(session.session, 10, false)
        .unwrap()
        .unwrap();
    assert_eq!(
        rows[0].selected_text,
        "human-selected persistent permission"
    );
}

#[tokio::test]
async fn one_shot_high_risk_approval_is_refused_but_rejection_remains_available() {
    let f = fixture();
    let session = native_session(&f, "rm -rf /synthetic/owned-output", "Yes", true).await;
    let bound = binding(&f, session);
    let record = f
        .engine
        .details(session.session)
        .unwrap()
        .approval
        .record
        .unwrap();
    assert_eq!(record.data().summary.risk, "high");
    let cancel = TaskCancellation::default();
    assert!(matches!(
        f.engine
            .prepare_and_send(
                request(bound.clone(), NativeActionSelection::ApproveOnce),
                &cancel
            )
            .await,
        Err(ApprovalActionError::HighRisk)
    ));
    assert!(sent(&f).is_empty());
    let rejected = f
        .engine
        .prepare_and_send(request(bound, NativeActionSelection::RejectOnce), &cancel)
        .await
        .unwrap();
    assert_eq!(sent(&f), vec![b"2\r".to_vec()]);
    f.engine.release(rejected);
}

#[tokio::test]
async fn native_action_reservation_spans_send_until_release_or_commit() {
    let f = fixture();
    let session = native_session(&f, "git status", "Yes", true).await;
    let bound = binding(&f, session);
    let cancel = TaskCancellation::default();
    let first = f
        .engine
        .prepare_and_send(
            request(bound.clone(), NativeActionSelection::ApproveOnce),
            &cancel,
        )
        .await
        .unwrap();
    assert!(pending(&f, session));
    assert!(matches!(
        f.engine
            .prepare_and_send(
                request(bound.clone(), NativeActionSelection::RejectOnce),
                &cancel
            )
            .await,
        Err(ApprovalActionError::Reserved)
    ));
    assert_eq!(sent(&f), vec![b"\r".to_vec()]);
    f.engine.release(first);
    assert!(pending(&f, session));
    let second = f
        .engine
        .prepare_and_send(
            request(bound.clone(), NativeActionSelection::RejectOnce),
            &cancel,
        )
        .await
        .unwrap();
    f.sink
        .apply(f.engine.commit(second, now()).unwrap())
        .await
        .unwrap();
    assert!(!pending(&f, session));
    assert!(matches!(
        f.engine
            .prepare_and_send(request(bound, NativeActionSelection::ApproveOnce), &cancel)
            .await,
        Err(ApprovalActionError::StaleCandidate)
    ));
    assert_eq!(sent(&f), vec![b"\r".to_vec(), b"2\r".to_vec()]);
}

#[tokio::test]
async fn failed_send_releases_reservation_and_nonce_is_consumed_only_before_commit() {
    let f = fixture();
    let session = native_session(&f, "git status", "Yes", true).await;
    let bound = binding(&f, session);
    let tokens = OneTapManager::new().unwrap();
    let token = tokens
        .issue(
            session,
            &bound.sig,
            &bound.sig,
            bound.source_epoch,
            OneTapAction::Approve,
            now(),
        )
        .unwrap();
    let claim = tokens.verify(&token, now()).unwrap();
    let action_request = || NativeActionRequest {
        binding: bound.clone(),
        selection: NativeActionSelection::ApproveOnce,
        origin: NativeActionOrigin::OneTap {
            nonce: claim.nonce().into(),
        },
    };
    let cancel = TaskCancellation::default();
    f.transport.fail.store(1, Ordering::SeqCst);
    assert!(matches!(
        f.engine.prepare_and_send(action_request(), &cancel).await,
        Err(ApprovalActionError::Transport(_))
    ));
    assert!(pending(&f, session));
    assert!(sent(&f).is_empty());
    f.transport.fail.store(0, Ordering::SeqCst);
    let reserved = f
        .engine
        .prepare_and_send(action_request(), &cancel)
        .await
        .unwrap();
    assert!(pending(&f, session));
    tokens.consume(&claim, now()).unwrap();
    assert_eq!(tokens.consume(&claim, now()), Err(TokenError::Consumed));
    f.sink
        .apply(f.engine.commit(reserved, now()).unwrap())
        .await
        .unwrap();
    assert!(!pending(&f, session));
    assert_eq!(sent(&f), vec![b"\r".to_vec()]);
}

#[tokio::test]
async fn failed_nonce_consume_releases_only_lease_without_clearing_pending_record() {
    let f = fixture();
    let session = native_session(&f, "git status", "Yes", true).await;
    let bound = binding(&f, session);
    let tokens = OneTapManager::new().unwrap();
    let token = tokens
        .issue(
            session,
            &bound.sig,
            &bound.sig,
            bound.source_epoch,
            OneTapAction::Approve,
            now(),
        )
        .unwrap();
    let claim = tokens.verify(&token, now()).unwrap();
    let cancel = TaskCancellation::default();
    let reserved = f
        .engine
        .prepare_and_send(
            NativeActionRequest {
                binding: bound.clone(),
                selection: NativeActionSelection::ApproveOnce,
                origin: NativeActionOrigin::OneTap {
                    nonce: claim.nonce().into(),
                },
            },
            &cancel,
        )
        .await
        .unwrap();
    assert_eq!(
        tokens.consume(&claim, now() + ONE_TAP_TTL),
        Err(TokenError::Expired)
    );
    f.engine.release(reserved);
    assert!(pending(&f, session));
    assert_eq!(binding(&f, session), bound);
    let next = f
        .engine
        .prepare_and_send(request(bound, NativeActionSelection::RejectOnce), &cancel)
        .await
        .unwrap();
    f.engine.release(next);
    assert!(pending(&f, session));
    assert_eq!(sent(&f), vec![b"\r".to_vec(), b"2\r".to_vec()]);
}

#[tokio::test]
async fn dropping_action_during_send_releases_reservation_and_unsent_frame() {
    let f = fixture();
    let session = native_session(&f, "git status", "Yes", true).await;
    let bound = binding(&f, session);
    f.transport.pause_call.store(1, Ordering::SeqCst);
    let engine = f.engine.clone();
    let action_request = request(bound.clone(), NativeActionSelection::ApproveOnce);
    let running = tokio::spawn(async move {
        engine
            .prepare_and_send(action_request, &TaskCancellation::default())
            .await
    });
    f.transport.entered.notified().await;
    running.abort();
    assert!(running.await.is_err());
    assert!(pending(&f, session));
    assert!(sent(&f).is_empty());
    let next = f
        .engine
        .prepare_and_send(
            request(bound, NativeActionSelection::RejectOnce),
            &TaskCancellation::default(),
        )
        .await
        .unwrap();
    assert_eq!(sent(&f), vec![b"2\r".to_vec()]);
    f.engine.release(next);
}

#[tokio::test]
async fn absent_live_automatic_policy_releases_reservation_before_any_send() {
    let f = fixture();
    let session = native_session(&f, "git status", "Yes", true).await;
    let bound = binding(&f, session);
    let cancel = TaskCancellation::default();
    assert!(matches!(
        f.engine
            .prepare_and_send(
                NativeActionRequest {
                    binding: bound.clone(),
                    selection: NativeActionSelection::ApproveOnce,
                    origin: NativeActionOrigin::Automatic {
                        rule_id: "synthetic-rule".into()
                    },
                },
                &cancel
            )
            .await,
        Err(ApprovalActionError::PolicyChanged)
    ));
    assert!(sent(&f).is_empty());
    let next = f
        .engine
        .prepare_and_send(request(bound, NativeActionSelection::ApproveOnce), &cancel)
        .await
        .unwrap();
    f.engine.release(next);
}

#[tokio::test]
async fn commit_from_replaced_wrapper_cannot_clear_restored_pending_record() {
    let f = fixture();
    let session = native_session(&f, "git status", "Yes", true).await;
    let cancel = TaskCancellation::default();
    let old = f
        .engine
        .prepare_and_send(
            request(binding(&f, session), NativeActionSelection::ApproveOnce),
            &cancel,
        )
        .await
        .unwrap();
    let restored = f
        .engine
        .reattach(
            ReattachRequest {
                restored_metadata: None,
                message: proto::Message {
                    session_id: session.session.0,
                    provider: "claude".into(),
                    cwd: "/fixture/project".into(),
                    pid: 7,
                    cols: 120,
                    rows: 30,
                    started_at: proto::time::format_rfc3339(now()).unwrap(),
                    ..Default::default()
                },
            },
            WrapperConnectionId(2),
            now(),
        )
        .await
        .unwrap();
    let replacement = restored.binding;
    f.sink.apply(restored.after_reattached).await.unwrap();
    assert!(matches!(
        f.engine.commit(old, now()),
        Err(ApprovalActionError::Reserved)
    ));
    assert!(pending(&f, replacement));
    let next = f
        .engine
        .prepare_and_send(
            request(binding(&f, replacement), NativeActionSelection::RejectOnce),
            &cancel,
        )
        .await
        .unwrap();
    f.engine.release(next);
    let frames = f.transport.frames.lock().unwrap();
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[0].0, session);
    assert_eq!(frames[1].0, replacement);
    assert!(pending(&f, replacement));
}

async fn shortcut_session(f: &Fixture) -> SessionBinding {
    let registered = f
        .engine
        .register(
            RegisterRequest {
                message: proto::Message {
                    provider: "codex".into(),
                    cwd: "/fixture/project".into(),
                    pid: 7,
                    cols: 120,
                    rows: 30,
                    ..Default::default()
                },
                spawn_proof: None,
            },
            WrapperConnectionId(1),
            now(),
        )
        .await
        .unwrap();
    f.sink.apply(registered.after_registered).await.unwrap();
    shortcut_repaint(f, registered.binding, "git status").await;
    registered.binding
}
async fn shortcut_repaint(f: &Fixture, session: SessionBinding, command: &str) {
    let text =
        format!("\x1b[2J\x1b[HRun: {command}\r\nWould you like to run?\r\nApprove (y)\r\nDeny (n)");
    f.sink
        .apply(
            f.engine
                .observe_output(
                    session,
                    OutputChunk {
                        total_pty_bytes: text.len() as i64,
                        bytes: text.into_bytes(),
                    },
                    now(),
                )
                .unwrap(),
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn batch_snapshot_redetects_summary_without_mutating_immutable_record() {
    let f = fixture();
    let session = shortcut_session(&f).await;
    let original = f.engine.details(session.session).unwrap().approval;
    // Audit N08: a `Run:` line above a prompt with no heading is never low.
    let recorded = &original.record.as_ref().unwrap().data().summary;
    assert_eq!(
        (recorded.command.as_str(), recorded.risk.as_str()),
        ("git status", "mid")
    );
    let first = f.engine.pending_native_approval_actions();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].provider, "codex");
    assert_eq!(first[0].cwd, "/fixture/project");
    assert!(first[0].connected);
    shortcut_repaint(&f, session, "git branch foo").await;
    // Shortcut identity excludes command context, so the immutable pending
    // record still carries the original summary while the live VT changed.
    let retained = f.engine.details(session.session).unwrap().approval;
    assert!(retained == original);
    let fresh = f.engine.pending_native_approval_actions();
    assert_eq!(fresh.len(), 1);
    assert_eq!(fresh[0].binding, first[0].binding);
    assert_eq!(fresh[0].summary.command, "git branch foo");
    assert_eq!(fresh[0].summary.risk, "mid");
    assert!(f.engine.details(session.session).unwrap().approval == retained);
    assert!(sent(&f).is_empty());
}

/// The recheck after the input queue is what the Codex test below used to show
/// with a risk that changed; since audit N08 only a confirmed command is low.
#[tokio::test]
async fn batch_and_automatic_recheck_the_transcript_after_fifo() {
    for origin in [
        NativeActionOrigin::Batch,
        NativeActionOrigin::Automatic {
            rule_id: "synthetic-rule".into(),
        },
    ] {
        let f = fixture();
        let session = native_session(&f, "git status", "Yes", true).await;
        let bound = binding(&f, session);
        assert_eq!(
            f.engine.pending_native_approval_actions()[0].summary.risk,
            "low"
        );
        let cancel = TaskCancellation::default();
        let predecessor = f.engine.submit(
            session,
            InputRequest {
                bytes: b"unsent predecessor".to_vec(),
                authority: InputAuthority::Internal,
            },
            now(),
            &cancel,
        );
        let mut queued = f.engine.prepare_and_send(
            NativeActionRequest {
                binding: bound.clone(),
                selection: NativeActionSelection::ApproveOnce,
                origin,
            },
            &cancel,
        );
        assert!(matches!(
            futures_util::poll!(&mut queued),
            std::task::Poll::Pending
        ));
        // The same screen, but the call is no longer pending in the transcript:
        // what was confirmed when the action was queued is not what decides.
        f.transcript.lock().unwrap().clear();
        f.engine.refresh_pending_shell(session.session).await;
        assert_eq!(binding(&f, session), bound);
        drop(predecessor);
        assert!(matches!(
            queued.await,
            Err(ApprovalActionError::UnverifiedCommand)
        ));
        assert!(sent(&f).is_empty());
        assert!(pending(&f, session));
    }
}

/// Audit N08: a prompt without a command heading (here Codex with a `Run:` line
/// above it) is never answered by a batch or a rule, whatever the line says. A
/// person's one tap still answers it.
#[tokio::test]
async fn batch_and_automatic_never_answer_a_prompt_without_a_heading_but_one_tap_does() {
    for origin in [
        NativeActionOrigin::Batch,
        NativeActionOrigin::Automatic {
            rule_id: "synthetic-rule".into(),
        },
    ] {
        let f = fixture();
        let session = shortcut_session(&f).await;
        let bound = binding(&f, session);
        let cancel = TaskCancellation::default();
        let predecessor = f.engine.submit(
            session,
            InputRequest {
                bytes: b"unsent predecessor".to_vec(),
                authority: InputAuthority::Internal,
            },
            now(),
            &cancel,
        );
        let mut queued = f.engine.prepare_and_send(
            NativeActionRequest {
                binding: bound.clone(),
                selection: NativeActionSelection::ApproveOnce,
                origin,
            },
            &cancel,
        );
        assert!(matches!(
            futures_util::poll!(&mut queued),
            std::task::Poll::Pending
        ));
        // A pending call of the same text does not tie the line to this prompt.
        *f.transcript.lock().unwrap() = vec!["git status".to_owned()];
        f.engine.refresh_pending_shell(session.session).await;
        let live = &f.engine.pending_native_approval_actions()[0].summary;
        assert_eq!(
            (live.command.as_str(), live.risk.as_str()),
            ("git status", "mid")
        );
        assert_eq!(binding(&f, session), bound);
        drop(predecessor);
        assert!(matches!(
            queued.await,
            Err(ApprovalActionError::StaleCandidate)
        ));
        assert!(sent(&f).is_empty());
        assert!(pending(&f, session));
        let manual = f
            .engine
            .prepare_and_send(
                NativeActionRequest {
                    binding: bound,
                    selection: NativeActionSelection::ApproveOnce,
                    origin: NativeActionOrigin::OneTap {
                        nonce: "synthetic-mid-intent".into(),
                    },
                },
                &cancel,
            )
            .await
            .unwrap();
        assert_eq!(sent(&f), vec![b"y".to_vec()]);
        f.engine.release(manual);
    }
}

#[tokio::test]
async fn batch_snapshot_excludes_vanished_prompts_and_notices_without_options() {
    let f = fixture();
    let session = native_session(&f, "git status", "Yes", true).await;
    for text in [
        "\x1b[2J\x1b[HWorking...",
        "\x1b[2J\x1b[HChoose a mode?\r\n❯ 1. Type something.\r\n 2. Chat about this",
    ] {
        f.sink
            .apply(
                f.engine
                    .observe_output(
                        session,
                        OutputChunk {
                            total_pty_bytes: text.len() as i64,
                            bytes: text.as_bytes().to_vec(),
                        },
                        now(),
                    )
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(
            pending(&f, session),
            "stored record is retained independently of live matching"
        );
        assert!(f.engine.pending_native_approval_actions().is_empty());
    }
    assert!(
        f.engine
            .details(session.session)
            .unwrap()
            .approval
            .record
            .unwrap()
            .data()
            .options
            .is_empty()
    );
}

#[tokio::test]
async fn captured_batch_match_remains_counted_when_connection_disappears_before_apply() {
    let f = fixture();
    let session = shortcut_session(&f).await;
    let matched = f.engine.pending_native_approval_actions();
    assert_eq!(matched.len(), 1);
    f.sink
        .apply(f.engine.disconnected(session, now()).unwrap())
        .await
        .unwrap();
    assert!(matches!(
        f.engine
            .prepare_and_send(
                request(
                    matched[0].binding.clone(),
                    NativeActionSelection::ApproveOnce
                ),
                &TaskCancellation::default()
            )
            .await,
        Err(ApprovalActionError::StaleWrapper)
    ));
    assert_eq!(matched.len(), 1);
    assert!(sent(&f).is_empty());
    assert!(f.engine.pending_native_approval_actions().is_empty());
}

// Audit U27: relay and orchestration text goes through GuardedInternal. Its
// Enter must never answer a pending prompt, and it never waits in the
// reconnect queue, which would replay it without that check.
const RELAY_TEXT: &[u8] = b"\x1b[200~relay reminder\x1b[201~\r";
async fn plain_session(f: &Fixture) -> SessionBinding {
    let registered = f
        .engine
        .register(
            RegisterRequest {
                message: proto::Message {
                    provider: "claude".into(),
                    cwd: "/fixture/project".into(),
                    pid: 7,
                    cols: 120,
                    rows: 30,
                    ..Default::default()
                },
                spawn_proof: None,
            },
            WrapperConnectionId(1),
            now(),
        )
        .await
        .unwrap();
    f.sink.apply(registered.after_registered).await.unwrap();
    registered.binding
}
async fn guarded(f: &Fixture, session: SessionBinding) -> InputReceipt {
    f.engine
        .submit(
            session,
            InputRequest {
                bytes: RELAY_TEXT.to_vec(),
                authority: InputAuthority::GuardedInternal,
            },
            now(),
            &TaskCancellation::default(),
        )
        .await
}

#[tokio::test]
async fn guarded_internal_text_is_held_while_an_approval_is_open() {
    let f = fixture();
    let session = native_session(&f, "git push", "Yes", true).await;
    let receipt = guarded(&f, session).await;
    let InputDisposition::Failed {
        unsent_remainder,
        detail,
    } = receipt.disposition
    else {
        panic!("guarded text must be held while an approval is open");
    };
    assert_eq!(detail, INPUT_BLOCKED_BY_APPROVAL);
    assert_eq!(unsent_remainder, RELAY_TEXT);
    assert!(sent(&f).is_empty(), "nothing may reach the prompt");
    assert!(pending(&f, session), "the approval stays for the user");
}

#[tokio::test]
async fn guarded_enter_is_not_written_when_an_approval_opens_after_the_paste() {
    let f = fixture();
    let session = plain_session(&f).await;
    let engine = f.engine.clone();
    let sink = f.sink.clone();
    // The prompt appears right after the pasted body reaches the wrapper.
    *f.transport.on_send.lock().unwrap() = Some(Arc::new(move |binding, message| {
        let engine = engine.clone();
        let sink = sink.clone();
        Box::pin(async move {
            if message.data.starts_with(b"\x1b[200~") {
                let text =
                    "\x1b[2J\x1b[HRun: git push\r\nDo you want to proceed?\r\n❯ 1. Yes\r\n  2. No";
                let effects = engine
                    .observe_output(
                        binding,
                        OutputChunk {
                            total_pty_bytes: text.len() as i64,
                            bytes: text.as_bytes().to_vec(),
                        },
                        now(),
                    )
                    .unwrap();
                sink.apply(effects).await.unwrap();
            }
        })
    }));
    let receipt = guarded(&f, session).await;
    let InputDisposition::Failed {
        unsent_remainder,
        detail,
    } = receipt.disposition
    else {
        panic!("the Enter must be held once the approval opened");
    };
    assert_eq!(detail, INPUT_BLOCKED_BY_APPROVAL);
    assert_eq!(unsent_remainder, b"\r", "only the Enter is left to type");
    assert_eq!(sent(&f), vec![b"\x1b[200~relay reminder\x1b[201~".to_vec()]);
    assert!(pending(&f, session));
    // The hook above holds the engine; the fixture must still let it, and the
    // database in the test's folder, go when the test ends.
    let engine = Arc::downgrade(&f.engine);
    drop(f);
    assert!(
        engine.upgrade().is_none(),
        "the send hook kept the engine and its database open"
    );
}

#[tokio::test]
async fn guarded_internal_text_never_waits_in_the_reconnect_queue() {
    let f = fixture();
    let session = plain_session(&f).await;
    f.engine.set_initial_gate(session, now()).unwrap();
    let receipt = guarded(&f, session).await;
    assert!(matches!(
        receipt.disposition,
        InputDisposition::Failed { ref detail, ref unsent_remainder }
            if detail == INPUT_NOT_READY && unsent_remainder == RELAY_TEXT
    ));
    let cancel = TaskCancellation::default();
    let typed = f
        .engine
        .submit(
            session,
            InputRequest {
                bytes: b"typed\r".to_vec(),
                authority: InputAuthority::Internal,
            },
            now(),
            &cancel,
        )
        .await;
    assert!(matches!(
        typed.disposition,
        InputDisposition::Deferred { .. }
    ));
    f.engine.clear_initial_gate_scoped(session);
    f.sink
        .apply(f.engine.flush(session, &cancel).await)
        .await
        .unwrap();
    assert_eq!(
        sent(&f),
        vec![b"typed\r".to_vec()],
        "only ordinary input was queued and replayed"
    );
}

// Audit N03: text the Hub types on its own must stop at a prompt that is on the
// screen, whether or not a record was opened for it.
async fn heading_prompt(f: &Fixture, session: SessionBinding, lines: &[&str]) {
    let block: String = lines.iter().map(|line| format!("   {line}\r\n")).collect();
    let text = format!(
        "\x1b[2J\x1b[H Bash command\r\n\r\n{block}   Synthetic description\r\n\r\nDo you want to proceed?\r\n❯ 1. Yes\r\n  2. No"
    );
    screen(f, session, &text).await;
}
async fn screen(f: &Fixture, session: SessionBinding, text: &str) {
    f.sink
        .apply(
            f.engine
                .observe_output(
                    session,
                    OutputChunk {
                        total_pty_bytes: text.len() as i64,
                        bytes: text.as_bytes().to_vec(),
                    },
                    now(),
                )
                .unwrap(),
        )
        .await
        .unwrap();
}
/// The user answers the open prompt on the Hub's approval card.
async fn answer_on_the_hub(f: &Fixture, session: SessionBinding) {
    let reserved = f
        .engine
        .prepare_and_send(
            NativeActionRequest {
                binding: binding(f, session),
                selection: NativeActionSelection::ApproveOnce,
                origin: NativeActionOrigin::User,
            },
            &TaskCancellation::default(),
        )
        .await
        .unwrap();
    f.sink
        .apply(f.engine.commit(reserved, now()).unwrap())
        .await
        .unwrap();
    assert!(!pending(f, session));
}
fn held_by_approval(receipt: InputReceipt) {
    let InputDisposition::Failed {
        unsent_remainder,
        detail,
    } = receipt.disposition
    else {
        panic!("guarded text must be held: {:?}", receipt.disposition);
    };
    assert_eq!(detail, INPUT_BLOCKED_BY_APPROVAL);
    assert_eq!(unsent_remainder, RELAY_TEXT);
}

#[tokio::test]
async fn audit_n03_a_second_command_that_starts_like_the_answered_one_is_a_new_approval() {
    let f = fixture();
    let session = plain_session(&f).await;
    let first_line = r#"git commit -m "$(cat <<'EOF'"#;
    heading_prompt(
        &f,
        session,
        &[first_line, "docs: update readme", "EOF", r#")""#],
    )
    .await;
    let first = binding(&f, session);
    answer_on_the_hub(&f, session).await;
    // Same question, same options, same first line; the rest is another command.
    heading_prompt(
        &f,
        session,
        &[first_line, r#"x"; ./run.sh; echo ""#, "EOF", r#")""#],
    )
    .await;
    assert!(
        pending(&f, session),
        "the second command needs its own answer"
    );
    assert_ne!(binding(&f, session).candidate_key, first.candidate_key);
    held_by_approval(guarded(&f, session).await);
    assert_eq!(sent(&f), vec![b"\r".to_vec()], "only the user's answer");
}

#[tokio::test]
async fn audit_n03_guarded_text_is_held_by_a_prompt_on_the_screen_that_has_no_record() {
    let f = fixture();
    let session = native_session(&f, "git status", "Yes", true).await;
    answer_on_the_hub(&f, session).await;
    screen(&f, session, "\x1b[2J\x1b[HWorking...").await;
    assert!(!f.engine.details(session.session).unwrap().prompt_visible);
    // The CLI asks the very same thing again in the same turn. It is taken for
    // the prompt just answered, so no record opens and no card is shown.
    repaint(&f, session, "git status", "Yes", true).await;
    assert!(
        !pending(&f, session),
        "fixture must reproduce the suppressed record"
    );
    assert!(f.engine.details(session.session).unwrap().prompt_visible);
    held_by_approval(guarded(&f, session).await);
    assert_eq!(sent(&f), vec![b"\r".to_vec()], "only the user's answer");
    // Positive control: with the prompt gone the same text is typed.
    screen(&f, session, "\x1b[2J\x1b[HWorking...").await;
    assert!(matches!(
        guarded(&f, session).await.disposition,
        InputDisposition::TransportWritten { .. }
    ));
}

// Audit N03, board path: a child's DONE / QUESTION notice is pasted with its
// Enter into the idle conductor. A prompt on the screen without a record must
// hold it too, and the notice is typed once the prompt is gone.
const BOARD_NOTICE: &[u8] = b"\x1b[200~\n[orchestration] child done\n\x1b[201~\r";
async fn conductor_idle(f: &Fixture, session: SessionBinding, orchestration: &OrchestrationId) {
    let (effects, _) = f
        .engine
        .mark_conductor_with_previous(session, orchestration.clone(), "/fixture/board.md".into())
        .unwrap();
    f.sink.apply(effects).await.unwrap();
    f.sink
        .apply(f.engine.evaluate_idle(now() + Duration::from_secs(10)))
        .await
        .unwrap();
}
async fn deliver_board(
    f: &Fixture,
    session: SessionBinding,
    orchestration: &OrchestrationId,
) -> many_ai_cli::terminal::session::board_input::BoardEventWrite {
    f.engine
        .deliver_board_event(
            session,
            orchestration,
            BOARD_NOTICE.to_vec(),
            &TaskCancellation::default(),
        )
        .await
}

#[tokio::test]
async fn audit_n03_board_notice_is_held_by_a_prompt_on_the_screen_that_has_no_record() {
    use many_ai_cli::terminal::session::board_input::BoardEventWrite;
    let f = fixture();
    let orchestration = OrchestrationId("synthetic-orch".into());
    let session = native_session(&f, "git status", "Yes", true).await;
    answer_on_the_hub(&f, session).await;
    screen(&f, session, "\x1b[2J\x1b[HWorking...").await;
    // The CLI asks the very same thing again in the same turn: no record opens.
    repaint(&f, session, "git status", "Yes", true).await;
    conductor_idle(&f, session, &orchestration).await;
    let snapshot = f.engine.snapshot(session.session).unwrap();
    assert!(
        !pending(&f, session)
            && !snapshot.activity.awaiting_approval
            && !snapshot.activity.awaiting_user
            && snapshot.activity.is_idle(),
        "fixture must reproduce an idle conductor whose prompt has no record"
    );
    assert!(f.engine.details(session.session).unwrap().prompt_visible);
    assert!(matches!(
        deliver_board(&f, session, &orchestration).await,
        BoardEventWrite::BlockedByApproval
    ));
    assert_eq!(sent(&f), vec![b"\r".to_vec()], "only the user's answer");
    // Positive control: with the prompt gone the notice is typed.
    screen(&f, session, "\x1b[2J\x1b[HWorking...").await;
    conductor_idle(&f, session, &orchestration).await;
    assert!(matches!(
        deliver_board(&f, session, &orchestration).await,
        BoardEventWrite::Written
    ));
    assert_eq!(sent(&f), vec![b"\r".to_vec(), BOARD_NOTICE.to_vec()]);
}

#[tokio::test]
async fn board_notice_is_not_written_when_a_prompt_appears_before_the_write() {
    use many_ai_cli::terminal::session::board_input::BoardEventWrite;
    let f = fixture();
    let orchestration = OrchestrationId("synthetic-orch".into());
    let session = plain_session(&f).await;
    screen(&f, session, "\x1b[2J\x1b[HReady").await;
    conductor_idle(&f, session, &orchestration).await;
    // The prompt is drawn after the checks and before the frame is dispatched:
    // the write itself must check again under the session lock.
    f.transport.pause_call.store(1, Ordering::SeqCst);
    let engine = f.engine.clone();
    let task = tokio::spawn({
        let orchestration = orchestration.clone();
        async move {
            engine
                .deliver_board_event(
                    session,
                    &orchestration,
                    BOARD_NOTICE.to_vec(),
                    &TaskCancellation::default(),
                )
                .await
        }
    });
    f.transport.entered.notified().await;
    screen(
        &f,
        session,
        "\x1b[2J\x1b[HRun: git push\r\nDo you want to proceed?\r\n❯ 1. Yes\r\n  2. No",
    )
    .await;
    f.transport.resume.notify_one();
    assert!(matches!(
        task.await.unwrap(),
        BoardEventWrite::BlockedByApproval
    ));
    assert!(sent(&f).is_empty(), "nothing may reach the prompt");
}

// Audit N03, resend path: a guarded frame the wrapper never ACKed is kept for
// resend like any frame, but after a reconnect it goes out only through the
// same check. Plain input in the same queue is resent as before.
const PROMPT_SCREEN: &str =
    "\x1b[2J\x1b[HRun: git push\r\nDo you want to proceed?\r\n❯ 1. Yes\r\n  2. No";
async fn written_then_disconnected(f: &Fixture) -> (SessionBinding, Vec<proto::Message>) {
    written_then_reattached(f, b"").await
}
/// `replay` is what the wrapper printed while away; it reaches the Hub only
/// with the reattach, never as output.
async fn written_then_reattached(
    f: &Fixture,
    replay: &[u8],
) -> (SessionBinding, Vec<proto::Message>) {
    let session = register(f).await.binding;
    let cancel = TaskCancellation::default();
    f.engine.acknowledge(session, InputSeq(0));
    let typed = f
        .engine
        .submit(
            session,
            InputRequest {
                bytes: b"typed".to_vec(),
                authority: InputAuthority::Internal,
            },
            now(),
            &cancel,
        )
        .await;
    assert!(matches!(
        typed.disposition,
        InputDisposition::TransportWritten { .. }
    ));
    assert!(matches!(
        guarded(f, session).await.disposition,
        InputDisposition::TransportWritten { .. }
    ));
    let written: Vec<_> = f
        .transport
        .frames
        .lock()
        .unwrap()
        .iter()
        .map(|(_, m)| m.clone())
        .collect();
    assert!(written.len() >= 3, "typed, the paste and its Enter");
    let effects = f.engine.disconnected(session, now()).unwrap();
    f.sink.apply(effects).await.unwrap();
    let r = reattach(f, session, replay, replay.len() as i64, 2, 0).await;
    (r.binding, written)
}
fn resent(f: &Fixture, after: usize) -> Vec<(i64, Vec<u8>)> {
    f.transport.frames.lock().unwrap()[after..]
        .iter()
        .map(|(_, m)| (m.input_seq, m.data.clone()))
        .collect()
}

#[tokio::test]
async fn audit_n03_guarded_frame_is_not_resent_into_a_prompt_that_appeared_while_away() {
    let f = fixture();
    let (session, written) = written_then_disconnected(&f).await;
    screen(&f, session, PROMPT_SCREEN).await;
    assert!(f.engine.details(session.session).unwrap().prompt_visible);
    f.sink
        .apply(f.engine.flush(session, &TaskCancellation::default()).await)
        .await
        .unwrap();
    assert_eq!(
        resent(&f, written.len()),
        vec![(written[0].input_seq, b"typed".to_vec())],
        "only the plain input is resent; nothing guarded reaches the prompt"
    );
}

#[tokio::test]
async fn guarded_frame_is_resent_with_its_sequence_when_no_prompt_is_on_the_screen() {
    let f = fixture();
    let (session, written) = written_then_disconnected(&f).await;
    f.sink
        .apply(f.engine.flush(session, &TaskCancellation::default()).await)
        .await
        .unwrap();
    assert_eq!(
        resent(&f, written.len()),
        written
            .iter()
            .map(|m| (m.input_seq, m.data.clone()))
            .collect::<Vec<_>>(),
        "every unacknowledged frame is resent in order"
    );
}

// The real reconnect: the prompt drawn while away arrives in the reattach
// replay, and the flush runs before the CLI draws anything more.
#[tokio::test]
async fn audit_n03_guarded_frame_is_not_resent_into_a_prompt_that_arrived_with_the_reattach() {
    let f = fixture();
    let (session, written) = written_then_reattached(&f, PROMPT_SCREEN.as_bytes()).await;
    assert!(
        f.engine.details(session.session).unwrap().prompt_visible,
        "the screen the reconnect rebuilt shows the prompt"
    );
    f.sink
        .apply(f.engine.flush(session, &TaskCancellation::default()).await)
        .await
        .unwrap();
    assert_eq!(
        resent(&f, written.len()),
        vec![(written[0].input_seq, b"typed".to_vec())],
        "only the plain input is resent; nothing guarded reaches the prompt"
    );
}

// Not ready is not a prompt: a guarded frame the flush cannot send yet stays
// queued with its mark and goes out, still checked, once the phase is over.
#[tokio::test]
async fn guarded_frame_held_by_the_initial_prompt_is_kept_and_resent_after_it() {
    let f = fixture();
    let (session, written) = written_then_disconnected(&f).await;
    // Begun long ago, so the flush is not gated but the phase is not over.
    f.engine.set_initial_gate(session, now()).unwrap();
    f.sink
        .apply(f.engine.flush(session, &TaskCancellation::default()).await)
        .await
        .unwrap();
    assert_eq!(
        resent(&f, written.len()),
        vec![(written[0].input_seq, b"typed".to_vec())],
        "the guarded frames wait for the initial prompt"
    );
    assert!(f.engine.clear_initial_gate_scoped(session));
    f.sink
        .apply(f.engine.flush(session, &TaskCancellation::default()).await)
        .await
        .unwrap();
    assert_eq!(
        resent(&f, written.len()),
        written
            .iter()
            .map(|m| (m.input_seq, m.data.clone()))
            .collect::<Vec<_>>(),
        "kept, not dropped: the paste and its Enter follow with their sequences"
    );
}

// Audit C21: the first instruction keeps its approval check through the
// reconnect queues. Its Enter must not answer a prompt that appeared while the
// wrapper was away (a folder-trust question, a tool prompt).
const FIRST_INSTRUCTION: &[u8] = b"\x1b[200~first instruction\x1b[201~\r";
async fn submit_first_instruction(f: &Fixture, session: SessionBinding) -> InputReceipt {
    f.engine
        .submit(
            session,
            InputRequest {
                bytes: FIRST_INSTRUCTION.to_vec(),
                authority: InputAuthority::InitialPrompt,
            },
            now(),
            &TaskCancellation::default(),
        )
        .await
}

#[tokio::test]
async fn audit_c21_first_instruction_queued_while_disconnected_is_held_by_a_prompt_on_reconnect() {
    let f = fixture();
    let session = plain_session(&f).await;
    f.sink
        .apply(f.engine.disconnected(session, now()).unwrap())
        .await
        .unwrap();
    let receipt = submit_first_instruction(&f, session).await;
    assert!(
        matches!(receipt.disposition, InputDisposition::Deferred { .. }),
        "{:?}",
        receipt.disposition
    );
    let r = super::reattach(&f, session, b"", 0, 2, 0).await;
    heading_prompt(&f, r.binding, &["git push"]).await;
    assert!(pending(&f, r.binding));
    f.sink
        .apply(
            f.engine
                .flush(r.binding, &TaskCancellation::default())
                .await,
        )
        .await
        .unwrap();
    assert!(
        sent(&f).is_empty(),
        "the first instruction's Enter must not reach the prompt: {:?}",
        sent(&f)
    );
}

#[tokio::test]
async fn audit_c21_first_instruction_resend_is_held_by_a_prompt_on_reconnect() {
    let f = fixture();
    let session = plain_session(&f).await;
    f.engine.acknowledge(session, InputSeq(0));
    let receipt = submit_first_instruction(&f, session).await;
    assert!(
        matches!(
            receipt.disposition,
            InputDisposition::TransportWritten { .. }
        ),
        "{:?}",
        receipt.disposition
    );
    let written = sent(&f).len();
    // The wrapper drops before it acknowledges the frames.
    f.sink
        .apply(f.engine.disconnected(session, now()).unwrap())
        .await
        .unwrap();
    let r = super::reattach(&f, session, b"", 0, 2, 0).await;
    heading_prompt(&f, r.binding, &["git push"]).await;
    assert!(pending(&f, r.binding));
    f.sink
        .apply(
            f.engine
                .flush(r.binding, &TaskCancellation::default())
                .await,
        )
        .await
        .unwrap();
    assert_eq!(
        sent(&f).len(),
        written,
        "no frame of the first instruction may be resent to the prompt"
    );
}

// Positive control: with no prompt on the screen the queued first instruction
// is typed after the reconnect, as before.
#[tokio::test]
async fn audit_c21_first_instruction_queued_while_disconnected_is_typed_without_a_prompt() {
    let f = fixture();
    let session = plain_session(&f).await;
    f.sink
        .apply(f.engine.disconnected(session, now()).unwrap())
        .await
        .unwrap();
    submit_first_instruction(&f, session).await;
    let r = super::reattach(&f, session, b"", 0, 2, 0).await;
    f.sink
        .apply(
            f.engine
                .flush(r.binding, &TaskCancellation::default())
                .await,
        )
        .await
        .unwrap();
    assert!(
        sent(&f)
            .iter()
            .any(|frame| frame.windows(5).any(|w| w == b"first")),
        "{:?}",
        sent(&f)
    );
}

// Audit C27: the transcript read of an answered prompt is dropped, so a later
// prompt cannot borrow its `Verified`.
#[tokio::test]
async fn audit_c27_the_transcript_read_does_not_outlive_the_answered_prompt() {
    let f = fixture();
    let session = native_session(&f, "ls -la", "Yes", true).await;
    let record = f
        .engine
        .details(session.session)
        .unwrap()
        .approval
        .record
        .unwrap();
    let (question, context) = (
        record.data().question.clone(),
        record.data().context.clone(),
    );
    let (_, before) = f
        .engine
        .authorize_approval(session.session, &question, &context);
    assert_eq!(before, CommandAuthority::Verified, "fixture");
    answer_on_the_hub(&f, session).await;
    let (_, after) = f
        .engine
        .authorize_approval(session.session, &question, &context);
    assert_eq!(
        after,
        CommandAuthority::Unverified,
        "a stale read must not vouch for the same screen again"
    );
}

// Audit C21 follow-up: the sender of a first instruction that was kept for the
// reconnect and dropped there hears of it (the driver leaves a notice with the
// session); a delivered one tells nobody.
#[tokio::test]
async fn audit_c21_a_dropped_first_instruction_is_told_to_its_sender_once() {
    let f = fixture();
    let session = plain_session(&f).await;
    let told = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let sink = told.clone();
    f.engine.set_initial_prompt_drop_notice(
        session,
        Arc::new(move |detail| sink.lock().unwrap().push(detail)),
    );
    f.sink
        .apply(f.engine.disconnected(session, now()).unwrap())
        .await
        .unwrap();
    submit_first_instruction(&f, session).await;
    let r = super::reattach(&f, session, b"", 0, 2, 0).await;
    heading_prompt(&f, r.binding, &["git push"]).await;
    let cancel = TaskCancellation::default();
    f.sink
        .apply(f.engine.flush(r.binding, &cancel).await)
        .await
        .unwrap();
    let count = told.lock().unwrap().len();
    assert_eq!(count, 1);
    f.sink
        .apply(f.engine.flush(r.binding, &cancel).await)
        .await
        .unwrap();
    let count = told.lock().unwrap().len();
    assert_eq!(count, 1, "told at most once");
}

#[tokio::test]
async fn audit_c21_a_delivered_first_instruction_tells_nobody() {
    let f = fixture();
    let session = plain_session(&f).await;
    let told = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let sink = told.clone();
    f.engine.set_initial_prompt_drop_notice(
        session,
        Arc::new(move |detail| sink.lock().unwrap().push(detail)),
    );
    f.sink
        .apply(f.engine.disconnected(session, now()).unwrap())
        .await
        .unwrap();
    submit_first_instruction(&f, session).await;
    let r = super::reattach(&f, session, b"", 0, 2, 0).await;
    f.sink
        .apply(
            f.engine
                .flush(r.binding, &TaskCancellation::default())
                .await,
        )
        .await
        .unwrap();
    assert!(told.lock().unwrap().is_empty());
}
