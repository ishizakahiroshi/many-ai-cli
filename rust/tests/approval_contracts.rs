use many_ai_cli::proto::time::Timestamp;
use many_ai_cli::{
    approval::{
        identity::*,
        marker::*,
        record::{ApprovalState, confirmed_turn_text},
        summary::*,
    },
    proto::{self, core::*},
};
use std::time::Duration;
fn option(num: i64, label: &str, send: &str) -> proto::ApprovalOption {
    proto::ApprovalOption {
        num,
        label: label.into(),
        send_text: send.into(),
        ..Default::default()
    }
}
fn data(provider: &str, question: &str, source: &str, origin: &str) -> ApprovalRecordData {
    let options = vec![option(1, "Yes", ""), option(2, "No", "")];
    ApprovalRecordData {
        candidate: candidate(
            provider,
            "native",
            question,
            "",
            &options,
            ApprovalSourceEpoch(1),
        ),
        sig: "same-ledger-sig".into(),
        origin: origin.into(),
        source: source.into(),
        kind: "native".into(),
        block: "".into(),
        question: question.into(),
        context: "".into(),
        options,
        summary: summarize(question, ""),
        detected_at: Timestamp::UNIX_EPOCH + Duration::from_secs(100),
    }
}
#[test]
fn candidate_identity_ignores_labels_order_and_reflow() {
    let a = candidate(
        "CLAUDE",
        "Native",
        "Run: git\nstatus",
        "",
        &[option(2, "No", "n"), option(1, "Yes", "y")],
        ApprovalSourceEpoch(1),
    );
    let b = candidate(
        "claude",
        "native",
        "Run: git status",
        "",
        &[option(1, "label repainted", "y"), option(2, "拒否", "n")],
        ApprovalSourceEpoch(1),
    );
    assert_eq!(a, b);
    assert!(!a.same_candidate(&CandidateIdentity {
        source_epoch: ApprovalSourceEpoch(2),
        ..b
    }));
    let x = candidate(
        "claude",
        "native",
        "Proceed?",
        "Run: git status",
        &[option(1, "Yes", "")],
        ApprovalSourceEpoch(1),
    );
    let y = candidate(
        "claude",
        "native",
        "Proceed?",
        "Run: git diff",
        &[option(1, "Yes", "")],
        ApprovalSourceEpoch(1),
    );
    assert_ne!(x.key, y.key);
}
#[test]
fn audit_n03_heading_prompts_differ_by_every_command_line_and_survive_rewrap() {
    // Only the first line under the heading was in the identity, so a second
    // command that starts alike was the prompt just answered: no record.
    let key = |context: &str| {
        candidate(
            "claude",
            "native",
            "Do you want to proceed?",
            context,
            &[option(1, "Yes", ""), option(2, "No", "")],
            ApprovalSourceEpoch(1),
        )
        .key
    };
    let first = " Bash command\n\n   git commit -m \"$(cat <<'EOF'\n   docs: update readme\n   EOF\n   )\"\n   Synthetic description\n\n Do you want to proceed?\n❯ 1. Yes\n  2. No";
    let second = first.replace("docs: update readme", "x\"; ./run.sh; echo \"");
    assert_ne!(key(first), key(&second));
    // The same command at another width, with the focus on the other option.
    let redrawn = first
        .replace("docs: update readme", "docs: update\n   readme")
        .replace("❯ 1. Yes\n  2. No", "  1. Yes\n❯ 2. No");
    assert_ne!(redrawn, first);
    assert_eq!(key(first), key(&redrawn));
}
#[test]
fn marker_identity_and_corruption_classification() {
    let a = format!("{OPEN}\nQ1 choose?\n1. Yes\n2. No\nN. User specifies\n{CLOSE}");
    let b = format!("{OPEN}\nQ1 choose?\n2. deny\n1. allow\n{CLOSE}");
    assert_eq!(
        marker_candidate("grok", &a, ApprovalSourceEpoch(1)),
        marker_candidate("grok", &b, ApprovalSourceEpoch(1))
    );
    assert_eq!(classify(&a), "");
    assert_eq!(
        classify(&format!("{OPEN}\n3. missing\n{CLOSE}")),
        "option_start"
    );
    assert_eq!(
        classify(&format!("{OPEN}\n1. a\n1. b\n{CLOSE}")),
        "duplicate_option"
    );
    assert_eq!(classify(&format!("{OPEN}\n1. a───\n{CLOSE}")), "box_rule");
    assert_eq!(classify(&format!("{OPEN}\n──────\n1. a\n{CLOSE}")), "");
    assert_eq!(extract(&format!("{a}\n{b}")).unwrap().block, b);
}
#[test]
fn record_closure_precedes_reused_signature_insert() {
    let now = Timestamp::UNIX_EPOCH;
    let mut state = ApprovalState::new(LiveSessionId(1), "claude".into());
    assert_eq!(
        state
            .observe(data("claude", "first?", "transcript", "marker"), None, now)
            .0
            .len(),
        4
    );
    let effects = state.observe(data("claude", "second?", "transcript", "marker"), None, now);
    assert!(matches!(
        effects.0[0],
        CoreEffect::Persist(PersistenceEffect::ApprovalConsumed { .. })
    ));
    assert!(matches!(effects.0[1], CoreEffect::Broadcast(_)));
    assert!(matches!(
        effects.0[2],
        CoreEffect::Notify(CoreEvent::ApprovalOpened { .. })
    ));
    assert!(matches!(
        effects.0[3],
        CoreEffect::Persist(PersistenceEffect::ApprovalDetected(_))
    ));
    assert!(matches!(effects.0[4], CoreEffect::Broadcast(_)));
    assert!(matches!(
        effects.0[5],
        CoreEffect::Notify(CoreEvent::ApprovalPublished { .. })
    ));
    assert_eq!(state.version(), ApprovalStateVersion(3));
    assert_eq!(state.record().unwrap().data().question, "second?");
}
#[test]
fn transcript_user_turn_allows_repeated_question() {
    let now = Timestamp::UNIX_EPOCH;
    let mut state = ApprovalState::new(LiveSessionId(1), "claude".into());
    let d = data("claude", "again?", "transcript", "marker");
    state.observe(d.clone(), None, now);
    state.submitted_turn("answer", now);
    assert!(state.observe(d.clone(), None, now).0.is_empty());
    state.transcript_user_boundary();
    assert!(!state.observe(d, None, now).0.is_empty());
    assert_eq!(state.epoch(), ApprovalSourceEpoch(2));
}
#[test]
fn vt_answer_carries_without_ttl_while_latest_question_remains() {
    let now = Timestamp::UNIX_EPOCH;
    let mut state = ApprovalState::new(LiveSessionId(1), "grok".into());
    let d = data("grok", "again?", "go_vt", "marker");
    let identity = d.candidate.clone();
    state.observe(d.clone(), None, now);
    state.submitted_turn("answer", now);
    for _ in 0..8 {
        state.user_turn_boundary(Some(&identity));
        assert!(state.observe(d.clone(), Some(&identity), now).0.is_empty());
    }
    state.user_turn_boundary(None);
    assert!(!state.observe(d, None, now).0.is_empty());
}
#[test]
fn native_record_blocks_only_vt_marker_while_visible() {
    let now = Timestamp::UNIX_EPOCH;
    let mut state = ApprovalState::new(LiveSessionId(1), "claude".into());
    state.observe(data("claude", "native?", "go_vt", "native"), None, now);
    assert!(
        state
            .observe(data("claude", "old?", "go_vt", "marker"), None, now)
            .0
            .is_empty()
    );
    assert!(
        !state
            .observe(data("claude", "fresh?", "transcript", "marker"), None, now)
            .0
            .is_empty()
    );
    state.observe(data("claude", "native?", "go_vt", "native"), None, now);
    state.note_native_seen(false);
    assert!(
        !state
            .observe(data("claude", "old?", "go_vt", "marker"), None, now)
            .0
            .is_empty()
    );
}
#[test]
fn late_consumption_cannot_close_newer_record() {
    let now = Timestamp::UNIX_EPOCH;
    let mut state = ApprovalState::new(LiveSessionId(1), "claude".into());
    let d = data("claude", "again?", "transcript", "marker");
    state.observe(d, None, now);
    let old = state.record().unwrap().data().clone();
    state.submitted_turn("yes", now);
    state.transcript_user_boundary();
    state.observe(old.clone(), None, now);
    let binding = ApprovalActionBinding {
        session: SessionBinding {
            session: LiveSessionId(1),
            incarnation: SessionIncarnation(1),
            wrapper: WrapperConnectionId(1),
        },
        candidate_key: old.candidate.key,
        source_epoch: old.candidate.source_epoch,
        sig: old.sig,
    };
    assert!(matches!(
        state.consume(&binding, "yes", now),
        Err(ApprovalActionError::StaleCandidate)
    ));
    assert!(state.record().is_some());
}
#[test]
fn native_action_answers_preserve_exact_input_while_marker_answers_stay_bounded() {
    let now = Timestamp::UNIX_EPOCH;
    for selected in ["\r".to_owned(), " \u{1b}[B\r ".to_owned(), "界".repeat(201)] {
        for origin in ["native", "marker"] {
            let mut state = ApprovalState::new(LiveSessionId(1), "claude".into());
            state.observe(data("claude", "continue?", "go_vt", origin), None, now);
            let record = state.record().unwrap().data();
            let binding = ApprovalActionBinding {
                session: SessionBinding {
                    session: LiveSessionId(1),
                    incarnation: SessionIncarnation(1),
                    wrapper: WrapperConnectionId(1),
                },
                candidate_key: record.candidate.key.clone(),
                source_epoch: record.candidate.source_epoch,
                sig: record.sig.clone(),
            };
            let effects = state.consume(&binding, &selected, now).unwrap();
            let CoreEffect::Persist(PersistenceEffect::ApprovalConsumed { selected_text, .. }) =
                &effects.0[0]
            else {
                panic!("approval consumption must precede its broadcast");
            };
            let expected = if origin == "native" {
                selected.clone()
            } else {
                selected.trim().chars().take(200).collect()
            };
            assert_eq!(selected_text, &expected, "origin: {origin}");
        }
    }

    let mut state = ApprovalState::new(LiveSessionId(1), "claude".into());
    state.observe(
        data("claude", "continue?", "transcript", "marker"),
        None,
        now,
    );
    let effects = state.submitted_turn(&format!("\r {} \n", "界".repeat(201)), now);
    assert!(matches!(
        &effects.0[0],
        CoreEffect::Persist(PersistenceEffect::ApprovalConsumed { selected_text, .. })
            if selected_text == &"界".repeat(200)
    ));
}
#[test]
fn ledger_restore_is_narrow_and_preserves_different_consumed_slot() {
    let mut state = ApprovalState::new(LiveSessionId(1), "grok".into());
    let id = candidate(
        "grok",
        "marker",
        "question",
        "",
        &[],
        ApprovalSourceEpoch(1),
    );
    let mut row = ApprovalRow {
        candidate_key: id.key.clone(),
        source: "go_vt".into(),
        kind: "marker".into(),
        state: "resolved".into(),
        selected_text: "yes".into(),
        ..Default::default()
    };
    row.selected_text.clear();
    assert!(!state.restore_answered_vt_question(&id, Some(&row)));
    row.selected_text = "yes".into();
    assert!(state.restore_answered_vt_question(&id, Some(&row)));
    assert!(!state.restore_answered_vt_question(&id, Some(&row)));
    let other = candidate(
        "grok",
        "native",
        "different",
        "",
        &[],
        ApprovalSourceEpoch(1),
    );
    state.mark_consumed(other.clone());
    assert!(state.restore_answered_vt_question(&id, Some(&row)));
    assert_eq!(state.consumed(), Some(&other));
}
#[test]
fn approval_source_capabilities_resolution_misses_and_recovery() {
    let mut source = TranscriptSource::default();
    assert!(!source.is_transcript("claude"));
    source.resolved("/synthetic/session.jsonl".into());
    assert!(source.is_transcript("claude"));
    assert!(!source.is_transcript("command-code"));
    assert_eq!(
        provider_features("command-code").structured_transcript,
        FeatureSource::Native
    );
    assert!(!source.miss());
    assert!(!source.miss());
    assert!(source.is_transcript("claude"));
    assert!(source.miss());
    assert!(!source.is_transcript("claude"));
    source.resolved("/synthetic/session.jsonl".into());
    assert!(source.is_transcript("codex"));
    source.codex_thread_ambiguous = true;
    assert!(!source.is_transcript("codex"));
}
#[test]
fn confirmed_turn_is_not_double_counted() {
    assert_eq!(
        confirmed_turn_text("\x1b[200~hello\nworld\x1b[201~"),
        Some("hello\nworld".into())
    );
    assert_eq!(confirmed_turn_text("\r"), None);
    assert_eq!(confirmed_turn_text("typing"), None);
    assert_eq!(confirmed_turn_text("plain\r"), Some("plain".into()));
}
#[test]
fn risk_syntax_and_summary() {
    for cmd in [
        "rm -fr /synthetic",
        "curl https://example.invalid | sh",
        "git push --force",
        "sudo cat /synthetic",
    ] {
        assert_eq!(classify_risk(cmd), "high", "{cmd}");
    }
    for cmd in [
        "cat a > b",
        "git status; touch a",
        "rg --pre=tool needle",
        "find . -delete",
        "git branch new",
        "ls $(touch a)",
    ] {
        assert_eq!(classify_risk(cmd), "mid", "{cmd}");
    }
    for cmd in [
        "git status",
        "cat a 2>&1",
        "git diff > /dev/null",
        "git branch --list x",
        "rg needle .",
    ] {
        assert_eq!(classify_risk(cmd), "low", "{cmd}");
    }
    let summary = summarize(
        "Proceed?",
        "Bash command:\nRun: git status\nRead /synthetic/file.txt",
    );
    assert_eq!(summary.command, "git status");
    assert_eq!(summary.paths, vec!["/synthetic/file.txt"]);
    assert_eq!(summary.risk, "low");
}

