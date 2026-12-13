use super::*;
use crate::hub::task_owner::HubTaskOwner;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

struct Backend {
    calls: AtomicUsize,
    fail: AtomicBool,
    gate: tokio::sync::Semaphore,
    bodies: Mutex<Vec<(axum::http::HeaderMap, Vec<u8>)>>,
}
async fn receive(
    axum::extract::State(state): axum::extract::State<Arc<Backend>>,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> axum::http::StatusCode {
    state.calls.fetch_add(1, Ordering::SeqCst);
    lock(&state.bodies).push((headers, body.to_vec()));
    let _permit = state.gate.acquire().await.unwrap();
    if state.fail.load(Ordering::SeqCst) {
        axum::http::StatusCode::BAD_GATEWAY
    } else {
        axum::http::StatusCode::NO_CONTENT
    }
}
async fn fixture(
    kind: &str,
    permits: usize,
    paths: Option<&RuntimePaths>,
) -> (
    Arc<Manager>,
    HubTaskOwner,
    Arc<Backend>,
    crate::process::Cancellation,
    tokio::task::JoinHandle<()>,
) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let state = Arc::new(Backend {
        calls: 0.into(),
        fail: false.into(),
        gate: tokio::sync::Semaphore::new(permits),
        bodies: Mutex::default(),
    });
    let app = axum::Router::new()
        .fallback(axum::routing::post(receive))
        .with_state(state.clone());
    let cancel = crate::process::Cancellation::default();
    let stopping = cancel.clone();
    let server = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move { stopping.cancelled().await })
            .await
            .unwrap();
    });
    let owner = HubTaskOwner::new(tokio::runtime::Handle::current());
    let config = NotifyConfig {
        backends: Some(vec![NotifyBackendConfig {
            r#type: kind.into(),
            url: format!("http://{address}"),
            topic: "synthetic-topic".into(),
        }]),
        events: Some(vec![" approval ".into(), "done".into()]),
        include_body: true,
    };
    let manager = match paths {
        Some(paths) => Manager::new_for_runtime(config, owner.handle(), Arc::new(|_, _| {}), paths),
        None => Manager::new(config, owner.handle(), Arc::new(|_, _| {})),
    }
    .unwrap();
    (manager, owner, state, cancel, server)
}
async fn calls(state: &Backend, count: usize) {
    tokio::time::timeout(Duration::from_secs(3), async {
        while state.calls.load(Ordering::SeqCst) < count {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}
#[tokio::test]
async fn actual_ntfy_delivery_deduplicates_pending_and_sent_and_preserves_safe_actions() {
    let (manager, owner, state, cancel, server) = fixture("ntfy", 0, None).await;
    let payload = ApprovalPayload {
        id: "same".into(),
        session_id: 4,
        title: "approval".into(),
        body: "a".repeat(198) + "ああ",
        risk: "HIGH".into(),
        approve_url: "https://synthetic.example/approve".into(),
        reject_url: "https://synthetic.example/reject".into(),
        open_url: {
            let mut url = url::Url::parse("http://synthetic.example/open").unwrap();
            url.set_username("user").unwrap();
            url.set_password(Some("password")).unwrap();
            url.to_string()
        },
    };
    assert!(manager.send_approval(payload.clone()).unwrap());
    calls(&state, 1).await;
    assert!(!manager.send_approval(payload.clone()).unwrap());
    state.gate.add_permits(1);
    owner.drain_effects().await;
    assert!(!manager.send_approval(payload).unwrap());
    {
        let bodies = lock(&state.bodies);
        assert_eq!(bodies[0].1.len(), 198);
        // The fixture's ntfy server is plain http: no one-tap Reject link, and
        // the Open URL is dropped for its userinfo, so no Actions header (U32).
        assert!(bodies[0].0.get("actions").is_none());
    }
    cancel.cancel();
    server.await.unwrap();
}
#[test]
fn audit_u32_one_tap_links_go_only_to_an_https_ntfy_server() {
    let payload = ApprovalPayload {
        id: "synthetic".into(),
        session_id: 4,
        title: "approval".into(),
        body: "npm install".into(),
        risk: "MID".into(),
        approve_url: "https://synthetic.example/approve".into(),
        reject_url: "https://synthetic.example/reject".into(),
        open_url: "https://synthetic.example/open".into(),
    };
    assert_eq!(
        approval_actions(&payload, true),
        "http, Approve, https://synthetic.example/approve, method=POST; \
         http, Reject, https://synthetic.example/reject, method=POST; \
         view, Open, https://synthetic.example/open"
    );
    assert_eq!(
        approval_actions(&payload, false),
        "view, Open, https://synthetic.example/open"
    );
    let high = ApprovalPayload {
        risk: "HIGH".into(),
        ..payload
    };
    assert_eq!(
        approval_actions(&high, true),
        "http, Reject, https://synthetic.example/reject, method=POST; \
         view, Open, https://synthetic.example/open"
    );
}
#[tokio::test]
async fn audit_u32_notifications_do_not_follow_redirects() {
    let followed = Arc::new(AtomicUsize::new(0));
    let counter = followed.clone();
    let app = axum::Router::new()
        .route(
            "/hook",
            axum::routing::post(|| async {
                (
                    axum::http::StatusCode::TEMPORARY_REDIRECT,
                    [(axum::http::header::LOCATION, "/elsewhere")],
                )
            }),
        )
        .route(
            "/elsewhere",
            axum::routing::post(move || {
                counter.fetch_add(1, Ordering::SeqCst);
                async { axum::http::StatusCode::NO_CONTENT }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let owner = HubTaskOwner::new(tokio::runtime::Handle::current());
    let manager =
        Manager::new(NotifyConfig::default(), owner.handle(), Arc::new(|_, _| {})).unwrap();
    let delivered = manager
        .send_test(
            NotifyBackendConfig {
                r#type: "webhook".into(),
                url: format!("http://{address}/hook"),
                topic: String::new(),
            },
            "title".into(),
            "body".into(),
        )
        .await;
    assert!(!delivered);
    assert_eq!(followed.load(Ordering::SeqCst), 0);
    server.abort();
}
#[tokio::test]
async fn total_failure_is_retryable_and_done_webhook_carries_kind() {
    let (manager, owner, state, cancel, server) = fixture("webhook", 1, None).await;
    state.fail.store(true, Ordering::SeqCst);
    let payload = DonePayload {
        id: "retry".into(),
        session_id: 7,
        title: "session title".into(),
        summary: "completed".into(),
        kind: "success".into(),
    };
    assert!(manager.send_done(payload.clone()).unwrap());
    owner.drain_effects().await;
    state.fail.store(false, Ordering::SeqCst);
    assert!(manager.send_done(payload.clone()).unwrap());
    owner.drain_effects().await;
    assert!(!manager.send_done(payload).unwrap());
    assert_eq!(state.calls.load(Ordering::SeqCst), 2);
    let json: serde_json::Value = serde_json::from_slice(&lock(&state.bodies)[1].1).unwrap();
    assert_eq!(
        json,
        serde_json::json!({"title":"[成功] session title","body":"completed","kind":"success"})
    );
    cancel.cancel();
    server.await.unwrap();
}
#[tokio::test]
async fn abort_releases_claim_and_effect_admission_failure_leaves_no_pending_id() {
    let (manager, owner, state, cancel, server) = fixture("webhook", 0, None).await;
    let payload = DonePayload {
        id: "cancelled".into(),
        ..Default::default()
    };
    assert!(manager.send_done(payload.clone()).unwrap());
    calls(&state, 1).await;
    owner.stop_requests();
    owner.drain_requests().await;
    owner.stop_effects().unwrap();
    owner.abort_effects().unwrap();
    owner.drain_effects().await;
    assert!(lock(&manager.state).pending.is_empty());
    assert!(manager.send_done(payload).is_err());
    assert!(lock(&manager.state).pending.is_empty());
    state.gate.add_permits(1);
    cancel.cancel();
    server.await.unwrap();
}

async fn assert_trial_delivery_denied(
    manager: &Arc<Manager>,
    owner: &HubTaskOwner,
    state: &Backend,
) {
    let before = owner.snapshot();
    assert!(matches!(
        manager.send_approval(ApprovalPayload {
            id: "trial-approval".into(),
            body: "synthetic approval".into(),
            ..Default::default()
        }),
        Ok(false)
    ));
    assert!(matches!(
        manager.send_done(DonePayload {
            id: "trial-done".into(),
            summary: "synthetic completion".into(),
            ..Default::default()
        }),
        Ok(false)
    ));
    assert!(matches!(
        manager.send_security("synthetic title".into(), "synthetic warning".into()),
        Ok(false)
    ));
    let backend = lock(&manager.config).backends.as_ref().unwrap()[0].clone();
    assert!(
        !manager
            .send_test(backend, "synthetic test".into(), "synthetic body".into())
            .await
    );
    owner.drain_effects().await;
    assert_eq!(
        owner.snapshot(),
        before,
        "trial must not acquire an effect permit"
    );
    assert!(lock(&manager.state).pending.is_empty());
    assert!(lock(&manager.state).sent.is_empty());
    assert_eq!(state.calls.load(Ordering::SeqCst), 0);
    assert!(lock(&state.bodies).is_empty());
}

#[tokio::test]
async fn trial_denies_all_backends_before_admission_and_transport_even_after_config_updates() {
    let temporary = tempfile::tempdir().unwrap();
    let trial = temporary.path().join("trial");
    std::fs::create_dir(&trial).unwrap();
    let paths = RuntimePaths::trial(&trial, 49179, &temporary.path().join("installed")).unwrap();
    for backend in ["webhook", "ntfy"] {
        // A listening synthetic receiver makes an accidental send observable;
        // success cannot be explained by an unreachable external service.
        let (manager, owner, state, cancel, server) = fixture(backend, 1, Some(&paths)).await;
        assert_trial_delivery_denied(&manager, &owner, &state).await;

        let mut enabled = lock(&manager.config).clone();
        manager.update_config(NotifyConfig::default());
        enabled.events = Some(vec!["approval".into(), "done".into()]);
        enabled.include_body = true;
        manager.update_config(enabled);
        assert_trial_delivery_denied(&manager, &owner, &state).await;

        // Trial denial precedes even a closed effect lane, rather than creating
        // a dedup claim and relying on effect admission to prevent delivery.
        owner.stop_requests();
        owner.drain_requests().await;
        owner.stop_effects().unwrap();
        assert_trial_delivery_denied(&manager, &owner, &state).await;
        cancel.cancel();
        server.await.unwrap();
    }
}

#[tokio::test]
async fn production_runtime_retains_all_notification_delivery_paths() {
    let temporary = tempfile::tempdir().unwrap();
    let paths = RuntimePaths::production(temporary.path()).unwrap();
    for backend in ["webhook", "ntfy"] {
        let (manager, owner, state, cancel, server) = fixture(backend, 1, Some(&paths)).await;
        assert!(
            manager
                .send_approval(ApprovalPayload {
                    id: "production-approval".into(),
                    ..Default::default()
                })
                .unwrap()
        );
        assert!(
            manager
                .send_done(DonePayload {
                    id: "production-done".into(),
                    ..Default::default()
                })
                .unwrap()
        );
        assert!(
            manager
                .send_security("synthetic title".into(), "synthetic warning".into())
                .unwrap()
        );
        let test_backend = lock(&manager.config).backends.as_ref().unwrap()[0].clone();
        assert!(
            manager
                .send_test(
                    test_backend,
                    "synthetic test".into(),
                    "synthetic body".into()
                )
                .await
        );
        owner.drain_effects().await;
        assert_eq!(state.calls.load(Ordering::SeqCst), 4);
        assert_eq!(owner.snapshot().effects.completed, 3);
        assert_eq!(lock(&manager.state).sent.len(), 3);
        assert!(lock(&manager.state).pending.is_empty());
        cancel.cancel();
        server.await.unwrap();
    }
}

/// Synthetic values only, built at run time so no scanner reads the test
/// source as a credential.
fn synthetic(seed: &str, len: usize) -> String {
    seed.repeat(len / seed.len() + 1)[..len].to_owned()
}

#[test]
fn audit_k16_outbound_body_hides_common_secret_forms_and_keeps_ordinary_text() {
    let mixed = synthetic("Q7w9Ze3R", 36);
    let lower = synthetic("q7w9ze3r", 36);
    let curl = "curl";
    // Forms the shared `mask_secrets` table leaves as they are.
    let hidden = [
        format!("echo npm_{mixed}"),
        format!("GH_TOKEN={lower} gh release create v1"),
        format!("GITHUB_TOKEN={lower}"),
        format!("NPM_TOKEN={lower} npm publish"),
        format!("TOKEN={lower}"),
        format!("{curl} -H 'x-api-key: {lower}' https://synthetic.example"),
        format!("{curl} -H 'Authorization: Basic {lower}'"),
        format!("{curl} -H 'Authorization: token {lower}'"),
        format!("eyJ{lower}.eyJ{lower}.{lower}"),
        format!("gh auth login --token {lower}"),
        format!("mysql --password {lower}"),
        format!("stripe sk_{}_{mixed}", "live"),
        format!(
            "https://hooks.slack.com/services/T{}/B{}/{lower}",
            "0".repeat(8),
            "1".repeat(8)
        ),
        format!("{curl} -u synthetic:{lower} https://synthetic.example"),
        format!(r#"{{"accessToken":"{lower}"}}"#),
        format!("login with {mixed}"),
    ];
    for input in &hidden {
        assert_ne!(mask_secrets(input), mask_outbound(input), "{input}");
        let masked = mask_outbound(input);
        assert!(
            !masked.contains(&lower) && !masked.contains(&mixed),
            "{masked}"
        );
        assert!(masked.contains("***"), "{masked}");
    }
    // The name, header, or URL prefix stays, so the notification still says
    // what was hidden, and the marker is not split by another rule.
    for (input, expected) in [
        (
            format!("GH_TOKEN={lower} gh release create v1"),
            "GH_TOKEN=*** gh release create v1",
        ),
        (
            format!("{curl} -H 'x-api-key: {lower}' https://synthetic.example"),
            "curl -H 'x-api-key: ***' https://synthetic.example",
        ),
        (
            format!("{curl} -H 'Authorization: Basic {lower}'"),
            "curl -H 'Authorization: ***'",
        ),
        (
            format!(
                "https://hooks.slack.com/services/T{}/B/{lower}",
                "0".repeat(8)
            ),
            "https://hooks.slack.com/services/***",
        ),
        (
            format!("https://alice:{lower}@synthetic.example/repo"),
            "https://***@synthetic.example/repo",
        ),
        (
            format!(
                "{curl} {flag}alice:{lower} https://synthetic.example",
                flag = "-u"
            ),
            "curl -ualice:*** https://synthetic.example",
        ),
        (
            format!("mysql -uroot -p{lower} appdb"),
            "mysql -uroot -p*** appdb",
        ),
        (
            format!("DB_PASS={lower} DB_PWD={lower} PWD=s3cr run"),
            "DB_PASS=*** DB_PWD=*** PWD=*** run",
        ),
        (
            format!("{curl} -H 'Cookie: sid={lower}; csrf={lower}' https://synthetic.example"),
            "curl -H 'Cookie: ***' https://synthetic.example",
        ),
    ] {
        assert_eq!(mask_outbound(&input), expected);
    }
    // Ordinary approval and completion text is sent as it is.
    let ordinary = [
        "cargo test --locked --offline --manifest-path rust/Cargo.toml -- notify::tests",
        "Edit rust/src/hub/child_token.rs:157 and web/src/app/chat-normalize.ts:52",
        "git commit -m 'fix: keep token counts' && git push -u origin develop",
        "usage: input_tokens=1200 max_tokens: 4096 commit 3f2a9c1",
        "ssh-keygen -t ed25519 -f ~/.ssh/id_ed25519 && ssh-add --key ~/.ssh/id_ed25519",
        "PWD=/tmp ssh -p 2222 host && mkdir -p dist",
        r"Read C:\work\example\docs\report_audit_app_whole-repo_2026-12-07.md",
        "audit_u32_one_tap_links_go_only_to_an_https_ntfy_server TestApprovalSuppressionStateIsSingleSource",
    ];
    for input in ordinary {
        assert_eq!(mask_outbound(input), input);
    }
    // For these inputs masking again changes nothing. Not every input: the
    // `***` one pass writes can make what is left long enough for the shared
    // table's six-character minimum, which a second pass then hides. A body
    // is masked once, so that only hides a little more of what stays.
    for input in hidden.iter().map(String::as_str).chain(ordinary) {
        let once = mask_outbound(input);
        assert_eq!(mask_outbound(&once), once, "{input}");
    }
}

#[tokio::test]
async fn audit_k16_ntfy_and_webhook_bodies_do_not_carry_common_secret_forms() {
    let secret = synthetic("q7w9ze3r", 32);
    let curl = "curl";
    for backend in ["ntfy", "webhook"] {
        let (manager, owner, state, cancel, server) = fixture(backend, 2, None).await;
        assert!(
            manager
                .send_approval(ApprovalPayload {
                    id: format!("k16-approval-{backend}"),
                    session_id: 3,
                    title: "approval".into(),
                    body: format!(
                        "{curl} -H 'x-api-key: {secret}' -H 'Authorization: Basic {secret}' https://synthetic.example"
                    ),
                    ..Default::default()
                })
                .unwrap()
        );
        assert!(
            manager
                .send_done(DonePayload {
                    id: format!("k16-done-{backend}"),
                    session_id: 3,
                    title: "done".into(),
                    summary: format!("Published with NPM_TOKEN={secret} and --token {secret}"),
                    kind: "success".into(),
                })
                .unwrap()
        );
        owner.drain_effects().await;
        {
            let bodies = lock(&state.bodies);
            assert_eq!(bodies.len(), 2, "{backend}");
            for (_, body) in bodies.iter() {
                let text = String::from_utf8_lossy(body);
                assert!(!text.contains(&secret), "{backend}: {text}");
                assert!(text.contains("***"), "{backend}: {text}");
            }
        }
        cancel.cancel();
        server.await.unwrap();
    }
}

#[test]
fn labels_actions_utf8_and_random_topics_follow_source_contract() {
    assert_eq!(kind_label(" needs_action "), "要判断");
    assert_eq!(kind_label("other"), "完了");
    assert_eq!(truncate("あいう", 5), "あ");
    assert!(!safe_action("https://synthetic.example/a#fragment"));
    assert!(safe_action("https://synthetic.example/a#"));
    assert!(!safe_action("https://@synthetic.example/a"));
    assert!(!safe_action("file:///a"));
    let topic = random_topic().unwrap();
    assert_eq!(topic.len(), 33);
    assert!(topic.starts_with("anyaicli-"));
    assert!(
        topic[9..]
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    );
}

#[test]
fn audit_c23b_outbound_mask_closes_the_five_known_gaps() {
    let pw = synthetic("q7w9ze3r", 14);
    let sentence = "my secret pass";
    for input in [
        // A name that goes on after the secret word.
        format!("DB_PASS_PROD={pw} run"),
        format!("API_KEY_ID: {pw}"),
        // `-p <password>` with a space, in a command that takes it that way.
        format!("sshpass -p {pw} ssh host"),
        format!("mysql -u root -p {pw} appdb"),
        format!("mysql -u root -p '{pw} {pw}' appdb"),
        // A quoted value that holds spaces.
        format!(r#"DB_PASS="{sentence} {pw}" run"#),
        format!(r#"run --password "{sentence} {pw}""#),
        // On a later line, where `^` does not match without multi-line mode.
        format!("first line\n--password \"{sentence} {pw}\"\nsshpass -p {pw}"),
        format!(r#"{{"password": "{sentence} {pw}"}}"#),
        format!("DB_PASS='{sentence} {pw}'"),
        // A user name that holds `@`.
        format!("https://user@corp:{pw}@example.com/repo"),
        // A private key without its END line.
        format!("-----{} RSA PRIVATE KEY-----\nMIIEow{pw}\nabc{pw}", "BEGIN"),
    ] {
        let masked = mask_outbound(&input);
        assert!(!masked.contains(&pw), "{masked}");
        assert!(!masked.contains(sentence), "{masked}");
        assert!(masked.contains("***"), "{masked}");
        // A second pass may rewrite the marker (the shared table drops the
        // quotes of `"name": "***"`), but never shows the value again.
        let again = mask_outbound(&masked);
        assert!(!again.contains(&pw) && !again.contains(sentence), "{again}");
    }
    assert_eq!(
        mask_outbound(&format!("https://user@corp:{pw}@example.com/repo")),
        "https://***@example.com/repo"
    );
    // Ordinary uses of `-p` and of words that merely contain a secret word stay.
    for input in [
        "mkdir -p dist/out && cp -p a b",
        "mysql -h db -P 3306 -p 3306",
        "ssh -p 2222 host",
        "git push -u origin -p",
        "see https://example.com/a@b and docs at https://example.com/x",
        "monkeys: 3 tokens used; keyboard layout",
    ] {
        assert_eq!(mask_outbound(input), input);
    }
}

#[test]
fn audit_c23b_mask_stays_linear_on_long_input() {
    // About 256 KiB of ` -p a`, on one line and then on a line after a command.
    for input in [
        " -p a".repeat(52_000),
        format!("sshpass{}", " -p a".repeat(52_000)),
        format!("x\n{}", " -p a".repeat(52_000)),
    ] {
        let started = std::time::Instant::now();
        let _ = mask_outbound(&input);
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "{:?}",
            started.elapsed()
        );
    }
}

#[test]
fn audit_c8_quoted_and_bracketed_dash_p_and_split_lines_are_hidden() {
    let pw = "S3cr3t!xq7w9";
    for input in [
        format!(r#"mysql -uroot -p"{pw}" db"#),
        format!("mysql -uroot -p'{pw}' db"),
        format!(r#"["mysql","-p{pw}"]"#),
        format!(r#"["-p{pw}", "x"]"#),
        format!("api_key:\n  {pw}"),
        format!("token:\r\n  {pw}"),
        format!("x-api-key:\n {pw}"),
        format!("run --token\n{pw}"),
        format!("Authorization:\n  Bearer {pw}"),
        format!("DB_PASS=\n\"{pw} z\""),
    ] {
        let masked = mask_outbound(&input);
        assert!(!masked.contains(pw), "{input:?} -> {masked:?}");
    }
    for input in ["mysql -P 3306 -p'3306'", "tool -p\"8080\" x", "a\nb: c\nd"] {
        assert_eq!(mask_outbound(input), input);
    }
}

#[tokio::test]
async fn audit_c23b_titles_are_masked_even_without_the_body() {
    let secret = synthetic("q7w9ze3r", 32);
    for backend in ["ntfy", "webhook"] {
        let (manager, owner, state, cancel, server) = fixture(backend, 2, None).await;
        manager
            .send_approval(ApprovalPayload {
                id: format!("c23b-approval-{backend}"),
                session_id: 3,
                title: format!("claude #3 [GH_TOKEN={secret}]"),
                body: "x".into(),
                ..Default::default()
            })
            .unwrap();
        manager
            .send_done(DonePayload {
                id: format!("c23b-done-{backend}"),
                session_id: 3,
                title: format!("label DB_PASS_PROD={secret}"),
                summary: "ok".into(),
                kind: "success".into(),
            })
            .unwrap();
        owner.drain_effects().await;
        {
            let bodies = lock(&state.bodies);
            assert_eq!(bodies.len(), 2, "{backend}");
            for (headers, body) in bodies.iter() {
                let text = String::from_utf8_lossy(body);
                let title = headers
                    .get("Title")
                    .map(|v| v.to_str().unwrap_or_default().to_owned())
                    .unwrap_or_default();
                assert!(!text.contains(&secret), "{backend}: {text}");
                assert!(!title.contains(&secret), "{backend}: {title}");
            }
        }
        cancel.cancel();
        server.await.unwrap();
    }
}
