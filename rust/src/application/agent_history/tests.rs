use super::*;
use crate::{
    application::host_actions::PickerKind,
    proto::{self, core::*, time::Timestamp},
    terminal::{
        events::CoreEventBus,
        journal::{JournalOptions, SessionJournal},
        session::EngineOptions,
    },
};
use serde::Deserialize;
use std::{io, sync::Mutex, time::Duration};
struct UnusedIo;
impl WrapperTransport for UnusedIo {
    fn send<'a>(
        &'a self,
        _: SessionBinding,
        _: proto::Message,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async { panic!("history read must not send wrapper input") })
    }
}
impl CoreEffectSink for UnusedIo {
    fn apply<'a>(&'a self, _: CoreEffects) -> CoreFuture<'a, Result<(), CoreEffectFailure>> {
        Box::pin(async { panic!("history read must not publish effects") })
    }
}
impl WrappedSessionSpawner for UnusedIo {
    fn spawn_and_wait<'a>(
        &'a self,
        _: WrappedSpawnSpec,
        _: Duration,
        _: &'a HttpWaitCancellation,
    ) -> CoreFuture<'a, SpawnWaitOutcome> {
        Box::pin(async { panic!("history read must not start providers") })
    }
}
struct Dispatch {
    calls: Mutex<Vec<PathBuf>>,
}
impl HostDispatch for Dispatch {
    fn pick<'a>(&'a self, _: PickerKind) -> CoreFuture<'a, io::Result<String>> {
        Box::pin(async { panic!("unexpected picker") })
    }
    fn open(&self, kind: OpenKind, path: &Path, app: &str) -> io::Result<()> {
        assert_eq!(kind, OpenKind::Directory);
        assert!(app.is_empty());
        self.calls.lock().unwrap().push(path.into());
        Ok(())
    }
}
struct Fixture {
    paths: RuntimePaths,
    core: Arc<SessionEngine>,
    owner: Arc<AgentHistory>,
    dispatch: Arc<Dispatch>,
    // Last: fields drop in this order, and on Windows the folder cannot be
    // removed while a field above still holds a file inside it.
    _root: tempfile::TempDir,
}
fn fixture() -> Fixture {
    fixture_with(|_| EngineOptions::default())
}
fn fixture_with(options: impl FnOnce(&RuntimePaths) -> EngineOptions) -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let runtime = root.path().join("trial");
    std::fs::create_dir(&runtime).unwrap();
    let paths = RuntimePaths::trial(&runtime, 49331, &root.path().join("installed")).unwrap();
    let core = Arc::new(SessionEngine::new(
        options(&paths),
        Arc::new(SessionJournal::new(
            paths.clone(),
            None,
            JournalOptions::default(),
        )),
        Arc::new(UnusedIo),
        Arc::new(UnusedIo),
        Arc::new(UnusedIo),
        CoreEventBus::new(64).unwrap(),
    ));
    let dispatch = Arc::new(Dispatch {
        calls: Mutex::new(vec![]),
    });
    let owner = AgentHistory::new(
        core.clone(),
        paths.clone(),
        paths.root().join("actor"),
        dispatch.clone(),
        Arc::new(|_| panic!("unexpected read warning")),
    );
    Fixture {
        _root: root,
        paths,
        core,
        owner,
        dispatch,
    }
}
fn now() -> Timestamp {
    Timestamp::from_unix(1791158400, 0).unwrap()
}
async fn register(f: &Fixture, provider: &str, pid: i64, agent_id: &str) -> SessionBinding {
    register_with(f, provider, pid, agent_id, "").await
}
async fn register_with(
    f: &Fixture,
    provider: &str,
    pid: i64,
    agent_id: &str,
    subscription_id: &str,
) -> SessionBinding {
    f.core
        .register(
            RegisterRequest {
                message: proto::Message {
                    provider: provider.into(),
                    pid,
                    cwd: f
                        ._root
                        .path()
                        .join("trial")
                        .join("workspace")
                        .to_string_lossy()
                        .into_owned(),
                    home_dir: f.paths.root().join("actor").to_string_lossy().into_owned(),
                    agent_session_id: agent_id.into(),
                    subscription_id: subscription_id.into(),
                    cols: 100,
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
fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}
const UUID: &str = "11111111-1111-4111-8111-111111111111";
/// The folder named after the working directory as registered.
fn claude_dir(root: &Path, cwd: &str) -> std::path::PathBuf {
    discovery::claude_dirs(root, cwd).pop().unwrap()
}
#[tokio::test]
async fn actual_session_chat_keeps_source_validation_order_and_never_reads_unsupported_provider() {
    let f = fixture();
    let unsupported = register(&f, "copilot", 1301, "").await;
    let response = f
        .owner
        .chat(unsupported.session, "bad", "bad", "bad")
        .unwrap();
    assert_eq!(response["available"], false);
    let claude = register(&f, "claude", 1302, UUID).await;
    assert_eq!(
        f.owner
            .chat(claude.session, "bad", "bad", "")
            .err()
            .unwrap()
            .detail,
        "invalid limit"
    );
    assert_eq!(
        f.owner
            .chat(claude.session, "1", "-2", "")
            .err()
            .unwrap()
            .detail,
        "invalid cursor"
    );
    assert_eq!(
        f.owner.chat(claude.session, "1", "", "").unwrap()["total_known"],
        true
    );
    let identity = f.core.details(claude.session).unwrap().transcript;
    let path = claude_dir(
        &Path::new(&identity.home_dir).join(".claude"),
        &identity.cwd,
    )
    .join(format!("{UUID}.jsonl"));
    let first = "{\"type\":\"user\",\"message\":{\"content\":\"first\"}}\n";
    let second = "{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"last ANTHROPIC_API_KEY=synthetic_secret\"}]}}\n";
    write(&path, &(first.to_owned() + second));
    let page = f.owner.chat(claude.session, "1", "", "bad").err().unwrap();
    assert_eq!(page.detail, "invalid cursor");
    let page = f.owner.chat(claude.session, "1", "-1", "bad").unwrap();
    assert_eq!(page["total"], -1);
    assert_eq!(page["total_known"], false);
    assert_eq!(page["messages"].as_array().unwrap().len(), 1);
    assert!(!page.to_string().contains("synthetic_secret"));
    let cursor = page["next_cursor"].as_u64().unwrap();
    assert_eq!(cursor, first.len() as u64);
    let older = f
        .owner
        .chat(claude.session, "1", &cursor.to_string(), "")
        .unwrap();
    assert_eq!(older["messages"][0]["text"], "first");
    assert_eq!(older["next_cursor"], 0);
    assert!(f.dispatch.calls.lock().unwrap().is_empty());
}
#[tokio::test]
async fn claude_resume_moves_the_log_from_the_missing_launch_id_to_the_resumed_conversation() {
    let f = fixture();
    let claude = register(&f, "claude", 1303, UUID).await;
    let identity = f.core.details(claude.session).unwrap().transcript;
    let dir = claude_dir(
        &Path::new(&identity.home_dir).join(".claude"),
        &identity.cwd,
    );
    let resumed = dir.join("22222222-2222-4222-8222-222222222222.jsonl");
    write(&resumed, "{}\n");
    // /resume as the first action: the launch-time file never existed.
    let before = f.owner.location(claude.session);
    assert!(!before.available);
    assert_eq!(before.reason, "Claude Code transcript file not found yet");
    f.core
        .follow_claude_transcript(claude, &resumed.to_string_lossy())
        .unwrap();
    let after = f.owner.location(claude.session);
    assert!(after.available);
    assert_eq!(PathBuf::from(after.path), resumed);
    // The launch-time file appearing later (/clear back, or a late write) is not preferred.
    write(&dir.join(format!("{UUID}.jsonl")), "{}\n");
    assert_eq!(
        PathBuf::from(f.owner.location(claude.session).path),
        resumed
    );
}
#[test]
fn claude_conversation_id_requires_this_identitys_project_directory_and_a_uuid_stem() {
    let (root, cwd) = if cfg!(windows) {
        (r"C:\cfg", r"C:\work\app")
    } else {
        ("/cfg", "/work/app")
    };
    let identity = TranscriptSessionIdentity {
        provider: "claude".into(),
        cwd: cwd.into(),
        claude_dir: root.into(),
        ..Default::default()
    };
    let dir = claude_dir(Path::new(root), cwd);
    let good = dir.join(format!("{UUID}.jsonl"));
    let id = |raw: &str| discovery::claude_conversation_id(&identity, raw);
    assert_eq!(id(&good.to_string_lossy()).as_deref(), Some(UUID));
    assert_eq!(
        id(&format!("  {}\n", good.display())).as_deref(),
        Some(UUID)
    );
    for bad in [
        dir.with_file_name("other").join(format!("{UUID}.jsonl")),
        dir.join("sub").join(format!("{UUID}.jsonl")),
        dir.join("..").join("other").join(format!("{UUID}.jsonl")),
        dir.join("not-a-uuid.jsonl"),
        dir.join(format!("{UUID}.json")),
        PathBuf::from(format!("projects/x/{UUID}.jsonl")),
        PathBuf::new(),
    ] {
        assert_eq!(id(&bad.to_string_lossy()), None, "{bad:?}");
    }
    let other_provider = TranscriptSessionIdentity {
        provider: "codex".into(),
        ..identity
    };
    assert_eq!(
        discovery::claude_conversation_id(&other_provider, &good.to_string_lossy()),
        None
    );
}
#[tokio::test]
async fn exact_codex_path_precedes_ambiguous_start_lookup_and_trial_open_never_dispatches() {
    let f = fixture();
    let binding = register(&f, "codex", 1303, "").await;
    let path = f.paths.root().join("exact-rollout.jsonl");
    write(
        &path,
        "{\"type\":\"event_msg\",\"payload\":{\"type\":\"user_message\",\"message\":\"selected thread\"}}\n",
    );
    f.core
        .apply_observation(
            binding,
            SessionObservation::Transcript {
                path: path.clone(),
                agent_session_id: "thread".into(),
                safe_offset: 0,
                grew_at: String::new(),
            },
            now(),
        )
        .unwrap();
    assert_eq!(PathBuf::from(f.owner.location(binding.session).path), path);
    assert_eq!(
        f.owner
            .open_log(binding.session, &Cancellation::default())
            .err()
            .unwrap()
            .code,
        "open_failed"
    );
    assert!(f.dispatch.calls.lock().unwrap().is_empty());
    let http = crate::hub::agent_history_routes::AgentHistoryHttp::new(f.owner.clone());
    let response = http.handle_authenticated(
        &crate::hub::http::Request {
            method: "POST".into(),
            path: "/api/agent-log/open".into(),
            query: "session_id=bad".into(),
            remote_addr: "192.0.2.1:9".into(),
            ..Default::default()
        },
        &Cancellation::default(),
    );
    assert_eq!(response.status, 403);
}
#[test]
fn metadata_nearest_ignores_bad_candidates_and_refuses_claude_tie_codex_subsecond_ambiguity() {
    let f = fixture();
    let mut identity = TranscriptSessionIdentity {
        provider: "claude".into(),
        cwd: "synthetic/workspace".into(),
        home_dir: f.paths.root().join("actor").to_string_lossy().into_owned(),
        started_at: "2026-10-05T00:00:00Z".into(),
        ..Default::default()
    };
    let dir = claude_dir(
        &Path::new(&identity.home_dir).join(".claude"),
        &identity.cwd,
    );
    write(&dir.join("00-bad.jsonl"), "invalid\n");
    write(
        &dir.join("a.jsonl"),
        r#"{"cwd":"synthetic/workspace","timestamp":"2026-10-05T00:00:01Z"}"#,
    );
    assert!(discovery::structured_path(&f.paths, &identity).is_some());
    write(
        &dir.join("b.jsonl"),
        r#"{"cwd":"synthetic/workspace","timestamp":"2026-10-05T00:00:01Z"}"#,
    );
    assert!(discovery::structured_path(&f.paths, &identity).is_none());
    identity.provider = "codex".into();
    let date = crate::proto::time::utc(now())
        .unwrap()
        .with_timezone(&chrono::Local);
    use chrono::Datelike;
    let dir = Path::new(&identity.home_dir)
        .join(".codex/sessions")
        .join(format!(
            "{:04}/{:02}/{:02}",
            date.year(),
            date.month(),
            date.day()
        ));
    for (name, stamp) in [
        ("a", "2026-10-05T00:00:00.100Z"),
        ("b", "2026-10-05T00:00:00.500Z"),
    ] {
        write(
            &dir.join(format!("{name}.jsonl")),
            &format!(
                "{{\"type\":\"session_meta\",\"payload\":{{\"cwd\":\"synthetic/workspace\",\"timestamp\":\"{stamp}\"}}}}\n"
            ),
        );
    }
    assert!(discovery::structured_path(&f.paths, &identity).is_none());
}
#[tokio::test]
async fn codex_chat_waits_for_own_rollout_when_other_threads_share_the_workspace() {
    let f = fixture();
    let binding = register(&f, "codex", 1304, "").await;
    let identity = f.owner.identity(binding.session).unwrap();
    let date = crate::proto::time::utc(now())
        .unwrap()
        .with_timezone(&chrono::Local);
    let dir = Path::new(&identity.home_dir)
        .join(".codex/sessions")
        .join(date.format("%Y/%m/%d").to_string());
    let rollout = |name: &str, stamp: &str, source: &str, parent: &str| {
        let meta = json!({"type":"session_meta","payload":{
            "cwd":identity.cwd,"timestamp":stamp,"thread_source":source,"parent_thread_id":parent
        }});
        let message = json!({"timestamp":stamp,"type":"event_msg","payload":{
            "type":"user_message","message":name
        }});
        write(
            &dir.join(format!("{name}.jsonl")),
            &format!("{meta}\n{message}\n"),
        );
    };
    rollout("previous", "2026-10-04T23:57:00Z", "user", "");
    rollout("child", "2026-10-05T00:00:00Z", "subagent", "");
    rollout("fork", "2026-10-05T00:00:01Z", "", "previous");
    let chat = || f.owner.chat(binding.session, "", "", "").unwrap();
    assert_eq!(chat()["messages"], json!([]));
    rollout("current", "2026-10-05T00:00:02Z", "user", "");
    let page = chat();
    assert_eq!(page["messages"].as_array().unwrap().len(), 1);
    assert_eq!(page["messages"][0]["text"], "current");
}
#[derive(Deserialize)]
struct OracleCase {
    name: String,
    body: String,
}
#[derive(Deserialize)]
struct OracleGolden {
    name: String,
    messages: Option<Vec<Value>>,
    error: bool,
}
#[test]
fn pinned_go_grok_history_content_and_scanner_oracle() {
    let cases: Vec<OracleCase> = serde_json::from_str(include_str!("cases.json")).unwrap();
    let golden: Vec<OracleGolden> = serde_json::from_str(include_str!("golden.json")).unwrap();
    assert_eq!(cases.len(), golden.len());
    for (case, golden) in cases.into_iter().zip(golden) {
        assert_eq!(case.name, golden.name);
        let f = fixture();
        let path = f.paths.root().join("grok.jsonl");
        write(&path, &case.body);
        let mut messages = vec![];
        let result = grok::scan(&f.paths, &path, |m| messages.push(m));
        assert_eq!(result.is_err(), golden.error, "{}", case.name);
        if result.is_ok() {
            assert_eq!(
                serde_json::to_value(messages).unwrap(),
                json!(golden.messages.unwrap_or_default()),
                "{}",
                case.name
            );
        }
    }
}
#[test]
fn grok_stream_page_counts_all_source_messages_and_retains_requested_window() {
    let f = fixture();
    let path = f.paths.root().join("grok.jsonl");
    let body = (0..310)
        .map(|i| format!("{{\"type\":\"assistant\",\"content\":\"message{i}\"}}\n"))
        .collect::<String>();
    write(&path, &body);
    let (total, start, messages) = grok::page(&f.paths, &path, None, 50).unwrap();
    assert_eq!((total, start, messages.len()), (310, 260, 50));
    assert_eq!(messages[0].text, "message260");
    let (total, start, messages) = grok::page(&f.paths, &path, Some(9), 3).unwrap();
    assert_eq!((total, start, messages.len()), (310, 9, 3));
    assert_eq!(messages[2].text, "message11");
}

#[test]
fn provider_location_resolves_metadata_only_copilot_cursor_command_and_shared_opencode_store() {
    let f = fixture();
    let home = f.paths.root().join("actor");
    let mut identity = TranscriptSessionIdentity {
        cwd: "synthetic/workspace".into(),
        home_dir: home.to_string_lossy().into_owned(),
        started_at: "2026-10-05T00:00:00Z".into(),
        ..Default::default()
    };
    identity.provider = "copilot".into();
    let path = home.join(".copilot/session-state/one");
    write(
        &path.join("workspace.yaml"),
        "cwd: synthetic/workspace\ncreated_at: '2026-10-05T00:00:01Z'\n",
    );
    let location = discovery::location(&f.paths, &identity);
    assert!(location.available);
    assert_eq!(PathBuf::from(location.path), path);
    identity.provider = "cursor-agent".into();
    let path = home.join(".cursor/chats/hash/one");
    write(
        &path.join("meta.json"),
        r#"{"cwd":"synthetic/workspace","createdAtMs":1791158401000}"#,
    );
    let location = discovery::location(&f.paths, &identity);
    assert!(location.available);
    assert_eq!(PathBuf::from(location.path), path);
    identity.provider = "command-code".into();
    let path =
        discovery::command_dir(&identity.home_dir, &identity.cwd).join(format!("{UUID}.jsonl"));
    write(
        &path,
        r#"{"type":"session","id":"one","cwd":"synthetic/workspace","timestamp":"2026-10-05T00:00:01Z"}"#,
    );
    assert_eq!(
        PathBuf::from(discovery::location(&f.paths, &identity).path),
        path
    );
    identity.provider = "opencode".into();
    let path = home.join(".local/share/opencode/opencode.db");
    write(&path, "BODY_MUST_NOT_BE_READ_OR_RETURNED");
    let location = discovery::location(&f.paths, &identity);
    assert!(location.available);
    assert_eq!(PathBuf::from(&location.path), path);
    assert!(
        !serde_json::to_string(&location)
            .unwrap()
            .contains("BODY_MUST")
    );
}
fn grok_paths(f: &Fixture) -> (TranscriptSessionIdentity, PathBuf, PathBuf) {
    let root = f.paths.root().join("grok-profile");
    let identity = TranscriptSessionIdentity {
        provider: "grok".into(),
        cwd: "synthetic/workspace".into(),
        grok_home: root.to_string_lossy().into_owned(),
        started_at: "2026-10-05T00:00:00Z".into(),
        ..Default::default()
    };
    let cwd = root.join("sessions/synthetic%2Fworkspace");
    (identity, root, cwd)
}
#[test]
fn grok_discovery_prefers_nonempty_candidate_without_falling_back_to_other_profile() {
    let f = fixture();
    let (mut identity, root, cwd) = grok_paths(&f);
    write(
        &root.join("active_sessions.json"),
        r#"[{"session_id":"stub","cwd":"synthetic/workspace","opened_at":"2026-10-05T00:00:00Z"},{"session_id":"body","cwd":"synthetic/workspace","opened_at":"2026-10-05T00:00:02Z"}]"#,
    );
    write(&cwd.join("stub/chat_history.jsonl"), "");
    let body = cwd.join("body/chat_history.jsonl");
    write(&body, "{\"type\":\"assistant\",\"content\":\"safe\"}\n");
    assert_eq!(resolve_grok(&f.paths, &identity), Some(body));
    identity.grok_home = f
        .paths
        .root()
        .join("missing-profile")
        .to_string_lossy()
        .into_owned();
    assert!(resolve_grok(&f.paths, &identity).is_none());
}
#[tokio::test]
async fn grok_history_preserves_missing_file_before_pagination_error_and_user_filter() {
    let f = fixture();
    let binding = register(&f, "grok", 1304, "").await;
    assert_eq!(
        f.owner
            .grok_history(binding.session, "bad", "bad")
            .err()
            .unwrap()
            .detail,
        "grok chat history not found"
    );
    let identity = f.core.details(binding.session).unwrap().transcript;
    let root = Path::new(&identity.home_dir).join(".grok");
    let cwd = crate::application::mobile_connect::query_escape(&identity.cwd).replace('+', "%20");
    let path = root
        .join("sessions")
        .join(cwd)
        .join("active/chat_history.jsonl");
    write(
        &root.join("active_sessions.json"),
        &format!(
            "[{{\"session_id\":\"active\",\"cwd\":{},\"opened_at\":\"2026-10-05T00:00:00Z\"}}]",
            serde_json::to_string(&identity.cwd).unwrap()
        ),
    );
    write(
        &path,
        "{\"type\":\"user\",\"content\":\"<user_info>PRIVATE</user_info><user_query>visible</user_query>\"}\n{\"type\":\"reasoning\",\"content\":\"PRIVATE\"}\n{\"type\":\"assistant\",\"content\":\"answer\"}\n",
    );
    assert_eq!(
        f.owner
            .grok_history(binding.session, "bad", "bad")
            .err()
            .unwrap()
            .detail,
        "invalid limit"
    );
    let response = f.owner.grok_history(binding.session, "1", "-5").unwrap();
    assert_eq!(response["total"], 2);
    assert_eq!(response["offset"], 1);
    assert_eq!(response["messages"][0]["text"], "answer");
    assert!(!response.to_string().contains("PRIVATE"));
}
fn same_location(a: &discovery::Location, b: &discovery::Location) -> bool {
    a.available == b.available && a.path == b.path && a.label == b.label && a.reason == b.reason
}
#[test]
fn declared_command_code_and_opencode_lookups_equal_the_hand_written_ones() {
    let f = fixture();
    let home = f.paths.root().join("actor");
    let base = TranscriptSessionIdentity {
        provider: "command-code".into(),
        cwd: "synthetic/workspace".into(),
        home_dir: home.to_string_lossy().into_owned(),
        started_at: "2026-10-05T00:00:00Z".into(),
        ..Default::default()
    };
    let check = |identity: &TranscriptSessionIdentity| {
        assert_eq!(
            discovery::structured_path(&f.paths, identity),
            discovery::legacy::command_structured_path(&f.paths, identity)
        );
        assert!(same_location(
            &discovery::location(&f.paths, identity),
            &discovery::legacy::command_location(&f.paths, identity)
        ));
    };
    // Nothing on disk yet, then missing inputs.
    check(&base);
    for broken in [
        TranscriptSessionIdentity {
            home_dir: String::new(),
            ..base.clone()
        },
        TranscriptSessionIdentity {
            cwd: String::new(),
            ..base.clone()
        },
        TranscriptSessionIdentity {
            started_at: "bad".into(),
            ..base.clone()
        },
    ] {
        check(&broken);
    }
    // The project folder exists but holds nothing usable.
    let dir = discovery::command_dir(&base.home_dir, &base.cwd);
    write(&dir.join("not-a-session.jsonl"), "invalid\n");
    write(&dir.join("other.txt"), "x");
    check(&base);
    // One matching file by time, a wrong type, a wrong folder, too far in time.
    write(
        &dir.join("a.jsonl"),
        r#"{"type":"session","id":"one","cwd":"synthetic/workspace","timestamp":"2026-10-05T00:00:01Z"}"#,
    );
    write(
        &dir.join("b.jsonl"),
        r#"{"type":"message","cwd":"synthetic/workspace","timestamp":"2026-10-05T00:00:00Z"}"#,
    );
    write(
        &dir.join("c.jsonl"),
        r#"{"type":"session","cwd":"synthetic/elsewhere","timestamp":"2026-10-05T00:00:00Z"}"#,
    );
    write(
        &dir.join("d.jsonl"),
        r#"{"type":"session","cwd":"synthetic/workspace","timestamp":"2026-10-05T01:00:00Z"}"#,
    );
    check(&base);
    assert!(discovery::structured_path(&f.paths, &base).is_some());
    // A second candidate within a second makes it ambiguous.
    write(
        &dir.join("e.jsonl"),
        r#"{"type":"session","cwd":"synthetic/workspace","timestamp":"2026-10-04T23:59:59.500Z"}"#,
    );
    check(&base);
    assert!(discovery::structured_path(&f.paths, &base).is_none());
    // The exact id wins, only when it is a UUID.
    write(&dir.join(format!("{UUID}.jsonl")), "{}");
    let exact = TranscriptSessionIdentity {
        agent_session_id: UUID.into(),
        ..base.clone()
    };
    check(&exact);
    assert_eq!(
        discovery::structured_path(&f.paths, &exact),
        Some(dir.join(format!("{UUID}.jsonl")))
    );
    write(&dir.join("not-uuid.jsonl"), "{}");
    check(&TranscriptSessionIdentity {
        agent_session_id: "not-uuid".into(),
        ..base.clone()
    });

    let op = TranscriptSessionIdentity {
        provider: "opencode".into(),
        ..base.clone()
    };
    // The hand-written lookup knew only the default folder: no profile and no
    // XDG_DATA_HOME, whatever the machine running the test has set.
    let declared_op = declared::declaration("opencode").unwrap();
    let check_op = |identity: &TranscriptSessionIdentity| {
        assert!(same_location(
            &declared::location_with(&f.paths, identity, &declared_op, &|_| None),
            &discovery::legacy::opencode_location(&f.paths, identity)
        ));
    };
    check_op(&op);
    check_op(&TranscriptSessionIdentity {
        home_dir: String::new(),
        ..op.clone()
    });
    write(&home.join(".local/share/opencode/opencode.db"), "x");
    check_op(&op);
    assert!(discovery::structured_path(&f.paths, &op).is_none());
}

fn opencode_identity(home: &Path) -> TranscriptSessionIdentity {
    TranscriptSessionIdentity {
        provider: "opencode".into(),
        cwd: "synthetic/workspace".into(),
        home_dir: home.to_string_lossy().into_owned(),
        started_at: "2026-10-05T00:00:00Z".into(),
        ..Default::default()
    }
}
/// The start of `opencode_identity` in Unix milliseconds.
fn opencode_start() -> i64 {
    crate::proto::time::parse_rfc3339("2026-10-05T00:00:00Z")
        .unwrap()
        .unix_seconds()
        * 1000
}
/// A synthetic OpenCode store with the v1 tables, the v2 tables, or both (a
/// store v2 migrated in place), holding only the columns the reader uses.
fn opencode_store(path: &Path, v1: bool, v2: bool) -> rusqlite::Connection {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let c = rusqlite::Connection::open(path).unwrap();
    if v1 {
        c.execute_batch(
            "CREATE TABLE session (id TEXT PRIMARY KEY, parent_id TEXT, directory TEXT NOT NULL, \
             title TEXT, time_created INTEGER NOT NULL);\
             CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT NOT NULL, \
             time_created INTEGER NOT NULL, data TEXT NOT NULL);\
             CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT NOT NULL, \
             session_id TEXT NOT NULL, time_created INTEGER NOT NULL, data TEXT NOT NULL);",
        )
        .unwrap();
    }
    if v2 {
        c.execute_batch(
            "CREATE TABLE session_v2 (id TEXT PRIMARY KEY, parent_id TEXT, \
             fork_session_id TEXT, directory TEXT NOT NULL, title TEXT, \
             time_created INTEGER NOT NULL);\
             CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT NOT NULL, \
             type TEXT NOT NULL, seq INTEGER NOT NULL, time_created INTEGER NOT NULL, \
             data TEXT NOT NULL);\
             CREATE TABLE session_part (message_id TEXT NOT NULL, session_id TEXT NOT NULL, \
             ordinal INTEGER NOT NULL, type TEXT NOT NULL, call_id TEXT, \
             time_created INTEGER NOT NULL, data TEXT NOT NULL);",
        )
        .unwrap();
    }
    c
}
fn v2_session(c: &rusqlite::Connection, id: &str, parent: Option<&str>, dir: &str, at: i64) {
    c.execute(
        "INSERT INTO session_v2(id, parent_id, directory, title, time_created) VALUES(?1,?2,?3,'t',?4)",
        rusqlite::params![id, parent, dir, at],
    )
    .unwrap();
}
fn v2_message(
    c: &rusqlite::Connection,
    id: &str,
    session: &str,
    kind: &str,
    seq: i64,
    at: i64,
    data: &str,
) {
    c.execute(
        "INSERT INTO session_message(id, session_id, type, seq, time_created, data) VALUES(?1,?2,?3,?4,?5,?6)",
        rusqlite::params![id, session, kind, seq, at, data],
    )
    .unwrap();
}
fn v2_part(
    c: &rusqlite::Connection,
    message: &str,
    session: &str,
    ordinal: i64,
    kind: &str,
    data: &str,
) {
    c.execute(
        "INSERT INTO session_part(message_id, session_id, ordinal, type, time_created, data) VALUES(?1,?2,?3,?4,0,?5)",
        rusqlite::params![message, session, ordinal, kind, data],
    )
    .unwrap();
}
fn v1_conversation(
    c: &rusqlite::Connection,
    session: &str,
    dir: &str,
    at: i64,
    prompt: &str,
    answer: &str,
) {
    c.execute(
        "INSERT INTO session(id, parent_id, directory, title, time_created) VALUES(?1,NULL,?2,'t',?3)",
        rusqlite::params![session, dir, at],
    )
    .unwrap();
    for (id, role, offset) in [
        ("msg_a", "user", 0),
        ("msg_b", "assistant", 1_000),
        ("msg_s", "system", 2_000),
    ] {
        let id = format!("{id}_{session}");
        c.execute(
            "INSERT INTO message(id, session_id, time_created, data) VALUES(?1,?2,?3,?4)",
            rusqlite::params![
                id,
                session,
                at + offset,
                format!(
                    r#"{{"role":"{role}","time":{{"created":{}}}}}"#,
                    at + offset
                )
            ],
        )
        .unwrap();
    }
    for (id, message, offset, data) in [
        (
            "prt_1",
            "msg_a",
            0,
            format!(r#"{{"type":"text","text":"{prompt}"}}"#),
        ),
        (
            "prt_2",
            "msg_a",
            1,
            r#"{"type":"text","text":"PRIVATE_SYNTHETIC","synthetic":true}"#.to_owned(),
        ),
        (
            "prt_3",
            "msg_b",
            2,
            r#"{"type":"reasoning","text":"PRIVATE_REASONING"}"#.to_owned(),
        ),
        (
            "prt_4",
            "msg_b",
            3,
            format!(r#"{{"type":"text","text":"{answer}"}}"#),
        ),
        ("prt_5", "msg_b", 4, "{broken".to_owned()),
        (
            "prt_6",
            "msg_s",
            5,
            r#"{"type":"text","text":"PRIVATE_SYSTEM"}"#.to_owned(),
        ),
    ] {
        c.execute(
            "INSERT INTO part(id, message_id, session_id, time_created, data) VALUES(?1,?2,?3,?4,?5)",
            rusqlite::params![format!("{id}_{session}"), format!("{message}_{session}"), session, at + offset, data],
        )
        .unwrap();
    }
}
fn texts(
    messages: &[crate::approval::transcript::parser::AgentChatMessage],
) -> Vec<(String, String)> {
    messages
        .iter()
        .map(|m| (m.role.clone(), m.text.clone()))
        .collect()
}

#[test]
fn opencode_store_follows_the_sessions_data_folder() {
    let f = fixture();
    let t = declared::declaration("opencode").unwrap();
    let root = f.paths.root();
    let home = root.join("actor");
    let identity = opencode_identity(&home);
    let inherited = root.join("inherited-data");
    let profile = root.join("profiles").join("work");
    for dir in [
        home.join(".local/share"),
        inherited.clone(),
        profile.clone(),
    ] {
        write(&dir.join("opencode/opencode.db"), "x");
    }
    let path = |identity: &TranscriptSessionIdentity, env: &dyn Fn(&str) -> Option<String>| {
        PathBuf::from(declared::location_with(&f.paths, identity, &t, env).path)
    };
    let none = |_: &str| None;
    let xdg =
        |name: &str| (name == "XDG_DATA_HOME").then(|| inherited.to_string_lossy().into_owned());
    // No profile and no variable: the default folder under the home.
    let default = home.join(".local/share/opencode/opencode.db");
    assert_eq!(path(&identity, &none), default);
    // The variable a session without a profile inherited from the Hub.
    assert_eq!(
        path(&identity, &xdg),
        inherited.join("opencode/opencode.db")
    );
    // The folder the session's profile set wins over the Hub's environment.
    let subscribed = TranscriptSessionIdentity {
        profile_env: "XDG_DATA_HOME".into(),
        profile_dir: profile.to_string_lossy().into_owned(),
        ..identity.clone()
    };
    assert_eq!(
        path(&subscribed, &xdg),
        profile.join("opencode/opencode.db")
    );
    assert_eq!(
        path(&subscribed, &none),
        profile.join("opencode/opencode.db")
    );
    // A profile of another variable does not move this store.
    let other = TranscriptSessionIdentity {
        profile_env: "CODEX_HOME".into(),
        ..subscribed.clone()
    };
    assert_eq!(path(&other, &none), default);
    // The chat reads the same file the location names.
    assert_eq!(
        declared::shared_file_with(&f.paths, &subscribed, &t, &xdg),
        Some(profile.join("opencode/opencode.db"))
    );
    assert!(
        declared::shared_file_with(
            &f.paths,
            &TranscriptSessionIdentity {
                profile_dir: root.join("profiles/absent").to_string_lossy().into_owned(),
                ..subscribed.clone()
            },
            &t,
            &none
        )
        .is_none()
    );
}

#[test]
fn opencode_store_reads_the_v2_tables_of_the_matched_session_only() {
    let f = fixture();
    let identity = opencode_identity(&f.paths.root().join("actor"));
    let at = opencode_start();
    let db = f.paths.root().join("store-v2/opencode.db");
    let c = opencode_store(&db, false, true);
    // Only the top-level session of this folder nearest the start matches.
    v2_session(&c, "ses_main", None, "synthetic/workspace", at + 30_000);
    v2_session(
        &c,
        "ses_child",
        Some("ses_main"),
        "synthetic/workspace",
        at + 31_000,
    );
    v2_session(&c, "ses_other", None, "synthetic/elsewhere", at + 10_000);
    v2_session(&c, "ses_early", None, "synthetic/workspace", at - 60_000);
    v2_session(&c, "ses_late", None, "synthetic/workspace", at + 700_000);
    v2_message(
        &c,
        "msg_1",
        "ses_main",
        "user",
        1,
        at + 30_000,
        r#"{"text":"hello opencode","files":[]}"#,
    );
    v2_message(
        &c,
        "msg_2",
        "ses_main",
        "assistant",
        2,
        at + 30_100,
        r#"{"content":[]}"#,
    );
    v2_message(
        &c,
        "msg_3",
        "ses_main",
        "idle",
        3,
        at + 31_000,
        r#"{"outcome":"succeeded"}"#,
    );
    v2_message(
        &c,
        "msg_4",
        "ses_main",
        "user",
        4,
        at + 40_000,
        r#"{"text":"second ANTHROPIC_API_KEY=synthetic_secret"}"#,
    );
    v2_message(
        &c,
        "msg_5",
        "ses_main",
        "assistant",
        5,
        at + 40_100,
        r#"{"content":[]}"#,
    );
    v2_part(
        &c,
        "msg_2",
        "ses_main",
        0,
        "reasoning",
        r#"{"type":"reasoning","text":"PRIVATE_REASONING"}"#,
    );
    v2_part(
        &c,
        "msg_2",
        "ses_main",
        1,
        "tool",
        r#"{"type":"tool","name":"shell","state":{"input":{"command":"PRIVATE_TOOL_INPUT"}}}"#,
    );
    v2_part(
        &c,
        "msg_2",
        "ses_main",
        3,
        "text",
        r#"{"type":"text","text":"second part"}"#,
    );
    v2_part(
        &c,
        "msg_2",
        "ses_main",
        2,
        "text",
        r#"{"type":"text","text":"first part"}"#,
    );
    v2_part(
        &c,
        "msg_2",
        "ses_main",
        4,
        "text",
        r#"{"type":"text","text":"PRIVATE_SYNTHETIC","synthetic":true}"#,
    );
    v2_part(&c, "msg_2", "ses_main", 5, "text", "{broken");
    v2_part(
        &c,
        "msg_5",
        "ses_main",
        0,
        "tool",
        r#"{"type":"tool","name":"shell"}"#,
    );
    v2_message(
        &c,
        "msg_c",
        "ses_child",
        "user",
        1,
        at + 31_000,
        r#"{"text":"PRIVATE_CHILD"}"#,
    );
    v2_message(
        &c,
        "msg_o",
        "ses_other",
        "user",
        1,
        at + 10_000,
        r#"{"text":"PRIVATE_OTHER"}"#,
    );
    let before = std::fs::read(&db).unwrap();
    let messages = opencode_store::read_messages(&f.paths, &db, &identity)
        .unwrap()
        .unwrap();
    assert_eq!(
        texts(&messages),
        [
            ("user".to_owned(), "hello opencode".to_owned()),
            (
                "assistant".to_owned(),
                "first part\n\nsecond part".to_owned()
            ),
            ("user".to_owned(), messages[2].text.clone()),
        ]
    );
    assert!(messages[2].text.starts_with("second "));
    assert_eq!(messages[0].message_id, "msg_1");
    assert!(!messages[0].ts.is_empty());
    let all = serde_json::to_string(&messages).unwrap();
    for hidden in ["PRIVATE", "synthetic_secret"] {
        assert!(!all.contains(hidden), "{hidden}: {all}");
    }
    assert_eq!(std::fs::read(&db).unwrap(), before);
    // The same folder written the other way (OpenCode on Windows uses `/`).
    if cfg!(windows) {
        let windows = TranscriptSessionIdentity {
            cwd: r"synthetic\workspace".into(),
            ..identity.clone()
        };
        assert_eq!(
            opencode_store::read_messages(&f.paths, &db, &windows)
                .unwrap()
                .unwrap()
                .len(),
            3
        );
    }
    // A second top-level session within a second leaves it unmatched.
    v2_session(&c, "ses_twin", None, "synthetic/workspace", at + 30_500);
    assert!(
        opencode_store::read_messages(&f.paths, &db, &identity)
            .unwrap()
            .is_none()
    );
}

#[test]
fn opencode_store_reads_v1_tables_and_prefers_v2_after_migration() {
    let f = fixture();
    let identity = opencode_identity(&f.paths.root().join("actor"));
    let at = opencode_start();
    // A v1 store.
    let v1 = f.paths.root().join("store-v1/opencode.db");
    let c1 = opencode_store(&v1, true, false);
    v1_conversation(
        &c1,
        "ses_v1",
        "synthetic/workspace",
        at + 20_000,
        "v1 prompt",
        "v1 answer",
    );
    let messages = opencode_store::read_messages(&f.paths, &v1, &identity)
        .unwrap()
        .unwrap();
    assert_eq!(
        texts(&messages),
        [
            ("user".to_owned(), "v1 prompt".to_owned()),
            ("assistant".to_owned(), "v1 answer".to_owned()),
        ]
    );
    assert!(
        !serde_json::to_string(&messages)
            .unwrap()
            .contains("PRIVATE")
    );
    // A store v2 migrated: the old tables stay, new conversations go to v2.
    let both = f.paths.root().join("store-both/opencode.db");
    let c2 = opencode_store(&both, true, true);
    v1_conversation(
        &c2,
        "ses_old",
        "synthetic/workspace",
        at + 20_000,
        "OLD_V1_PROMPT",
        "OLD_V1_ANSWER",
    );
    v2_session(&c2, "ses_new", None, "synthetic/workspace", at + 25_000);
    v2_message(
        &c2,
        "msg_n",
        "ses_new",
        "user",
        1,
        at + 25_000,
        r#"{"text":"new v2 prompt"}"#,
    );
    let messages = opencode_store::read_messages(&f.paths, &both, &identity)
        .unwrap()
        .unwrap();
    assert_eq!(
        texts(&messages),
        [("user".to_owned(), "new v2 prompt".to_owned())]
    );
    // No conversation tables, or not a database: nothing to show, no error.
    let empty = f.paths.root().join("store-empty/opencode.db");
    let _c3 = opencode_store(&empty, false, false);
    assert!(
        opencode_store::read_messages(&f.paths, &empty, &identity)
            .unwrap()
            .is_none()
    );
    let text = f.paths.root().join("store-text/opencode.db");
    write(&text, "not a database");
    assert!(
        opencode_store::read_messages(&f.paths, &text, &identity)
            .unwrap()
            .is_none()
    );
    // A start time that cannot be read matches nothing.
    let unknown = TranscriptSessionIdentity {
        started_at: "bad".into(),
        ..identity.clone()
    };
    assert!(
        opencode_store::read_messages(&f.paths, &v1, &unknown)
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn a_subscription_session_reads_the_store_in_its_profile_folder() {
    let f = fixture_with(|paths| {
        let dir = paths.root().join("profiles").join("work");
        EngineOptions {
            subscription_dir: Arc::new(move |provider, id| {
                (provider == "opencode" && id == "work")
                    .then(|| ("XDG_DATA_HOME".into(), dir.to_string_lossy().into_owned()))
            }),
            ..Default::default()
        }
    });
    let session = register_with(&f, "opencode", 1401, "", "work").await;
    let identity = f.core.details(session.session).unwrap().transcript;
    let profile = f.paths.root().join("profiles").join("work");
    assert_eq!(identity.profile_env, "XDG_DATA_HOME");
    assert_eq!(PathBuf::from(&identity.profile_dir), profile);
    // The default store exists too; the profile's one is used.
    write(
        &f.paths
            .root()
            .join("actor/.local/share/opencode/opencode.db"),
        "x",
    );
    let db = profile.join("opencode/opencode.db");
    let c = opencode_store(&db, false, true);
    let started = crate::proto::time::parse_rfc3339(&identity.started_at).unwrap();
    let at = started.unix_seconds() * 1000 + i64::from(started.subsec_nanos() / 1_000_000);
    let dir = identity.cwd.replace('\\', "/");
    v2_session(&c, "ses_work", None, &dir, at + 5_000);
    v2_message(
        &c,
        "msg_1",
        "ses_work",
        "user",
        1,
        at + 5_000,
        r#"{"text":"from the profile"}"#,
    );
    let location = f.owner.location(session.session);
    assert!(location.available);
    assert_eq!(PathBuf::from(&location.path), db);
    let chat = f.owner.chat(session.session, "50", "", "").unwrap();
    assert_eq!(chat["available"], true);
    assert_eq!(chat["total"], 1);
    assert_eq!(chat["messages"][0]["text"], "from the profile");
    assert_eq!(chat["messages"][0]["role"], "user");
    // A session without a profile is not given one.
    let plain = register(&f, "opencode", 1402, "").await;
    let identity = f.core.details(plain.session).unwrap().transcript;
    assert!(identity.profile_env.is_empty() && identity.profile_dir.is_empty());
}

#[test]
fn a_root_with_only_dir_fallback_points_at_the_conversation_folder() {
    // The shape of the Antigravity terminal sample: conversations live in one
    // folder each and cannot be tied to a session, so the raw-log button opens
    // the folder that holds them.
    let f = fixture();
    let t: crate::proto::provider::TranscriptDefinition = serde_json::from_str(
        r#"{"root":"{home}/.synthetic-cli/brain","dir_fallback":true,
        "dir_label":"Synthetic conversations"}"#,
    )
    .unwrap();
    let home = f.paths.root().join("actor");
    let identity = TranscriptSessionIdentity {
        provider: "synthetic-folder-cli".into(),
        cwd: "synthetic/workspace".into(),
        home_dir: home.to_string_lossy().into_owned(),
        started_at: "2026-12-13T00:00:00Z".into(),
        ..Default::default()
    };
    let no_env = |_: &str| None;
    // Before the CLI has written anything, nothing is offered.
    assert!(!declared::location_with(&f.paths, &identity, &t, &no_env).available);
    let brain = home.join(".synthetic-cli/brain");
    std::fs::create_dir_all(brain.join("conversation-a/.system_generated/logs")).unwrap();
    let found = declared::location_with(&f.paths, &identity, &t, &no_env);
    assert!(found.available, "{}", found.reason);
    assert_eq!(PathBuf::from(&found.path), brain);
    assert_eq!(found.label, "Synthetic conversations");
}

fn tool_like() -> crate::proto::provider::TranscriptDefinition {
    serde_json::from_str(
        r#"{"root":"{env:SYNTH_APPDATA}/tool/cli/transcripts","extension":"json","find":["index"],
        "index":{"file":"{env:SYNTH_APPDATA}/tool/cli/sessions.db","table":"sessions","id_column":"id","cwd_column":"working_directory","time_column":"created_at"},
        "label":"Tool transcript","not_found_reason":"Tool transcript not found yet",
        "reader":{"format":"json","messages":"steps","role_key":"source","text_key":"message","time_key":"timestamp","roles":{"user":"user","agent":"assistant"}}}"#,
    )
    .unwrap()
}
#[test]
fn a_declared_index_and_json_reader_locate_and_read_a_synthetic_session_file() {
    let f = fixture();
    let app = f.paths.root().join("appdata");
    let env_app = app.to_string_lossy().into_owned();
    let env = move |name: &str| (name == "SYNTH_APPDATA").then(|| env_app.clone());
    let t = tool_like();
    let identity = TranscriptSessionIdentity {
        provider: "synthetic-tool".into(),
        cwd: "synthetic/workspace".into(),
        home_dir: f.paths.root().join("actor").to_string_lossy().into_owned(),
        started_at: "2026-10-05T00:00:00Z".into(),
        ..Default::default()
    };
    let started = crate::proto::time::parse_rfc3339(&identity.started_at)
        .unwrap()
        .unix_seconds();
    // Before the index exists the location is "not found yet", not an error.
    let missing = declared::location_with(&f.paths, &identity, &t, &env);
    assert!(!missing.available);
    assert_eq!(missing.reason, "Tool transcript not found yet");
    let db = app.join("tool/cli/sessions.db");
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    let c = rusqlite::Connection::open(&db).unwrap();
    c.execute_batch("CREATE TABLE sessions (id TEXT, working_directory TEXT, created_at INTEGER);")
        .unwrap();
    let insert = |id: &str, cwd: &str, at: i64| {
        c.execute(
            "INSERT INTO sessions VALUES (?1, ?2, ?3)",
            rusqlite::params![id, cwd, at],
        )
        .unwrap();
    };
    insert("old-session", "synthetic/workspace", started - 100_000);
    insert("other-cwd", "synthetic/other", started + 2);
    insert("mine-aaaa", "synthetic/workspace", started + 3);
    let file = app.join("tool/cli/transcripts/mine-aaaa.json");
    write(
        &file,
        r#"{"session_id":"mine-aaaa","steps":[
        {"step_id":1,"timestamp":"2026-10-05T00:00:03Z","source":"system","message":"SYSTEM"},
        {"step_id":2,"timestamp":"2026-10-05T00:00:04Z","source":"user","message":"first question"},
        {"step_id":3,"timestamp":"2026-10-05T00:00:05Z","source":"agent","message":"answer ANTHROPIC_API_KEY=synthetic_secret","tool_calls":[]},
        {"step_id":4,"timestamp":"2026-10-05T00:00:06Z","source":"user","message":"second"},
        {"step_id":5,"source":"agent","message":""}]}"#,
    );
    let found = declared::location_with(&f.paths, &identity, &t, &env);
    assert!(found.available, "{}", found.reason);
    assert_eq!(PathBuf::from(&found.path), file);
    assert_eq!(found.label, "Tool transcript");
    // Two sessions of the same folder within a second make the answer ambiguous.
    insert("mine-bbbb", "synthetic/workspace", started + 3);
    write(&app.join("tool/cli/transcripts/mine-bbbb.json"), "{}");
    assert!(!declared::location_with(&f.paths, &identity, &t, &env).available);
    drop(c);
    // Reading: roles map, system and empty steps are skipped, secrets are masked.
    let reader = t.reader.clone().unwrap();
    let all = declared::read_messages(&f.paths, &file, &reader).unwrap();
    assert_eq!(all.len(), 3);
    assert_eq!(all[0].role, "user");
    assert_eq!(all[1].role, "assistant");
    assert!(!all[1].text.contains("synthetic_secret"));
    assert_eq!(all[2].ts, "2026-10-05T00:00:06Z");
    let (latest, start, total) = declared::page(all.clone(), 2, None);
    assert_eq!((latest.len(), start, total), (2, 1, 3));
    let (older, start, _) = declared::page(all, 2, Some(start));
    assert_eq!((older.len(), start), (1, 0));
    assert_eq!(older[0].text, "first question");
}
#[test]
fn the_declared_pattern_needs_every_part_and_never_escapes_its_root() {
    let identity = TranscriptSessionIdentity {
        cwd: "synthetic/workspace".into(),
        home_dir: if cfg!(windows) {
            "C:\\synthetic\\home"
        } else {
            "/synthetic/home"
        }
        .into(),
        ..Default::default()
    };
    let none = |_: &str| None;
    let var = if cfg!(windows) {
        "C:\\synthetic\\var"
    } else {
        "/synthetic/var"
    };
    let some = |n: &str| (n == "VAR_A").then(|| var.to_owned());
    assert!(declared::expand("{home}/a/{cwd_slug:alnum}", &identity, &none).is_some());
    assert!(declared::expand("{env:VAR_A}/a", &identity, &none).is_none());
    assert_eq!(
        declared::expand("{env:VAR_A}/a/b", &identity, &some),
        Some(PathBuf::from(var).join("a").join("b"))
    );
    let empty_home = TranscriptSessionIdentity {
        home_dir: " ".into(),
        ..identity.clone()
    };
    assert!(declared::expand("{home}/a", &empty_home, &none).is_none());
    let no_cwd = TranscriptSessionIdentity {
        cwd: String::new(),
        ..identity
    };
    assert!(declared::expand("{home}/{cwd_slug:alnum}", &no_cwd, &none).is_none());
    for bad in [
        "",
        "relative/a",
        "{home}/../a",
        "/abs/a",
        "{home}x/a",
        "{nope}/a",
        "{home}/{env:lower}",
        "a/{home}",
        "{home}/a}",
    ] {
        assert!(
            !crate::profile::validation::transcript_pattern_ok(bad),
            "{bad}"
        );
    }
    assert!(crate::profile::validation::transcript_pattern_ok(
        "{home}/a/{cwd_slug:path}"
    ));
}

#[test]
fn claude_project_name_follows_claude_code() {
    // Expected values come from the same expression as Claude Code 2.1.332.
    let name = discovery::claude_project_name;
    assert_eq!(
        name(r"C:\work\app\.git-worktrees\worktree-1"),
        "C--work-app--git-worktrees-worktree-1"
    );
    assert_eq!(name("C:\\作業 場\\my_app.v2"), "C-------my-app-v2");
    assert_eq!(name("C:\\a\u{1F600}b"), "C--a--b");
    let long = format!("C:\\work\\{}end.v2", "segment_".repeat(30));
    let cut = name(&long);
    assert_eq!(cut.len(), 207);
    assert!(cut.ends_with("ment--4g3jzx"), "{cut}");
}
#[test]
fn claude_log_of_a_session_opened_through_a_link_is_found_under_the_real_path() {
    let f = fixture();
    let real = f.paths.root().join("work/real.repo");
    std::fs::create_dir_all(&real).unwrap();
    let link = f.paths.root().join("work-link");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&real, &link).unwrap();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let status = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(&link)
            .arg(&real)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
            .status()
            .unwrap();
        assert!(
            status.success(),
            "synthetic fixture junction creation failed"
        );
    }
    // What a process started in the link sees as its real working directory.
    let resolved = std::fs::canonicalize(&link).unwrap();
    let resolved = resolved.to_str().unwrap();
    let resolved = resolved.strip_prefix(r"\\?\").unwrap_or(resolved);
    let claude = f.paths.root().join("claude-home");
    let mut identity = TranscriptSessionIdentity {
        provider: "claude".into(),
        cwd: link.to_string_lossy().into_owned(),
        claude_dir: claude.to_string_lossy().into_owned(),
        started_at: "2026-10-05T00:00:00Z".into(),
        agent_session_id: UUID.into(),
        ..Default::default()
    };
    let projects = claude.join("projects");
    let dir = projects.join(discovery::claude_project_name(resolved));
    // The folder named after the link exists too, without this conversation.
    let linked = claude_dir(&claude, &identity.cwd);
    assert_ne!(linked, dir);
    std::fs::create_dir_all(&linked).unwrap();
    assert!(discovery::structured_path(&f.paths, &identity).is_none());
    let file = dir.join(format!("{UUID}.jsonl"));
    write(
        &file,
        &(serde_json::json!({"cwd":resolved,"timestamp":identity.started_at}).to_string() + "\n"),
    );
    assert_eq!(
        discovery::structured_path(&f.paths, &identity),
        Some(file.clone())
    );
    assert_eq!(
        PathBuf::from(discovery::location(&f.paths, &identity).path),
        file
    );
    assert_eq!(
        discovery::claude_project_dir(&f.paths, &claude, &identity.cwd),
        Some(dir)
    );
    assert_eq!(
        discovery::claude_conversation_id(&identity, &file.to_string_lossy()).as_deref(),
        Some(UUID)
    );
    // Without a conversation id the record's real working directory matches too.
    identity.agent_session_id.clear();
    assert_eq!(discovery::structured_path(&f.paths, &identity), Some(file));
}