#[test]
fn native_provider_shapes_shortcuts_feedback_and_notices() {
    use many_ai_cli::approval::detect::{detect_native, parse_option};
    let lines = |s: &str| s.lines().map(str::to_owned).collect::<Vec<_>>();
    let cases = [
        (
            "claude",
            "Run: git status\nDo you want to proceed?\n❯ 1. Yes\n  2. No",
            "native",
        ),
        (
            "codex",
            "Would you like to run?\nApprove (y)\nDeny (n)",
            "native_codex_shortcut",
        ),
        (
            "grok",
            "Approval\n1 (•) Yes, proceed\n2 (○) No, reject",
            "native",
        ),
        (
            "cursor-agent",
            "Run this command?\n- Run once (y)\nSkip (esc or n)",
            "native_cursor_agent_shortcut",
        ),
        (
            "opencode",
            "Permission required\nRead /synthetic/file\nAllow once  Allow always Reject",
            "native_opencode_shortcut",
        ),
        (
            "command-code",
            "Tool Permission\n❯ 1. Yes\n2. No\nenter select",
            "native",
        ),
        ("claude", "1 to review · 2 to send · 0 to dismiss", "native"),
        (
            "claude",
            "← ☐ scope →\nReview your answers",
            "ask_user_question",
        ),
    ];
    for (provider, text, kind) in cases {
        let detected = detect_native(provider, &lines(text), &[])
            .unwrap_or_else(|| panic!("missing {provider}: {text}"));
        assert_eq!(detected.kind, kind);
        if provider == "command-code" {
            assert_eq!(detected.options[0].send_text, "\r");
            assert_eq!(detected.options[1].send_text, "\x1b[B\r");
        }
    }
    assert_eq!(
        parse_option("cursor-agent", "Auto-run everything (shift+tab)")
            .unwrap()
            .send_text,
        "\x1b[Z"
    );
    assert!(
        detect_native(
            "opencode",
            &lines("Select model\nRecent\nAllow once Allow always Reject"),
            &[]
        )
        .is_none()
    );
    assert!(
        detect_native(
            "claude",
            &lines("Choose model\n❯ 1. model a\n2. model b"),
            &[]
        )
        .is_none()
    );
}
/// OpenCode 2 words the second button "Always allow" (1 wrote "Allow always")
/// and puts a key hint line under the buttons. The declared labels only name
/// the buttons by position, and the keys sent are the same in both versions.
#[test]
fn opencode_v2_permission_prompt_answers_by_the_same_positions() {
    use many_ai_cli::approval::detect::detect_native;
    let screen = [
        "△ Permission required",
        "$ echo hello",
        "",
        "Allow once   Always allow   Reject",
        "ctrl+f fullscreen   ⇆ select   enter confirm",
    ];
    let lines: Vec<String> = screen.iter().map(|l| (*l).to_owned()).collect();
    let detected = detect_native("opencode", &lines, &[]).expect("v2 permission prompt");
    assert_eq!(detected.kind, "native_opencode_shortcut");
    assert_eq!(detected.question, "$ echo hello");
    let options: Vec<_> = detected
        .options
        .iter()
        .map(|o| (o.label.as_str(), o.send_text.as_str(), o.is_current))
        .collect();
    assert_eq!(
        options,
        [
            ("Allow once", "\r", true),
            ("Allow always", "\x1b[C\r", false),
            ("Reject", "\x1b[C\x1b[C\r", false),
        ]
    );
    // The v1 screen is answered the same way.
    let v1: Vec<String> = [
        "Permission required",
        "$ echo hello",
        "Allow once  Allow always  Reject",
    ]
    .iter()
    .map(|l| (*l).to_owned())
    .collect();
    let old = detect_native("opencode", &v1, &[]).expect("v1 permission prompt");
    assert!(old.options == detected.options);
}
#[test]
fn provider_summary_masks_only_synthetic_secrets() {
    use many_ai_cli::approval::detect::detect_native;
    let lines = vec![
        "Run: echo token=syntheticvalue123".into(),
        "Do you want to proceed?".into(),
        "❯ 1. Yes".into(),
        "2. No".into(),
    ];
    let a = detect_native("claude", &lines, &[]).unwrap();
    assert!(!a.summary.command.contains("syntheticvalue123"));
    assert!(a.summary.raw.contains("[REDACTED]"));
}

#[test]
fn audit_n01_provider_summary_is_judged_before_it_is_masked() {
    use many_ai_cli::approval::detect::detect_native;
    // The value of a masked name is where the second command sits. The summary
    // still shows none of it, and its risk is the risk of what runs.
    for (command, value, risk) in [
        ("git status secret=x|sudo sh", "x|sudo", "high"),
        ("ls token=$(./run.sh)", "$(./run.sh)", "mid"),
        ("cat a.txt password=x|./run.sh", "x|./run.sh", "mid"),
        (
            "cat a.txt token=syntheticvalue123",
            "syntheticvalue123",
            "mid",
        ),
    ] {
        let lines = vec![
            format!("Run: {command}"),
            "Do you want to proceed?".into(),
            "❯ 1. Yes".into(),
            "2. No".into(),
        ];
        let a = detect_native("claude", &lines, &[]).unwrap();
        assert_eq!(a.summary.risk, risk, "{command}");
        assert!(a.summary.command.contains("[REDACTED]"), "{command}");
        let shown = [a.summary.command.as_str(), a.summary.raw.as_str()]
            .into_iter()
            .chain(a.summary.paths.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!shown.contains(value), "{command}");
    }
}

#[test]
fn go_oracle_risk_summaries_and_native_detectors() {
    use many_ai_cli::approval::detect::detect_native;
    let corpus: serde_json::Value = serde_json::from_str(include_str!(
        "fixtures/core/approval/approval-oracle-21d0bc7.json"
    ))
    .unwrap();
    for case in corpus["risks"].as_array().unwrap() {
        let command = case["command"].as_str().unwrap();
        // Audit C18b: a deliberate divergence from the Go oracle. `$null` is a
        // variable in sh, so output to it is a write redirect here.
        if command == "cat a >\"$null\"" {
            assert!(has_write_redirect(command));
            continue;
        }
        // Audit C19 follow-up: the Go oracle took `format ` anywhere in the text
        // for `format c:`. `--format x` is an ordinary option (the `format <drive>:`
        // command is still high through its own pattern).
        if command == "git branch --format x" {
            assert_eq!(classify_risk(command), "low");
            continue;
        }
        assert_eq!(
            classify_risk(command),
            case["risk"].as_str().unwrap(),
            "{command}"
        );
        assert_eq!(
            has_write_redirect(command),
            case["redirect"].as_bool().unwrap(),
            "{command}"
        );
        assert_eq!(
            is_git_branch_mutation(command),
            case["branch_mutation"].as_bool().unwrap(),
            "{command}"
        );
    }
    for case in corpus["summaries"].as_array().unwrap() {
        let actual = summarize(
            case["question"].as_str().unwrap(),
            case["context"].as_str().unwrap(),
        );
        assert_eq!(serde_json::to_value(actual).unwrap(), case["summary"]);
    }
    for case in corpus["native"].as_array().unwrap() {
        let provider = case["provider"].as_str().unwrap();
        let lines: Vec<String> = serde_json::from_value(case["lines"].clone()).unwrap();
        let actual = detect_native(provider, &lines, &[]);
        let expected = &case["expected"];
        if expected.is_null() {
            assert!(actual.is_none(), "{provider}: {lines:?}");
            continue;
        }
        let actual = actual.unwrap_or_else(|| panic!("missing {provider}: {lines:?}"));
        assert_eq!(
            actual.sig,
            expected["sig"].as_str().unwrap(),
            "{provider}: {lines:?}"
        );
        assert_eq!(actual.kind, expected["kind"].as_str().unwrap());
        assert_eq!(actual.question, expected["question"].as_str().unwrap());
        assert_eq!(actual.context, expected["context"].as_str().unwrap());
        if expected["options"].is_null() {
            assert!(actual.options.is_empty());
        } else {
            assert_eq!(
                serde_json::to_value(actual.options).unwrap(),
                expected["options"]
            );
        }
        assert_eq!(
            serde_json::to_value(actual.summary).unwrap(),
            expected["summary"],
            "{provider}: {lines:?}"
        );
    }
}

#[test]
fn one_tap_tokens_bind_identity_epoch_action_and_expire_without_consuming_on_verify() {
    use many_ai_cli::approval::token::*;
    let manager = OneTapManager::new().unwrap();
    let now = Timestamp::UNIX_EPOCH + Duration::from_secs(1_000);
    let token = manager
        .issue(
            SessionBinding {
                session: LiveSessionId(3),
                incarnation: SessionIncarnation(7),
                wrapper: WrapperConnectionId(1),
            },
            "approval1",
            "sig",
            ApprovalSourceEpoch(8),
            OneTapAction::Approve,
            now,
        )
        .unwrap();
    let claim = manager.verify(&token, now).unwrap();
    assert_eq!(claim.session(), LiveSessionId(3));
    assert_eq!(claim.incarnation(), SessionIncarnation(7));
    assert_eq!(claim.epoch(), ApprovalSourceEpoch(8));
    assert_eq!(claim.action(), OneTapAction::Approve);
    assert!(manager.verify(&token, now).is_ok());
    manager.consume(&claim, now).unwrap();
    assert_eq!(manager.consume(&claim, now), Err(TokenError::Consumed));
    assert!(matches!(
        manager.verify(&token, now + Duration::from_secs(120)),
        Err(TokenError::Expired)
    ));
    assert!(matches!(
        OneTapManager::new().unwrap().verify(&token, now),
        Err(TokenError::Invalid)
    ));
}
