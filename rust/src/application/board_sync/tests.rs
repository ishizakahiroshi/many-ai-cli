use super::*;
use crate::hub::task_owner::HubTaskOwner;
use std::sync::atomic::AtomicUsize;

const KEY: &str = "synthetic-writer-key-0123456789abcdef";

struct Board {
    calls: AtomicUsize,
    changed: AtomicBool,
    seen: Mutex<Vec<(String, String, serde_json::Value)>>,
}
async fn receive(
    axum::extract::State(state): axum::extract::State<Arc<Board>>,
    headers: axum::http::HeaderMap,
    axum::Json(body): axum::Json<serde_json::Value>,
) -> axum::Json<serde_json::Value> {
    let auth = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let tool = body["params"]["name"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    lock(&state.seen).push((auth, tool, body["params"]["arguments"].clone()));
    state.calls.fetch_add(1, Ordering::SeqCst);
    let changed = state.changed.load(Ordering::SeqCst);
    axum::Json(serde_json::json!({
        "jsonrpc": "2.0", "id": 1,
        "result": {"structuredContent": {"ok": true, "changed": changed}},
    }))
}

struct Fixture {
    sync: Arc<BoardSync>,
    _owner: HubTaskOwner,
    board: Arc<Board>,
    repo: PathBuf,
    url: String,
    warnings: Arc<Mutex<Vec<String>>>,
    cancel: crate::process::Cancellation,
    // Last: fields drop in this order, and on Windows the folder cannot be
    // removed while a field above still holds a file inside it.
    root: tempfile::TempDir,
}
async fn fixture(trial: bool) -> Fixture {
    fixture_with(trial, None).await
}
async fn fixture_with(trial: bool, git: Option<Arc<dyn GitBranchSource>>) -> Fixture {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let board = Arc::new(Board {
        calls: 0.into(),
        changed: true.into(),
        seen: Mutex::default(),
    });
    let app = axum::Router::new()
        .fallback(axum::routing::post(receive))
        .with_state(board.clone());
    let cancel = crate::process::Cancellation::default();
    let stopping = cancel.clone();
    tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move { stopping.cancelled().await })
            .await
            .unwrap();
    });
    let root = tempfile::tempdir().unwrap();
    let repo = root.path().join("repos").join("demo-repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(root.path().join("writer.key"), format!("{KEY}\n")).unwrap();
    let owner = HubTaskOwner::new(tokio::runtime::Handle::current());
    let warnings = Arc::new(Mutex::new(Vec::new()));
    let sink = warnings.clone();
    let sync = BoardSync::with_git(
        root.path(),
        trial,
        owner.handle(),
        Arc::new(move |operation: &str, detail: &str| {
            lock(&sink).push(format!("{operation}: {detail}"))
        }),
        git,
    )
    .unwrap();
    Fixture {
        sync,
        _owner: owner,
        board,
        url: format!("http://{address}/board/mcp"),
        root,
        repo,
        warnings,
        cancel,
    }
}
impl Fixture {
    fn write_settings(&self, url: &str, repos: serde_json::Value) {
        let settings = serde_json::json!({
            "schema_version": 1,
            "url": url,
            "key_file": self.root.path().join("writer.key"),
            "repos": repos,
        });
        std::fs::write(self.root.path().join(FILE_NAME), settings.to_string()).unwrap();
    }
    fn list_repo(&self) {
        self.write_settings(
            &self.url,
            serde_json::json!([{
                "path": self.repo,
                "project": "demo",
                "link_prefixes": [TEST_REPOSITORY],
            }]),
        );
    }
    fn seen(&self) -> Vec<(String, String, serde_json::Value)> {
        lock(&self.board.seen).clone()
    }
}
fn details(id: i64, cwd: &Path, db: Option<i64>) -> SessionDetails {
    let binding = SessionBinding {
        session: LiveSessionId(id),
        incarnation: SessionIncarnation(1),
        wrapper: WrapperConnectionId(1),
    };
    SessionDetails {
        binding,
        last_output_at: None,
        snapshot: SessionSnapshot {
            provider: "claude".into(),
            cwd: cwd.to_string_lossy().into_owned(),
            label: "synthetic task".into(),
            ..Default::default()
        },
        db_id: db.map(DbSessionId),
        git_root: None,
        transcript: TranscriptSessionIdentity {
            started_at: "2026-01-02T03:04:05Z".into(),
            ..Default::default()
        },
        approval: ApprovalSessionSnapshot {
            session: binding.session,
            version: ApprovalStateVersion(0),
            record: None,
        },
        prompt_visible: false,
        workflow: None,
        subagents: None,
        done: None,
        connected: true,
    }
}
fn done(id: i64, text: &str) -> DoneSummary {
    DoneSummary {
        session_id: id,
        text: text.into(),
        kind: "success".into(),
        ..Default::default()
    }
}
async fn wait_calls(board: &Board, count: usize) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while board.calls.load(Ordering::SeqCst) < count {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}
async fn settle() {
    tokio::time::sleep(Duration::from_millis(200)).await;
}

#[tokio::test]
async fn without_settings_nothing_is_sent() {
    let f = fixture(false).await;
    let d = details(1, &f.repo, Some(10));
    f.sync.session_started(&d);
    f.sync.turn_done(Some(&d), &done(1, "summary"));
    f.sync.session_ended(LiveSessionId(1), "exited");
    settle().await;
    assert_eq!(f.board.calls.load(Ordering::SeqCst), 0);
    assert!(lock(&f.warnings).is_empty());
    f.cancel.cancel();
}

#[tokio::test]
async fn listed_repository_writes_start_summary_and_end_in_order_with_the_key() {
    let f = fixture(false).await;
    f.list_repo();
    let d = details(3, &f.repo.join("src"), Some(42));
    f.sync.session_started(&d);
    f.sync.session_started(&d); // reattach: no second announcement
    f.sync.turn_done(
        Some(&d),
        &done(3, "wrote the parser API_TOKEN=abc123secretvalue"),
    );
    f.sync.session_ended(LiveSessionId(3), "exited");
    f.sync.session_ended(LiveSessionId(3), "exited");
    wait_calls(&f.board, 7).await;
    settle().await;
    let seen = f.seen();
    let tools: Vec<_> = seen
        .iter()
        .map(|(_, t, a)| {
            format!(
                "{t}:{}",
                a["kind"].as_str().or(a["state"].as_str()).unwrap_or("")
            )
        })
        .collect();
    assert_eq!(
        tools,
        [
            "board_list:", // is the work already on the board?
            "board_upsert_item:task",
            "board_add_event:session_start",
            "board_upsert_item:", // the first summary names the work
            "board_add_event:note",
            "board_upsert_item:done",
            "board_add_event:session_end",
        ]
    );
    assert!(
        seen.iter()
            .all(|(auth, _, _)| auth == &format!("Bearer {KEY}"))
    );
    assert_eq!(seen[0].2["project"], "demo");
    assert!(
        seen[1..]
            .iter()
            .all(|(_, _, a)| a["item_id"] == "session/42")
    );
    assert_eq!(seen[1].2["project"], "demo");
    assert_eq!(seen[1].2["title"], "claude: synthetic task");
    assert_eq!(seen[1].2["state"], "in_progress");
    let named = seen[3].2["title"].as_str().unwrap();
    assert!(
        regex::Regex::new(r"^\d\d-\d\d claude: wrote the parser ")
            .unwrap()
            .is_match(named),
        "{named}"
    );
    assert!(!named.contains("abc123secretvalue"), "{named}");
    assert!(seen[3].2.get("parent_id").is_none() && seen[3].2.get("state").is_none());
    let note = seen[4].2["text"].as_str().unwrap();
    assert!(note.starts_with("[完了] wrote the parser"), "{note}");
    assert!(
        !note.contains("abc123secretvalue"),
        "secrets are masked: {note}"
    );
    assert!(seen[4].2.get("ref").is_none());
    assert!(seen[6].2["text"].as_str().unwrap().contains("exited"));
    assert!(lock(&f.warnings).is_empty(), "{:?}", lock(&f.warnings));
    f.cancel.cancel();
}

#[tokio::test]
async fn other_repositories_are_not_sent() {
    let f = fixture(false).await;
    f.list_repo();
    let elsewhere = f.root.path().join("repos").join("demo-repo-other");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let d = details(4, &elsewhere, Some(11));
    f.sync.session_started(&d);
    f.sync.turn_done(Some(&d), &done(4, "summary"));
    f.sync.session_ended(LiveSessionId(4), "exited");
    settle().await;
    assert_eq!(f.board.calls.load(Ordering::SeqCst), 0);
    f.cancel.cancel();
}

#[tokio::test]
async fn trial_runtime_never_sends() {
    let f = fixture(true).await;
    f.list_repo();
    let d = details(5, &f.repo, Some(12));
    f.sync.session_started(&d);
    f.sync.turn_done(Some(&d), &done(5, "summary"));
    settle().await;
    assert_eq!(f.board.calls.load(Ordering::SeqCst), 0);
    f.cancel.cancel();
}

#[tokio::test]
async fn remote_plain_http_and_unknown_fields_are_refused_with_a_warning() {
    let f = fixture(false).await;
    f.write_settings(
        "http://board.example.com/board/mcp",
        serde_json::json!([{"path": f.repo}]),
    );
    let d = details(6, &f.repo, Some(13));
    f.sync.session_started(&d);
    settle().await;
    assert_eq!(f.board.calls.load(Ordering::SeqCst), 0);
    assert_eq!(lock(&f.warnings).len(), 1);
    let mut extra: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(f.root.path().join(FILE_NAME)).unwrap())
            .unwrap();
    extra["url"] = f.url.clone().into();
    extra["token"] = KEY.into();
    std::fs::write(f.root.path().join(FILE_NAME), extra.to_string()).unwrap();
    f.sync.session_started(&details(7, &f.repo, Some(14)));
    settle().await;
    assert_eq!(f.board.calls.load(Ordering::SeqCst), 0);
    assert!(lock(&f.warnings).iter().all(|w| !w.contains(KEY)));
    f.cancel.cancel();
}

#[tokio::test]
async fn summary_after_hub_restart_announces_once_without_duplicate_start_event() {
    let f = fixture(false).await;
    f.list_repo();
    f.board.changed.store(false, Ordering::SeqCst); // the item already exists unchanged
    let d = details(8, &f.repo, None);
    f.sync.turn_done(Some(&d), &done(8, "after restart"));
    wait_calls(&f.board, 4).await;
    settle().await;
    let seen = f.seen();
    let tools: Vec<_> = seen.iter().map(|(_, tool, _)| tool.as_str()).collect();
    assert_eq!(
        tools,
        [
            "board_list",
            "board_upsert_item",
            "board_upsert_item",
            "board_add_event"
        ]
    );
    assert_eq!(seen[3].2["kind"], "note");
    assert_eq!(seen[1].2["item_id"], "session/live-20260102T030405Z-8");
    f.cancel.cancel();
}

#[tokio::test]
async fn missing_key_file_sends_nothing_and_warns() {
    let f = fixture(false).await;
    f.list_repo();
    std::fs::remove_file(f.root.path().join("writer.key")).unwrap();
    f.sync.session_started(&details(9, &f.repo, Some(15)));
    settle().await;
    assert_eq!(f.board.calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        *lock(&f.warnings),
        ["board sync: board key file unreadable"]
    );
    f.cancel.cancel();
}

#[tokio::test]
async fn audit_n29_the_key_goes_only_to_a_board_listener_of_this_os_user() {
    // The board's port answers, but the OS says the listener is not this
    // user's (another user took the port while the board server was down),
    // or cannot say whose it is.
    let strangers: [fn(u16) -> std::io::Result<bool>; 2] =
        [|_| Ok(false), |_| Err(std::io::Error::other("synthetic"))];
    for stranger in strangers {
        let mut f = fixture(false).await;
        Arc::get_mut(&mut f.sync).unwrap().own_listener = stranger;
        f.list_repo();
        // Nothing reads the key either: with the file gone, the warning is
        // still about the listener.
        std::fs::remove_file(f.root.path().join("writer.key")).unwrap();
        let d = details(9, &f.repo, Some(15));
        f.sync.session_started(&d);
        f.sync.turn_done(Some(&d), &done(9, "summary"));
        assert!(f.sync.handed_work().await.is_empty());
        settle().await;
        assert_eq!(f.board.calls.load(Ordering::SeqCst), 0);
        assert_eq!(
            *lock(&f.warnings),
            ["board sync: board listener on this machine is not this user's"]
        );
        f.cancel.cancel();
    }
    // Only plain http is on this machine; an https board is not asked about.
    assert_eq!(local_port("http://127.0.0.1:8123/board/mcp"), Some(8123));
    assert_eq!(local_port("http://localhost/board/mcp"), Some(80));
    assert_eq!(local_port("http://[::1]:9/board/mcp"), Some(9));
    assert_eq!(local_port("https://board.example/mcp"), None);
}

#[tokio::test]
async fn audit_u6_s1_the_key_goes_to_127_0_0_1_only() {
    // An IPv6 loopback url is refused: the owner check sees IPv4 listeners only.
    let refused = !url_allowed("http://[::1]:9/board/mcp");
    assert!(url_allowed("http://localhost:9/board/mcp"));
    // `localhost` is reached on 127.0.0.1, never on ::1 where someone else
    // can listen on the same port.
    let f = fixture(false).await;
    let port: u16 = f
        .url
        .rsplit(':')
        .next()
        .unwrap()
        .split('/')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let Ok(v6) = tokio::net::TcpListener::bind(("::1", port)).await else {
        eprintln!("IPv6 loopback unavailable; skipped");
        f.cancel.cancel();
        assert!(refused);
        return;
    };
    let stranger = Arc::new(Board {
        calls: 0.into(),
        changed: true.into(),
        seen: Mutex::default(),
    });
    let app = axum::Router::new()
        .fallback(axum::routing::post(receive))
        .with_state(stranger.clone());
    let stopping = f.cancel.clone();
    tokio::spawn(async move {
        axum::serve(v6, app)
            .with_graceful_shutdown(async move { stopping.cancelled().await })
            .await
            .unwrap();
    });
    f.write_settings(
        &format!("http://localhost:{port}/board/mcp"),
        serde_json::json!([{"path": f.repo, "project": "demo"}]),
    );
    f.sync.session_started(&details(11, &f.repo, Some(21)));
    let reached = || f.board.calls.load(Ordering::SeqCst) + stranger.calls.load(Ordering::SeqCst);
    tokio::time::timeout(Duration::from_secs(5), async {
        while reached() == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    settle().await;
    assert_eq!(
        stranger.calls.load(Ordering::SeqCst),
        0,
        "the key reached ::1"
    );
    assert!(lock(&stranger.seen).is_empty());
    assert_eq!(f.seen()[0].0, format!("Bearer {KEY}"));
    f.cancel.cancel();
    assert!(refused, "an http://[::1] board url must be refused");
}

#[test]
fn audit_n31_a_plan_title_is_read_only_from_a_markdown_file_inside_the_repository() {
    let root = tempfile::tempdir().unwrap();
    let repo = root.path().join("repo");
    let outside = root.path().join("outside");
    std::fs::create_dir_all(repo.join("docs")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(repo.join("docs").join("real.md"), "# Real plan\n").unwrap();
    std::fs::write(repo.join("settings.conf"), "# synthetic inside comment\n").unwrap();
    std::fs::write(outside.join("notes.md"), "# synthetic outside heading\n").unwrap();
    std::fs::write(
        outside.join("private.conf"),
        "# synthetic outside comment\n",
    )
    .unwrap();
    assert_eq!(
        plan_title(&repo, "docs/real.md").as_deref(),
        Some("Real plan")
    );
    assert_eq!(plan_title(&repo, "docs/missing.md"), None);
    #[cfg(unix)]
    use std::os::unix::fs::{symlink as symlink_dir, symlink as symlink_file};
    #[cfg(windows)]
    use std::os::windows::fs::{symlink_dir, symlink_file};
    let docs = repo.join("docs");
    // Without the right to make links (Windows without developer mode) the
    // cases below cannot be built; the plain cases above still ran.
    if symlink_file(docs.join("real.md"), docs.join("alias.md")).is_err() {
        eprintln!("audit_n31: links cannot be made here; link cases not run");
        return;
    }
    // A link to a Markdown file of the repository is that file.
    assert_eq!(
        plan_title(&repo, "docs/alias.md").as_deref(),
        Some("Real plan")
    );
    // A link named like a plan that leads out of the repository, to a file
    // or through a folder, is read by nobody.
    symlink_file(outside.join("private.conf"), docs.join("plan.md")).unwrap();
    symlink_file(outside.join("notes.md"), docs.join("notes.md")).unwrap();
    symlink_dir(&outside, docs.join("shared")).unwrap();
    for plan in ["docs/plan.md", "docs/notes.md", "docs/shared/notes.md"] {
        assert_eq!(plan_title(&repo, plan), None, "{plan}");
    }
    // Nor one that stays inside but leads to a file that is not Markdown.
    symlink_file(repo.join("settings.conf"), docs.join("config.md")).unwrap();
    assert_eq!(plan_title(&repo, "docs/config.md"), None);
}
/// A board that answers one request with `head` and `body` as raw bytes.
async fn raw_board(head: &str, body: Vec<u8>) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let head = head.to_owned();
    tokio::spawn(async move {
        let Ok((mut socket, _)) = listener.accept().await else {
            return;
        };
        let mut request = [0; 8192];
        let _ = socket.read(&mut request).await;
        let _ = socket.write_all(head.as_bytes()).await;
        let _ = socket.write_all(&body).await;
        let _ = socket.shutdown().await;
        // Hold the socket until the client lets go.
        while matches!(socket.read(&mut request).await, Ok(read) if read > 0) {}
    });
    format!("http://{address}/board/mcp")
}

#[tokio::test]
async fn audit_u29_a_reply_past_the_size_limit_is_refused_without_reading_it() {
    let reply = br#"{"jsonrpc":"2.0","id":1,"result":{"structuredContent":{"ok":true}}}"#;
    let streamed = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n";
    let declared = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        1u64 << 30
    );
    // Padding past the limit before a reply that would otherwise be accepted.
    let mut padded = vec![b' '; RESPONSE_MAX + 1];
    padded.extend_from_slice(reply);
    let cases = [
        (declared.as_str(), Vec::new(), false),
        (streamed, padded, false),
        (streamed, reply.to_vec(), true),
    ];
    for (head, body, accepted) in cases {
        let f = fixture(false).await;
        let target = Target {
            url: raw_board(head, body).await,
            key_file: f.root.path().join("writer.key"),
            project: "demo".into(),
            item_id: "synthetic".into(),
            fence: None,
        };
        let result = tokio::time::timeout(
            Duration::from_secs(10),
            f.sync
                .call(&target, "board_upsert_item", serde_json::json!({})),
        )
        .await
        .expect("an oversized reply must not be waited for");
        assert_eq!(result.is_some(), accepted);
        let expected: &[&str] = if accepted {
            &[]
        } else {
            &["board sync: board reply too large"]
        };
        assert_eq!(*lock(&f.warnings), expected);
        f.cancel.cancel();
    }
}

#[test]
fn paths_match_by_prefix_on_whole_names_only() {
    let root = Path::new(if cfg!(windows) {
        "C:\\work\\repo"
    } else {
        "/dev/repo"
    });
    let sub = Path::new(if cfg!(windows) {
        "c:/WORK/repo/src"
    } else {
        "/dev/repo/src"
    });
    let sibling = Path::new(if cfg!(windows) {
        "C:\\work\\repo-two"
    } else {
        "/dev/repo-two"
    });
    assert!(inside(root, root));
    assert!(inside(sub, root));
    assert!(!inside(sibling, root));
    assert!(url_allowed("https://board.example.com/board/mcp"));
    assert!(url_allowed("http://127.0.0.1:9/board/mcp"));
    assert!(!url_allowed("http://board.example.com/board/mcp"));
    assert!(!url_allowed("https://board.example.com/board/mcp?key=x"));
    assert!(!url_allowed("https://user:pw@board.example.com/"));
}

// ---- Linking work to plans: a board that keeps what it is told. ----

#[derive(Default)]
struct Shelf {
    items: Mutex<Vec<serde_json::Value>>,
    events: Mutex<Vec<serde_json::Value>>,
    calls: AtomicUsize,
    /// The bearer token of each `board_accept_handoff`.
    accepted_with: Mutex<Vec<String>>,
    /// Behaves like a board with safe resumption (Many Iris PR #4): the
    /// accept answers a generation, and the writer that took a request must
    /// write onto it as the run. Without it, the board refuses those fields,
    /// as one without generations does.
    generations: AtomicBool,
    /// Every call: (bearer token, tool, arguments).
    log: Mutex<Vec<(String, String, serde_json::Value)>>,
    heartbeats: AtomicUsize,
}
/// The generation the fenced `Shelf` hands out.
const GENERATION: u64 = 7;
/// Whether `auth` may write onto `item` as the board with generations decides.
/// A plain write (`required` false) is asked for the fence only from the
/// writer that took the item; a run's write (`required` true) must come from
/// that writer with the fence.
fn fence_ok(
    item: &serde_json::Value,
    auth: &str,
    args: &serde_json::Value,
    required: bool,
) -> bool {
    let handoff = &item["handoff"];
    if handoff["state"] != "accepted" || handoff["accepted_by"] != auth {
        return !required;
    }
    args["request_id"] == handoff["request_id"] && args["generation"] == handoff["generation"]
}
fn without_fence(mut args: serde_json::Value) -> serde_json::Value {
    if let Some(fields) = args.as_object_mut() {
        fields.remove("request_id");
        fields.remove("generation");
    }
    args
}
impl Shelf {
    fn put(&self, item: serde_json::Value) {
        lock(&self.items).push(item);
    }
    fn item(&self, id: &str) -> Option<serde_json::Value> {
        lock(&self.items)
            .iter()
            .find(|item| item["item_id"] == id)
            .cloned()
    }
    fn events_of(&self, id: &str, kind: &str) -> Vec<serde_json::Value> {
        lock(&self.events)
            .iter()
            .filter(|event| event["item_id"] == id && event["kind"] == kind)
            .cloned()
            .collect()
    }
    fn work_ids(&self) -> Vec<String> {
        lock(&self.items)
            .iter()
            .filter_map(|item| item["item_id"].as_str())
            .filter(|id| id.starts_with("session/"))
            .map(str::to_owned)
            .collect()
    }
}
fn plan_item(id: &str, source: &str) -> serde_json::Value {
    serde_json::json!({
        "item_id": id, "project": "demo", "kind": "plan", "title": id,
        "state": "in_progress", "source_ref": source, "parent_id": "demo",
    })
}
async fn shelve(
    axum::extract::State(shelf): axum::extract::State<Arc<Shelf>>,
    headers: axum::http::HeaderMap,
    axum::Json(body): axum::Json<serde_json::Value>,
) -> axum::Json<serde_json::Value> {
    shelf.calls.fetch_add(1, Ordering::SeqCst);
    let auth = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let tool = body["params"]["name"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    if tool == "board_accept_handoff" {
        lock(&shelf.accepted_with).push(auth.clone());
    }
    let args = body["params"]["arguments"].clone();
    lock(&shelf.log).push((auth.clone(), tool.clone(), args.clone()));
    let reply = |content: serde_json::Value| {
        axum::Json(serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "result": {"structuredContent": content},
        }))
    };
    let refused = serde_json::json!({"ok": false, "error": {"code": "INVALID"}});
    let generations = shelf.generations.load(Ordering::SeqCst);
    let fencing = args.get("request_id").is_some() || args.get("generation").is_some();
    if matches!(tool.as_str(), "board_upsert_item" | "board_add_event") {
        if !generations && fencing {
            // A board without generations refuses fields it does not know.
            return reply(refused);
        }
        if generations {
            let item = lock(&shelf.items)
                .iter()
                .find(|item| item["item_id"] == args["item_id"])
                .cloned();
            if item.is_some_and(|item| !fence_ok(&item, &auth, &args, false)) {
                return reply(
                    serde_json::json!({"ok": false, "error": {"code": "FENCE_REQUIRED"}}),
                );
            }
        }
    }
    // What is kept on the shelf has no fence (the accept's request id stays).
    let args = if matches!(
        tool.as_str(),
        "board_upsert_item" | "board_add_event" | "board_progress_handoff"
    ) {
        without_fence(args)
    } else {
        args
    };
    let run_ok = |id: &serde_json::Value, fence: &serde_json::Value| {
        lock(&shelf.items).iter().any(|item| {
            item["item_id"] == *id
                && item["handoff"]["state"] == "accepted"
                && fence_ok(item, &auth, fence, true)
        })
    };
    let fence = body["params"]["arguments"].clone();
    match tool.as_str() {
        "board_heartbeat_handoff" if generations => {
            if !run_ok(&args["item_id"], &fence) {
                return reply(refused);
            }
            shelf.heartbeats.fetch_add(1, Ordering::SeqCst);
            reply(serde_json::json!({"ok": true, "changed": true}))
        }
        "board_progress_handoff" if generations => {
            if !run_ok(&args["item_id"], &fence) {
                return reply(refused);
            }
            lock(&shelf.events).push(args);
            reply(serde_json::json!({"ok": true}))
        }
        "board_complete_handoff" if generations => {
            if !run_ok(&args["item_id"], &fence) {
                return reply(refused);
            }
            let mut items = lock(&shelf.items);
            let item = items
                .iter_mut()
                .find(|item| item["item_id"] == args["item_id"])
                .unwrap();
            item["handoff"]["state"] = "completed".into();
            item["state"] = args["outcome"].clone();
            lock(&shelf.events).push(serde_json::json!({
                "item_id": args["item_id"], "kind": "note", "text": "completed",
            }));
            reply(serde_json::json!({"ok": true, "changed": true}))
        }
        "board_list" => {
            let items: Vec<_> = lock(&shelf.items)
                .iter()
                .filter(|item| item["project"] == args["project"])
                .cloned()
                .collect();
            reply(serde_json::json!({"ok": true, "items": items, "events": []}))
        }
        "board_upsert_item" => {
            let mut items = lock(&shelf.items);
            if let Some(parent) = args["parent_id"].as_str()
                && !items.iter().any(|item| item["item_id"] == parent)
            {
                return reply(refused);
            }
            match items
                .iter()
                .position(|item| item["item_id"] == args["item_id"])
            {
                Some(index) => {
                    let before = items[index].clone();
                    for (key, value) in args.as_object().unwrap() {
                        items[index][key] = value.clone();
                    }
                    let changed = items[index] != before;
                    reply(serde_json::json!({"ok": true, "changed": changed}))
                }
                None => {
                    if ["project", "kind", "title", "state"]
                        .iter()
                        .any(|key| args[*key].is_null())
                    {
                        return reply(refused);
                    }
                    items.push(args);
                    reply(serde_json::json!({"ok": true, "changed": true}))
                }
            }
        }
        "board_add_event" => {
            let known = lock(&shelf.items)
                .iter()
                .any(|item| item["item_id"] == args["item_id"]);
            let link_ok = args.get("ref").is_none_or(|link| {
                link.as_str()
                    .is_some_and(|link| link.starts_with("https://") && !link.contains("refused"))
            });
            if !known || !link_ok {
                return reply(refused);
            }
            lock(&shelf.events).push(args);
            reply(serde_json::json!({"ok": true}))
        }
        "board_accept_handoff" => {
            let mut items = lock(&shelf.items);
            let open = items.iter_mut().find(|item| {
                item["item_id"] == args["item_id"]
                    && item["handoff"]["state"] == "requested"
                    && item["handoff"]["request_id"] == args["request_id"]
            });
            match open {
                Some(item) => {
                    item["handoff"]["state"] = "accepted".into();
                    item["state"] = "in_progress".into();
                    if !generations {
                        return reply(serde_json::json!({"ok": true, "changed": true}));
                    }
                    item["handoff"]["accepted_by"] = auth.clone().into();
                    item["handoff"]["generation"] = GENERATION.into();
                    let handoff = item["handoff"].clone();
                    reply(serde_json::json!({"ok": true, "changed": true, "handoff": handoff}))
                }
                None => reply(refused),
            }
        }
        _ => reply(refused),
    }
}
/// A fixture whose listed repository writes to a `Shelf` holding project `demo`.
async fn linked() -> (Fixture, Arc<Shelf>) {
    linked_with(None).await
}
async fn linked_with(git: Option<Arc<dyn GitBranchSource>>) -> (Fixture, Arc<Shelf>) {
    let mut f = fixture_with(false, git).await;
    let shelf = Arc::new(Shelf::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = axum::Router::new()
        .fallback(axum::routing::post(shelve))
        .with_state(shelf.clone());
    let stopping = f.cancel.clone();
    tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move { stopping.cancelled().await })
            .await
            .unwrap();
    });
    f.url = format!("http://{address}/board/mcp");
    f.list_repo();
    shelf.put(serde_json::json!({
        "item_id": "demo", "project": "demo", "kind": "project", "title": "Demo",
        "state": "in_progress",
    }));
    (f, shelf)
}
/// Waits until `item` has `count` notes (a note is the last write of a
/// summary), then until the worker has stopped calling the board.
async fn noted(shelf: &Shelf, item: &str, count: usize) {
    tokio::time::timeout(Duration::from_secs(20), async {
        while shelf.events_of(item, "note").len() < count {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        loop {
            let before = shelf.calls.load(Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(150)).await;
            if shelf.calls.load(Ordering::SeqCst) == before {
                break;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{item} never got {count} notes: {:?}", lock(&shelf.items)));
}
fn named(title: &serde_json::Value, sentence: &str) -> bool {
    regex::Regex::new(&format!(r"^\d\d-\d\d claude: {}$", regex::escape(sentence)))
        .unwrap()
        .is_match(title.as_str().unwrap_or_default())
}

#[tokio::test]
async fn work_goes_under_the_plan_its_summary_names() {
    let (f, shelf) = linked().await;
    // A step that shares the plan's file comes first in the list: the plan wins.
    shelf.put(serde_json::json!({
        "item_id": "demo/plan/a/c1", "project": "demo", "kind": "context", "title": "C1",
        "state": "done", "source_ref": "docs/plan_a.md", "parent_id": "demo",
    }));
    shelf.put(plan_item("demo/plan/a", "docs/plan_a.md"));
    let d = details(21, &f.repo, Some(100));
    f.sync.session_started(&d);
    f.sync.turn_done(
        Some(&d),
        &done(
            21,
            "Fixed the list order. 次: review 計画: docs/plan_a.md 成果: https://github.com/example/repo/pull/1",
        ),
    );
    noted(&shelf, "session/100", 1).await;
    let work = shelf.item("session/100").unwrap();
    assert_eq!(work["parent_id"], "demo/plan/a");
    assert!(named(&work["title"], "Fixed the list order"), "{work}");
    let notes = shelf.events_of("session/100", "note");
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0]["text"], "[完了] Fixed the list order. 次: review");
    assert_eq!(notes[0]["ref"], "https://github.com/example/repo/pull/1");
    assert_eq!(shelf.work_ids(), ["session/100"]);
    assert!(lock(&f.warnings).is_empty(), "{:?}", lock(&f.warnings));
    f.cancel.cancel();
}

#[tokio::test]
async fn work_that_moves_to_another_plan_continues_in_a_new_item() {
    let (f, shelf) = linked().await;
    shelf.put(plan_item("demo/plan/a", "docs/plan_a.md"));
    shelf.put(plan_item("demo/plan/b", "docs/plan_b.md"));
    let d = details(22, &f.repo, Some(100));
    f.sync.session_started(&d);
    f.sync
        .turn_done(Some(&d), &done(22, "Did A. 計画: docs/plan_a.md"));
    f.sync.turn_done(Some(&d), &done(22, "More of it."));
    f.sync
        .turn_done(Some(&d), &done(22, "Did B. 計画: docs\\plan_b.md。"));
    f.sync.session_ended(LiveSessionId(22), "exited");
    noted(&shelf, "session/100/2", 1).await;
    tokio::time::timeout(Duration::from_secs(20), async {
        while shelf.events_of("session/100/2", "session_end").is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let first = shelf.item("session/100").unwrap();
    assert_eq!(first["parent_id"], "demo/plan/a");
    assert_eq!(first["state"], "done");
    assert!(named(&first["title"], "Did A"), "{first}");
    assert_eq!(shelf.events_of("session/100", "note").len(), 2);
    let second = shelf.item("session/100/2").unwrap();
    assert_eq!(second["parent_id"], "demo/plan/b");
    assert_eq!(second["kind"], "task");
    assert_eq!(second["state"], "done");
    assert!(named(&second["title"], "Did B"), "{second}");
    assert_eq!(shelf.events_of("session/100/2", "note").len(), 1);
    assert_eq!(shelf.events_of("session/100/2", "session_end").len(), 1);
    assert!(shelf.events_of("session/100", "session_end").is_empty());
    assert_eq!(shelf.work_ids(), ["session/100", "session/100/2"]);
    f.cancel.cancel();
}

#[tokio::test]
async fn work_without_a_named_plan_stays_unlinked_and_is_named_once() {
    let (f, shelf) = linked().await;
    let d = details(23, &f.repo, Some(100));
    f.sync.session_started(&d);
    f.sync
        .turn_done(Some(&d), &done(23, "Looked around。次は実装"));
    // Words that only look like the tails stay in the note and link nothing.
    f.sync.turn_done(
        Some(&d),
        &done(23, "Second. 成果: tests pass now 計画: next phase"),
    );
    noted(&shelf, "session/100", 2).await;
    let work = shelf.item("session/100").unwrap();
    assert!(work.get("parent_id").is_none(), "{work}");
    assert!(named(&work["title"], "Looked around"), "{work}");
    let notes = shelf.events_of("session/100", "note");
    assert_eq!(notes.len(), 2);
    assert_eq!(
        notes[1]["text"],
        "[完了] Second. 成果: tests pass now 計画: next phase"
    );
    assert!(notes[1].get("ref").is_none());
    assert_eq!(shelf.work_ids(), ["session/100"]);
    f.cancel.cancel();
}

#[tokio::test]
async fn a_plan_file_without_an_item_gets_one_but_a_mistyped_path_does_not() {
    let (f, shelf) = linked().await;
    std::fs::create_dir_all(f.repo.join("docs")).unwrap();
    std::fs::write(
        f.repo.join("docs").join("plan_new.md"),
        "---\ntype: plan\ntitle: not this\n---\n\n# [計画] New plan title\n\nbody stays here\n",
    )
    .unwrap();
    std::fs::write(f.repo.join("docs").join("notes.txt"), "# Not a plan\n").unwrap();
    let d = details(24, &f.repo, Some(100));
    f.sync.session_started(&d);
    f.sync
        .turn_done(Some(&d), &done(24, "Started it. 計画: docs/plan_new.md"));
    noted(&shelf, "session/100", 1).await;
    let plan = shelf.item("plan/demo/docs/plan_new.md").unwrap();
    assert_eq!(plan["kind"], "plan");
    assert_eq!(plan["title"], "New plan title");
    assert_eq!(plan["source_ref"], "docs/plan_new.md");
    assert_eq!(plan["parent_id"], "demo");
    assert_eq!(
        shelf.item("session/100").unwrap()["parent_id"],
        "plan/demo/docs/plan_new.md"
    );
    // The same file written in full is the same plan: no second item.
    let full = f.repo.join("docs").join("plan_new.md");
    let again = details(25, &f.repo, Some(101));
    f.sync.session_started(&again);
    f.sync.turn_done(
        Some(&again),
        &done(25, &format!("Went on. 計画: {}", full.display())),
    );
    // A path that is not there, and a file that is not Markdown, create nothing.
    let other = details(26, &f.repo, Some(102));
    f.sync.session_started(&other);
    f.sync
        .turn_done(Some(&other), &done(26, "Typo. 計画: docs/plan_mising.md"));
    f.sync
        .turn_done(Some(&other), &done(26, "Text. 計画: docs/notes.txt"));
    noted(&shelf, "session/101", 1).await;
    noted(&shelf, "session/102", 2).await;
    assert_eq!(
        shelf.item("session/101").unwrap()["parent_id"],
        "plan/demo/docs/plan_new.md"
    );
    assert!(
        shelf.item("session/102/2").is_none(),
        "work under no plan is not split"
    );
    assert!(
        shelf
            .item("session/102")
            .unwrap()
            .get("parent_id")
            .is_none()
    );
    let plans = lock(&shelf.items)
        .iter()
        .filter(|item| item["kind"] == "plan")
        .count();
    assert_eq!(plans, 1);
    let sent = serde_json::to_string(&*lock(&shelf.items)).unwrap()
        + &serde_json::to_string(&*lock(&shelf.events)).unwrap();
    assert!(
        !sent.contains("body stays here"),
        "file contents never leave"
    );
    f.cancel.cancel();
}

#[tokio::test]
async fn a_link_the_board_refuses_does_not_cost_the_note() {
    let (f, shelf) = linked().await;
    // The owner listed this place, so the Hub passes the link on and the
    // board is the one that refuses it.
    f.write_settings(
        &f.url,
        serde_json::json!([{
            "path": f.repo,
            "project": "demo",
            "link_prefixes": [TEST_REPOSITORY, "https://github.com/example/refused"],
        }]),
    );
    let d = details(27, &f.repo, Some(100));
    f.sync.session_started(&d);
    f.sync.turn_done(
        Some(&d),
        &done(27, "Opened it. 成果: https://github.com/example/refused/1"),
    );
    f.sync.turn_done(
        Some(&d),
        &done(
            27,
            "Plain link. 成果: http://github.com/example/repo/pull/2",
        ),
    );
    f.sync.turn_done(
        Some(&d),
        &done(27, "Unknown host. 成果: https://evil.example.test/p09"),
    );
    noted(&shelf, "session/100", 3).await;
    let notes = shelf.events_of("session/100", "note");
    assert_eq!(notes.len(), 3);
    assert_eq!(notes[0]["text"], "[完了] Opened it.");
    assert!(notes[0].get("ref").is_none());
    assert_eq!(
        notes[1]["text"],
        "[完了] Plain link. 成果: http://github.com/example/repo/pull/2"
    );
    assert!(notes[1].get("ref").is_none());
    assert_eq!(
        notes[2]["text"],
        "[完了] Unknown host. 成果: https://evil.example.test/p09"
    );
    assert!(notes[2].get("ref").is_none());
    f.cancel.cancel();
}

#[tokio::test]
async fn after_a_hub_restart_named_work_is_continued_not_reset() {
    let (f, shelf) = linked().await;
    shelf.put(plan_item("demo/plan/a", "docs/plan_a.md"));
    shelf.put(plan_item("demo/plan/b", "docs/plan_b.md"));
    // What an earlier Hub left: two pieces, both named, the second still open.
    shelf.put(serde_json::json!({
        "item_id": "session/100", "project": "demo", "kind": "task",
        "title": "01-02 claude: Earlier", "state": "done", "parent_id": "demo/plan/a",
    }));
    shelf.put(serde_json::json!({
        "item_id": "session/100/2", "project": "demo", "kind": "task",
        "title": "01-02 claude: Later", "state": "in_progress", "parent_id": "demo/plan/b",
    }));
    let d = details(28, &f.repo, Some(100));
    f.sync
        .turn_done(Some(&d), &done(28, "More B. 計画: docs/plan_b.md"));
    noted(&shelf, "session/100/2", 1).await;
    assert_eq!(
        shelf.item("session/100/2").unwrap()["title"],
        "01-02 claude: Later"
    );
    assert_eq!(shelf.item("session/100").unwrap()["state"], "done");
    assert_eq!(shelf.events_of("session/100/2", "note").len(), 1);
    assert!(shelf.events_of("session/100/2", "session_start").is_empty());
    assert!(shelf.events_of("session/100", "session_start").is_empty());
    f.sync
        .turn_done(Some(&d), &done(28, "Back to A. 計画: docs/plan_a.md"));
    noted(&shelf, "session/100/3", 1).await;
    let third = shelf.item("session/100/3").unwrap_or_else(|| {
        panic!(
            "no third piece: {:?} / {:?}",
            lock(&shelf.items),
            lock(&f.warnings)
        )
    });
    assert_eq!(third["parent_id"], "demo/plan/a");
    assert!(named(&third["title"], "Back to A"), "{third}");
    assert_eq!(shelf.item("session/100/2").unwrap()["state"], "done");
    f.cancel.cancel();
}

#[test]
fn declared_plans_are_kept_as_the_board_keeps_a_reference() {
    let root = Path::new(if cfg!(windows) {
        "C:\\work\\repo"
    } else {
        "/work/repo"
    });
    let full = if cfg!(windows) {
        "c:\\WORK\\repo\\docs\\plan_x.md"
    } else {
        "/work/repo/docs/plan_x.md"
    };
    assert_eq!(
        plan_ref("docs/plan_x.md", root).as_deref(),
        Some("docs/plan_x.md")
    );
    assert_eq!(
        plan_ref("`./docs\\plan_x.md`。", root).as_deref(),
        Some("docs/plan_x.md")
    );
    assert_eq!(plan_ref(full, root).as_deref(), Some("docs/plan_x.md"));
    assert_eq!(
        plan_ref("https://github.com/example/repo/issues/3.", root).as_deref(),
        Some("https://github.com/example/repo/issues/3")
    );
    for refused in [
        "../outside.md",
        "docs/../../outside.md",
        "/etc/plan.md",
        "~/plan.md",
        "D:\\elsewhere\\plan.md",
        "http://github.com/example/repo/issues/3",
        "https://evil.example.test/p09",
        "https://user:pw@example.com/issues/3",
        // A query or fragment can carry a secret, and the link is cut out of
        // the text before the text is masked.
        "https://github.com/example/repo/issues/3?token=abc",
        "https://github.com/example/repo/issues/3#access",
        "docs//plan.md",
    ] {
        assert_eq!(plan_ref(refused, root), None, "{refused}");
    }
    // A URL holding something `mask_secrets` hides is not sent as a link, and the
    // outcome stays in the (masked) note text instead.
    let secret_url = format!(
        "https://github.com/example/repo/pull/{}{}",
        "ghp_",
        "a".repeat(24)
    );
    assert_eq!(plan_ref(&secret_url, root), None);
    let found = tails(&format!("Done. 成果: {secret_url}"), root);
    assert_eq!(found.outcome, None);
    assert!(found.rest.contains("成果"), "{}", found.rest);
    // A link cut short with an ellipsis ("…") is not a link: it would open a page
    // that does not exist. It stays in the note text too.
    let cut = "https://github.com/example/repo/commit/a57f7…";
    assert_eq!(plan_ref(cut, root), None);
    let found = tails(&format!("Done. 成果: {cut}"), root);
    assert_eq!(found.outcome, None);
    assert!(found.rest.contains(cut), "{}", found.rest);
    assert_eq!(
        plan_item_id("demo", "docs/plan_x.md"),
        "plan/demo/docs/plan_x.md"
    );
    let other = plan_item_id("demo", "docs/計画.md");
    assert!(
        other.starts_with("plan/demo/docs/--.md-") && other.len() <= 128,
        "{other}"
    );
    assert!(
        other
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._/-".contains(c))
    );
    assert_ne!(other, plan_item_id("demo", "docs/作業.md"));
}

#[test]
fn audit_c8_work_title_hides_a_secret_before_cutting_and_links_use_the_outbound_mask() {
    let token = format!("{}{}", "npm_", "a1B2c3D4".repeat(4));
    let summary = format!("{} {token} done.", "x".repeat(70));
    let title = work_title("11-11", "claude", &summary).unwrap();
    assert!(!title.contains("npm_"), "{title}");
    assert!(title.contains("***"), "{title}");
    // `mask_secrets` does not know this prefix, the outbound mask does.
    let url = format!("https://github.com/example/repo/pull/{token}");
    assert!(!https_ok(&url));
}

#[test]
fn audit_c7_review_long_hex_passes_the_mask_only_as_a_commit_page_id() {
    let hex64 = "0a1b2c3d4e5f6071".repeat(4);
    let hex40 = "0a1b2c3d4e5f60718293a4b5c6d7e8f901234567";
    for word in ["commit", "commits", "tree", "blob"] {
        let url = format!("https://github.com/example/repo/{word}/{hex64}");
        assert!(https_ok(&url), "{url}");
    }
    assert!(https_ok(&format!(
        "https://github.com/example/repo/commit/{hex40}"
    )));
    // The same digits in any other place may be a key, and the outbound mask
    // still decides.
    for url in [
        format!("https://github.com/example/repo/pull/{hex64}"),
        format!("https://github.com/example/{hex64}/commit/abc1234"),
        format!("https://github.com/example/repo/{hex64}"),
    ] {
        assert!(!https_ok(&url), "{url}");
    }
}

#[test]
fn work_titles_are_one_clean_line_with_the_first_sentence() {
    assert_eq!(
        first_sentence("看板を直しました。変更: a.rs。"),
        "看板を直しました"
    );
    assert_eq!(
        first_sentence("\n  Fixed v1.2 parsing. More.\nsecond line"),
        "Fixed v1.2 parsing"
    );
    assert_eq!(first_sentence("no stop here"), "no stop here");
    assert_eq!(first_sentence(""), "");
    assert_eq!(
        work_title("11-11", "", "tab\there\u{200b} now").as_deref(),
        Some("11-11 AI: tab here now")
    );
    assert_eq!(work_title("11-11", "claude", "  \n"), None);
    let long = work_title("11-11", "claude", &"あ".repeat(300)).unwrap();
    assert!(
        long.chars().count() <= TITLE_MAX && long.ends_with('…'),
        "{long}"
    );
}

/// Answers `commit_page` from a table and keeps what it was asked.
struct Pages {
    known: Vec<(&'static str, &'static str)>,
    asked: Mutex<Vec<String>>,
}
impl GitBranchSource for Pages {
    fn branch<'a>(&'a self, _cwd: &'a str) -> CoreFuture<'a, String> {
        Box::pin(async { String::new() })
    }
    fn changes<'a>(&'a self, _cwd: &'a str) -> CoreFuture<'a, (i64, i64, i64)> {
        Box::pin(async { (0, 0, 0) })
    }
    fn project<'a>(&'a self, _cwd: &'a str) -> CoreFuture<'a, Option<String>> {
        Box::pin(async { None })
    }
    fn commit_page<'a>(
        &'a self,
        _cwd: &'a str,
        revision: &'a str,
    ) -> CoreFuture<'a, Option<String>> {
        Box::pin(async move {
            lock(&self.asked).push(revision.to_owned());
            self.known
                .iter()
                .find(|(hash, _)| *hash == revision)
                .map(|(_, page)| (*page).to_owned())
        })
    }
}

#[tokio::test]
async fn a_commit_the_summary_names_becomes_the_link_when_it_is_pushed() {
    const PAGE: &str =
        "https://github.com/example/repo/commit/0a1b2c3d4e5f60718293a4b5c6d7e8f901234567";
    let pages = Arc::new(Pages {
        known: vec![
            ("0a1b2c3d", PAGE),
            (
                "feedc0de",
                "https://github.com/example/repo/commit/feedc0de?token=synthetic",
            ),
        ],
        asked: Mutex::default(),
    });
    let (f, shelf) = linked_with(Some(pages.clone())).await;
    let d = details(40, &f.repo, Some(300));
    f.sync.session_started(&d);
    let turn = |text: &str| f.sync.turn_done(Some(&d), &done(40, text));
    // Named in the text, Japanese on both sides, and pushed: linked.
    turn("直しをコミット0a1b2c3dとして push しました。");
    // Not pushed (Git has no page for it): the note goes out without a link.
    turn("Saved it as 1234abcd, not pushed yet.");
    // A link the summary gives itself is used, and Git is not asked.
    turn("Done in 0a1b2c3d. 成果: https://github.com/example/repo/pull/7");
    // Digits only (a date, a count) and short words are not hashes.
    turn("Checked 20261112 and 1536 items, see abc12.");
    // A page that could not be a board link is not used.
    turn("Pushed feedc0de.");
    // The first pushed one of several wins; a repeat is asked once.
    turn("Tried 1234abcd and 1234abcd, then 0a1b2c3d.");
    noted(&shelf, "session/300", 6).await;
    let links: Vec<serde_json::Value> = shelf
        .events_of("session/300", "note")
        .iter()
        .map(|note| note.get("ref").cloned().unwrap_or(serde_json::Value::Null))
        .collect();
    assert_eq!(
        links,
        vec![
            serde_json::json!(PAGE),
            serde_json::Value::Null,
            serde_json::json!("https://github.com/example/repo/pull/7"),
            serde_json::Value::Null,
            serde_json::Value::Null,
            serde_json::json!(PAGE),
        ]
    );
    assert_eq!(
        *lock(&pages.asked),
        ["0a1b2c3d", "1234abcd", "feedc0de", "1234abcd", "0a1b2c3d"]
    );
    f.cancel.cancel();
}

#[test]
fn links_must_lie_under_a_repository_the_owner_named() {
    let root = Path::new(if cfg!(windows) {
        "C:\\work\\repo"
    } else {
        "/work/repo"
    });
    let own = [TEST_REPOSITORY.to_owned()];
    for good in [
        "https://github.com/example/repo",
        "https://github.com/example/repo/pull/7",
        "https://github.com/Example/Repo/issues/1",
    ] {
        let found = tails_for(&format!("Done. 成果: {good}"), root, None, &own);
        assert_eq!(found.outcome.as_deref(), Some(good), "{good}");
    }
    // The hosting sites are many people's: the host name alone proves nothing.
    for other in [
        "https://github.com/attacker/repo/releases/tag/v1",
        "https://gist.github.com/attacker/0123456789abcdef",
        "https://github.com/example/repo-evil/pull/1",
        "https://github.com/example/repository",
        "https://github.com/example/repo/../../attacker/x",
        "https://github.com/example/repo/%2e%2e/%2e%2e/attacker/x",
        "https://gitlab.com/example/repo/pull/1",
        "https://bitbucket.org/example/repo/pull/1",
        "https://codeberg.org/example/repo/pull/1",
    ] {
        let found = tails_for(&format!("Done. 成果: {other}"), root, None, &own);
        assert_eq!(found.outcome, None, "{other}");
        assert!(found.rest.contains(other), "{other}: {}", found.rest);
        assert_eq!(plan_ref_for(other, root, None, &own), None, "{other}");
        assert_eq!(
            tails_for(&format!("Done. 成果: {other}"), root, None, &[]).outcome,
            None,
            "{other} with no repository named"
        );
    }
    // The owner can name another place, and the board itself is always its own.
    let listed = ["https://gitlab.com/example/repo".to_owned()];
    assert!(
        tails_for(
            "Done. 成果: https://gitlab.com/example/repo/-/merge_requests/1",
            root,
            None,
            &listed
        )
        .outcome
        .is_some()
    );
    assert!(
        tails_for(
            "Done. 成果: https://board.example.test/items/1",
            root,
            Some("https://board.example.test/board/mcp"),
            &[]
        )
        .outcome
        .is_some()
    );
}

/// Answers only `origin_page`.
struct Origin(&'static str);
impl GitBranchSource for Origin {
    fn branch<'a>(&'a self, _cwd: &'a str) -> CoreFuture<'a, String> {
        Box::pin(async { String::new() })
    }
    fn changes<'a>(&'a self, _cwd: &'a str) -> CoreFuture<'a, (i64, i64, i64)> {
        Box::pin(async { (0, 0, 0) })
    }
    fn project<'a>(&'a self, _cwd: &'a str) -> CoreFuture<'a, Option<String>> {
        Box::pin(async { None })
    }
    fn origin_page<'a>(&'a self, _cwd: &'a str) -> CoreFuture<'a, Option<String>> {
        Box::pin(async move { Some(self.0.to_owned()) })
    }
}
#[tokio::test]
async fn a_summary_link_reaches_the_board_only_under_the_repositorys_own_origin() {
    let (f, shelf) =
        linked_with(Some(Arc::new(Origin("https://github.com/example/derived")))).await;
    // The settings name no extra places: only `origin` (and the board) count.
    f.write_settings(
        &f.url,
        serde_json::json!([{"path": f.repo, "project": "demo"}]),
    );
    let d = details(42, &f.repo, Some(302));
    f.sync.session_started(&d);
    f.sync.turn_done(
        Some(&d),
        &done(42, "Mine. 成果: https://github.com/example/derived/pull/3"),
    );
    f.sync.turn_done(
        Some(&d),
        &done(
            42,
            "Theirs. 成果: https://github.com/attacker/payload/releases/1",
        ),
    );
    noted(&shelf, "session/302", 2).await;
    let notes = shelf.events_of("session/302", "note");
    assert_eq!(notes[0]["ref"], "https://github.com/example/derived/pull/3");
    assert!(notes[1].get("ref").is_none());
    assert!(
        notes[1]["text"]
            .as_str()
            .unwrap()
            .contains("https://github.com/attacker/payload/releases/1")
    );
    f.cancel.cancel();
}

#[tokio::test]
async fn without_a_git_reader_a_named_commit_adds_no_link() {
    let (f, shelf) = linked().await;
    let d = details(41, &f.repo, Some(301));
    f.sync.session_started(&d);
    f.sync.turn_done(Some(&d), &done(41, "Pushed 0a1b2c3d."));
    noted(&shelf, "session/301", 1).await;
    assert!(
        shelf.events_of("session/301", "note")[0]
            .get("ref")
            .is_none()
    );
    f.cancel.cancel();
}

#[test]
fn commit_hashes_are_hex_words_with_a_letter_at_most_three_in_order() {
    assert_eq!(
        commit_hashes("コミット0a1b2c3dを push、（9ad0f94b、push なし）と fc8b2633 と ad0a730e"),
        ["0a1b2c3d", "9ad0f94b", "fc8b2633"]
    );
    assert_eq!(
        commit_hashes("20261112 1234567 abc12 ABCDEF12 xyz0a1b2c3d 0a1b2c3d_x"),
        [""; 0]
    );
    assert_eq!(
        commit_hashes(
            "0a1b2c3d4e5f60718293a4b5c6d7e8f901234567 and 0a1b2c3d4e5f60718293a4b5c6d7e8f9012345678"
        ),
        ["0a1b2c3d4e5f60718293a4b5c6d7e8f901234567"]
    );
}

// ---- Work the board's owner handed over. ----

fn handed_item(id: &str, request: &str, state: &str) -> serde_json::Value {
    serde_json::json!({
        "item_id": id, "project": "demo", "kind": "task", "title": "Check the closing price",
        "state": "planned",
        "handoff": {"state": state, "request_id": request, "requested_at": 1_700_000_000_000u64},
    })
}
fn started_for(id: i64, cwd: &Path, db: i64, start_request: &str) -> SessionDetails {
    let mut d = details(id, cwd, Some(db));
    d.snapshot.client_request_id = start_request.into();
    d
}

#[tokio::test]
async fn handed_over_work_is_listed_with_the_folder_to_start_in() {
    let (f, shelf) = linked().await;
    shelf.put(handed_item(
        "backlog/1",
        "REQ-20260102-0a0b0c0d",
        "requested",
    ));
    shelf.put(handed_item(
        "backlog/2",
        "REQ-20260102-11111111",
        "accepted",
    ));
    shelf.put(serde_json::json!({
        "item_id": "backlog/3", "project": "demo", "kind": "task", "title": "Not handed over",
        "state": "planned", "handoff": null,
    }));
    shelf.put(serde_json::json!({
        "item_id": "other/1", "project": "elsewhere", "kind": "task", "title": "Another project",
        "state": "planned", "handoff": {"state": "requested", "request_id": "REQ-20260102-22222222"},
    }));
    let work = f.sync.handed_work().await;
    assert_eq!(
        work,
        [HandedWork {
            project: "demo".into(),
            item_id: "backlog/1".into(),
            request_id: "REQ-20260102-0a0b0c0d".into(),
            title: "Check the closing price".into(),
            requested_at: Some(1_700_000_000_000),
            folder: f.repo.clone(),
            to: None,
        }]
    );
    assert!(lock(&f.warnings).is_empty(), "{:?}", lock(&f.warnings));
    f.cancel.cancel();
}

#[tokio::test]
async fn without_settings_no_handed_over_work_is_asked_for() {
    let f = fixture(false).await;
    assert!(f.sync.handed_work().await.is_empty());
    assert_eq!(f.board.calls.load(Ordering::SeqCst), 0);
    f.cancel.cancel();
}

#[tokio::test]
async fn a_session_started_for_handed_over_work_takes_it_and_writes_onto_it() {
    let (f, shelf) = linked().await;
    shelf.put(handed_item(
        "backlog/1",
        "REQ-20260102-0a0b0c0d",
        "requested",
    ));
    let work = f.sync.handed_work().await.remove(0);
    f.sync.claim("start-1", &work);
    let d = started_for(31, &f.repo, 300, "start-1");
    f.sync.session_started(&d);
    shelf.put(plan_item("demo/plan/a", "docs/plan_a.md"));
    f.sync
        .turn_done(Some(&d), &done(31, "Looked the price up. 次: none"));
    // Naming a plan does not move handed-over work away from where the owner put it.
    f.sync
        .turn_done(Some(&d), &done(31, "Wrote it down. 計画: docs/plan_a.md"));
    noted(&shelf, "backlog/1", 2).await;
    assert!(shelf.item("backlog/1").unwrap()["parent_id"].is_null());
    let item = shelf.item("backlog/1").unwrap();
    assert_eq!(item["handoff"]["state"], "accepted");
    assert_eq!(item["state"], "in_progress");
    assert_eq!(
        item["title"], "Check the closing price",
        "the owner's title stays"
    );
    let starts = shelf.events_of("backlog/1", "session_start");
    assert_eq!(starts.len(), 1, "{starts:?}");
    assert!(
        starts[0]["text"]
            .as_str()
            .unwrap()
            .contains("REQ-20260102-0a0b0c0d"),
        "{starts:?}"
    );
    assert!(shelf.work_ids().is_empty(), "{:?}", shelf.work_ids());
    f.sync.session_ended(LiveSessionId(31), "exited");
    tokio::time::timeout(Duration::from_secs(20), async {
        while shelf.events_of("backlog/1", "session_end").is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(shelf.item("backlog/1").unwrap()["state"], "done");
    // The start request is used once: a later session with the same one is ordinary.
    let again = started_for(32, &f.repo, 301, "start-1");
    f.sync.session_started(&again);
    f.sync.turn_done(Some(&again), &done(32, "Other work."));
    noted(&shelf, "session/301", 1).await;
    assert!(lock(&f.warnings).is_empty(), "{:?}", lock(&f.warnings));
    f.cancel.cancel();
}

#[tokio::test]
async fn a_request_someone_else_took_leaves_the_session_an_ordinary_one() {
    let (f, shelf) = linked().await;
    shelf.put(handed_item(
        "backlog/1",
        "REQ-20260102-0a0b0c0d",
        "requested",
    ));
    let work = f.sync.handed_work().await.remove(0);
    f.sync.claim("start-2", &work);
    // Another machine takes it first.
    lock(&shelf.items)
        .iter_mut()
        .find(|item| item["item_id"] == "backlog/1")
        .unwrap()["handoff"]["state"] = "accepted".into();
    let d = started_for(33, &f.repo, 302, "start-2");
    f.sync.session_started(&d);
    f.sync
        .turn_done(Some(&d), &done(33, "Did the work anyway."));
    noted(&shelf, "session/302", 1).await;
    assert_eq!(shelf.work_ids(), ["session/302"]);
    assert_eq!(shelf.item("backlog/1").unwrap()["state"], "planned");
    assert!(shelf.events_of("backlog/1", "session_start").is_empty());
    assert!(shelf.events_of("backlog/1", "note").is_empty());
    f.cancel.cancel();
}

#[tokio::test]
async fn a_start_for_another_project_does_not_take_the_work() {
    let (f, shelf) = linked().await;
    shelf.put(handed_item(
        "backlog/1",
        "REQ-20260102-0a0b0c0d",
        "requested",
    ));
    let mut work = f.sync.handed_work().await.remove(0);
    work.project = "elsewhere".into();
    f.sync.claim("start-3", &work);
    let d = started_for(34, &f.repo, 303, "start-3");
    f.sync.session_started(&d);
    f.sync.turn_done(Some(&d), &done(34, "Unrelated work."));
    noted(&shelf, "session/303", 1).await;
    assert_eq!(
        shelf.item("backlog/1").unwrap()["handoff"]["state"],
        "requested"
    );
    f.cancel.cancel();
}

fn start_request(body: serde_json::Value) -> crate::hub::http::Request {
    crate::hub::http::Request {
        method: "POST".into(),
        path: "/api/spawn".into(),
        body: body.to_string().into_bytes(),
        ..Default::default()
    }
}
async fn claimed(f: &Fixture, body: serde_json::Value) -> Result<Option<String>, (u16, String)> {
    crate::hub::spawn_routes::claim_handoff(Some(&f.sync), &start_request(body))
        .await
        .map_err(|response| {
            let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
            (response.status, body["error"].as_str().unwrap().to_owned())
        })
}

#[tokio::test]
async fn a_start_is_tied_to_handed_over_work_only_when_the_board_and_the_folder_agree() {
    let (f, shelf) = linked().await;
    shelf.put(handed_item(
        "backlog/1",
        "REQ-20260102-0a0b0c0d",
        "requested",
    ));
    let named = serde_json::json!({"item_id": "backlog/1", "request_id": "REQ-20260102-0a0b0c0d"});
    let inside_repo = f.repo.join("src");
    // An ordinary start names no work and asks the board nothing.
    let calls = shelf.calls.load(Ordering::SeqCst);
    assert_eq!(
        claimed(
            &f,
            serde_json::json!({"client_request_id": "spawn-1", "cwd": f.repo})
        )
        .await,
        Ok(None)
    );
    assert_eq!(shelf.calls.load(Ordering::SeqCst), calls);
    for (body, refusal) in [
        (
            serde_json::json!({"cwd": f.repo, "board_handoff": named}),
            (400, "board_handoff_invalid"),
        ),
        (
            serde_json::json!({"client_request_id": "spawn-1", "cwd": f.repo,
                "board_handoff": {"item_id": "backlog/1", "request_id": "REQ-20260102-ffffffff"}}),
            (409, "board_handoff_gone"),
        ),
        (
            serde_json::json!({"client_request_id": "spawn-1", "cwd": f.root.path(), "board_handoff": named}),
            (400, "board_handoff_folder"),
        ),
        (
            serde_json::json!({"client_request_id": "spawn-1", "cwd": "", "board_handoff": named}),
            (400, "board_handoff_folder"),
        ),
    ] {
        let refused = claimed(&f, body.clone()).await.unwrap_err();
        assert_eq!((refused.0, refused.1.as_str()), refusal, "{body}");
    }
    assert_eq!(
        claimed(
            &f,
            serde_json::json!({"client_request_id": "spawn-1", "cwd": inside_repo, "board_handoff": named}),
        )
        .await,
        Ok(Some("spawn-1".into()))
    );
    // The session that registers with that start takes the work.
    let d = started_for(41, &f.repo, 400, "spawn-1");
    f.sync.session_started(&d);
    f.sync.turn_done(Some(&d), &done(41, "Done."));
    noted(&shelf, "backlog/1", 1).await;
    assert_eq!(
        shelf.item("backlog/1").unwrap()["handoff"]["state"],
        "accepted"
    );
    // Without a board the start is refused, not started as something else.
    let refused = crate::hub::spawn_routes::claim_handoff(
        None,
        &start_request(serde_json::json!({"client_request_id": "spawn-2", "cwd": f.repo, "board_handoff": named})),
    )
    .await
    .unwrap_err();
    assert_eq!(refused.status, 503);
    f.cancel.cancel();
}

// ---- `local_taker` in board.json: the Hub takes nothing by itself. ----
//
// Taking work from the board without a person is done by the picker of Many
// Iris. The Hub keeps the section readable and uses its `key_file` for the
// work a person starts from the list.

impl Fixture {
    /// board.json with a `local_taker` section holding only the writer key for
    /// `local-claude`.
    fn list_repo_with_local_claude_key(&self) {
        let key = self.root.path().join("local-claude.key");
        std::fs::write(&key, "synthetic-local-claude-key-0123456789\n").unwrap();
        self.write_local_taker(serde_json::json!({"key_file": key}));
    }
    fn write_local_taker(&self, section: serde_json::Value) {
        let settings = serde_json::json!({
            "schema_version": 1,
            "url": self.url,
            "key_file": self.root.path().join("writer.key"),
            "repos": [{"path": self.repo, "project": "demo"}],
            "local_taker": section,
        });
        std::fs::write(self.root.path().join(FILE_NAME), settings.to_string()).unwrap();
    }
}

fn routed_to_local_claude(shelf: &Shelf) {
    let mut item = handed_item("backlog/4", "REQ-20261207-00000004", "requested");
    item["handoff"]["to"] = "local-claude".into();
    shelf.put(item);
}

/// A board.json written for the Hub that took work by itself, with the items
/// the picker of Many Iris adds to the same section (`repo_roots`) and one
/// nobody knows yet.
#[tokio::test]
async fn an_old_local_taker_section_with_every_item_is_read_not_refused() {
    let (f, shelf) = linked().await;
    shelf.put(handed_item(
        "backlog/1",
        "REQ-20261207-00000001",
        "requested",
    ));
    routed_to_local_claude(&shelf);
    let key = f.root.path().join("local-claude.key");
    std::fs::write(&key, "synthetic-local-claude-key-0123456789\n").unwrap();
    f.write_local_taker(serde_json::json!({
        "key_file": key,
        "env_file": f.root.path().join("claude.env"),
        "interval_secs": 300,
        "timeout_secs": 1800,
        "max_runs_per_day": 6,
        "permission_mode": "acceptEdits",
        "repo_roots": [f.root.path().join("repos")],
        "a_future_item": {"nested": [1, 2, 3]},
    }));
    let ids = f
        .sync
        .handed_work()
        .await
        .into_iter()
        .map(|work| work.item_id)
        .collect::<Vec<_>>();
    // The board settings were read (no "board settings invalid"), and the key
    // for `local-claude` is still known: its request is listed.
    assert_eq!(ids, ["backlog/1", "backlog/4"]);
    assert!(lock(&f.warnings).is_empty(), "{:?}", lock(&f.warnings));
    // The session's own writes still go out.
    f.sync.session_started(&details(81, &f.repo, Some(810)));
    until("the session's item", || {
        lock(&shelf.log)
            .iter()
            .any(|(_, tool, _)| tool == "board_upsert_item")
    })
    .await;
    assert!(lock(&f.warnings).is_empty(), "{:?}", lock(&f.warnings));
    f.cancel.cancel();
}

#[tokio::test]
async fn a_local_taker_section_without_a_usable_key_lists_no_local_claude_work_and_stops_nothing() {
    let (f, shelf) = linked().await;
    shelf.put(handed_item(
        "backlog/1",
        "REQ-20261207-00000001",
        "requested",
    ));
    routed_to_local_claude(&shelf);
    let ids = |work: Vec<HandedWork>| work.into_iter().map(|w| w.item_id).collect::<Vec<_>>();
    // The picker's items only: no key for this Hub to take with.
    f.write_local_taker(serde_json::json!({"env_file": "claude.env", "repo_roots": ["C:/work"]}));
    assert_eq!(ids(f.sync.handed_work().await), ["backlog/1"]);
    // A key this Hub cannot use (relative, or not a string) is not an error.
    f.write_local_taker(serde_json::json!({"key_file": "relative.key"}));
    assert_eq!(ids(f.sync.handed_work().await), ["backlog/1"]);
    f.write_local_taker(serde_json::json!({"key_file": 7}));
    assert_eq!(ids(f.sync.handed_work().await), ["backlog/1"]);
    f.write_local_taker(serde_json::json!(null));
    assert_eq!(ids(f.sync.handed_work().await), ["backlog/1"]);
    assert!(lock(&f.warnings).is_empty(), "{:?}", lock(&f.warnings));
    f.cancel.cancel();
}

#[tokio::test]
async fn the_hub_says_once_at_start_that_it_takes_no_work_by_itself() {
    let said = |f: &Fixture| lock(&f.warnings).clone();
    let f = fixture(false).await;
    f.list_repo();
    f.sync.note_unused_local_taker();
    assert!(said(&f).is_empty(), "no local_taker, nothing to say");
    f.list_repo_with_local_claude_key();
    f.sync.note_unused_local_taker();
    let lines = said(&f);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("board sync: board.json has local_taker"));
    assert!(lines[0].contains("does not take work from the board by itself"));
    assert!(lines[0].contains("picker of Many Iris"));
    assert!(!lines[0].contains("synthetic-local-claude-key"));
    f.cancel.cancel();
    // A trial runtime does not touch the board, so it says nothing.
    let trial = fixture(true).await;
    trial.list_repo_with_local_claude_key();
    trial.sync.note_unused_local_taker();
    assert!(said(&trial).is_empty());
    trial.cancel.cancel();
}

// ---- The Hub's list follows the board's destinations. ----

#[tokio::test]
async fn the_list_shows_only_requests_this_machine_can_take() {
    let (f, shelf) = linked().await;
    let routed = |id: &str, request: &str, to: Option<&str>| {
        let mut item = handed_item(id, request, "requested");
        if let Some(to) = to {
            item["handoff"]["to"] = to.into();
        }
        shelf.put(item);
    };
    routed("backlog/1", "REQ-20261115-00000001", None);
    routed("backlog/2", "REQ-20261115-00000002", Some("devin"));
    routed("backlog/3", "REQ-20261115-00000003", Some("hold"));
    routed("backlog/4", "REQ-20261115-00000004", Some("local-claude"));
    let ids = |work: Vec<HandedWork>| work.into_iter().map(|w| w.item_id).collect::<Vec<_>>();
    // Without a key in local_taker this machine cannot take for local-claude.
    assert_eq!(ids(f.sync.handed_work().await), ["backlog/1"]);
    f.list_repo_with_local_claude_key();
    let work = f.sync.handed_work().await;
    assert_eq!(ids(work.clone()), ["backlog/1", "backlog/4"]);
    assert_eq!(work[1].to.as_deref(), Some("local-claude"));
    f.cancel.cancel();
}

#[tokio::test]
async fn a_request_for_local_claude_started_from_the_list_is_taken_with_its_key() {
    let (f, shelf) = linked().await;
    f.list_repo_with_local_claude_key();
    let mut item = handed_item("backlog/1", "REQ-20261115-0a0b0c0d", "requested");
    item["handoff"]["to"] = "local-claude".into();
    shelf.put(item);
    let mut plain = handed_item("backlog/2", "REQ-20261115-11111111", "requested");
    plain["title"] = "Another piece".into();
    shelf.put(plain);
    let work = f.sync.handed_work().await;
    f.sync.claim("start-1", &work[0]);
    f.sync.claim("start-2", &work[1]);
    let first = started_for(51, &f.repo, 500, "start-1");
    f.sync.session_started(&first);
    let second = started_for(52, &f.repo, 501, "start-2");
    f.sync.session_started(&second);
    tokio::time::timeout(Duration::from_secs(20), async {
        while lock(&shelf.accepted_with).len() < 2 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        *lock(&shelf.accepted_with),
        [
            "Bearer synthetic-local-claude-key-0123456789".to_owned(),
            format!("Bearer {KEY}"),
        ]
    );
    assert_eq!(
        shelf.item("backlog/1").unwrap()["handoff"]["state"],
        "accepted"
    );
    f.cancel.cancel();
}

// ---- A board with safe resumption: work taken is written as the run. ----

async fn until(what: &str, done: impl Fn() -> bool) {
    tokio::time::timeout(Duration::from_secs(20), async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("never: {what}"));
}

#[tokio::test]
async fn on_a_board_with_generations_a_session_writes_as_the_run_it_took() {
    let (f, shelf) = linked().await;
    shelf.generations.store(true, Ordering::SeqCst);
    *lock(&f.sync.heartbeat_every) = Duration::from_millis(30);
    shelf.put(handed_item(
        "backlog/1",
        "REQ-20261117-0a0b0c0d",
        "requested",
    ));
    let work = f.sync.handed_work().await.remove(0);
    f.sync.claim("start-1", &work);
    let d = started_for(61, &f.repo, 600, "start-1");
    f.sync.session_started(&d);
    f.sync
        .turn_done(Some(&d), &done(61, "Looked the price up."));
    until("the note", || {
        !shelf.events_of("backlog/1", "note").is_empty()
    })
    .await;
    until("two heartbeats", || {
        shelf.heartbeats.load(Ordering::SeqCst) >= 2
    })
    .await;
    f.sync.session_ended(LiveSessionId(61), "exited");
    until("the end", || {
        shelf.item("backlog/1").unwrap()["handoff"]["state"] == "completed"
    })
    .await;
    let item = shelf.item("backlog/1").unwrap();
    assert_eq!(item["state"], "done");
    assert_eq!(item["title"], "Check the closing price");
    assert_eq!(shelf.events_of("backlog/1", "session_start").len(), 1);
    assert_eq!(shelf.events_of("backlog/1", "session_end").len(), 1);
    // The Hub's key took the work, so its writes onto it are the run's.
    assert!(
        lock(&shelf.log)
            .iter()
            .filter(|(_, tool, args)| args["item_id"] == "backlog/1"
                && matches!(
                    tool.as_str(),
                    "board_upsert_item" | "board_progress_handoff"
                ))
            .all(|(_, _, args)| args["generation"] == GENERATION),
        "{:?}",
        lock(&shelf.log)
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    let beats = shelf.heartbeats.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(
        shelf.heartbeats.load(Ordering::SeqCst),
        beats,
        "beats stop with the session"
    );
    assert!(lock(&f.warnings).is_empty(), "{:?}", lock(&f.warnings));
    f.cancel.cancel();
}

#[tokio::test]
async fn audit_u6_b1_a_session_that_ends_while_its_work_is_taken_completes_the_run_as_stopped() {
    let (f, shelf) = linked().await;
    shelf.generations.store(true, Ordering::SeqCst);
    *lock(&f.sync.heartbeat_every) = Duration::from_millis(30);
    shelf.put(handed_item(
        "backlog/1",
        "REQ-20261117-0a0b0c0d",
        "requested",
    ));
    let work = f.sync.handed_work().await.remove(0);
    f.sync.claim("start-1", &work);
    let d = started_for(62, &f.repo, 601, "start-1");
    // The session ends before the queued start has taken the work.
    f.sync.session_started(&d);
    f.sync.session_ended(LiveSessionId(62), "exited");
    until("the run completed", || {
        shelf.item("backlog/1").unwrap()["handoff"]["state"] == "completed"
    })
    .await;
    let completed: Vec<_> = lock(&shelf.log)
        .iter()
        .filter(|(_, tool, _)| tool == "board_complete_handoff")
        .map(|(_, _, args)| args["outcome"].clone())
        .collect();
    assert_eq!(completed, ["stopped"]);
    tokio::time::sleep(Duration::from_millis(150)).await;
    // Nothing is written as the run of a session that is gone, and it is not
    // kept alive.
    assert!(shelf.events_of("backlog/1", "session_start").is_empty());
    assert_eq!(shelf.heartbeats.load(Ordering::SeqCst), 0);
    assert!(
        !lock(&shelf.log)
            .iter()
            .any(|(_, _, args)| args["item_id"] == "backlog/1"
                && args["generation"] == GENERATION
                && args.get("outcome").is_none()
                && args.get("state").is_some()),
        "{:?}",
        lock(&shelf.log)
    );
    f.cancel.cancel();
}

#[tokio::test]
async fn on_a_board_with_generations_work_for_local_claude_from_the_list_is_completed_with_its_key()
{
    let (f, shelf) = linked().await;
    shelf.generations.store(true, Ordering::SeqCst);
    f.list_repo_with_local_claude_key();
    let mut item = handed_item("backlog/1", "REQ-20261117-0a0b0c0d", "requested");
    item["handoff"]["to"] = "local-claude".into();
    shelf.put(item);
    let work = f.sync.handed_work().await.remove(0);
    f.sync.claim("start-1", &work);
    let d = started_for(71, &f.repo, 700, "start-1");
    f.sync.session_started(&d);
    f.sync.turn_done(Some(&d), &done(71, "Tidied it."));
    until("the note", || {
        !shelf.events_of("backlog/1", "note").is_empty()
    })
    .await;
    f.sync.session_ended(LiveSessionId(71), "exited");
    until("the end", || {
        shelf.item("backlog/1").unwrap()["handoff"]["state"] == "completed"
    })
    .await;
    let local = "Bearer synthetic-local-claude-key-0123456789";
    let log = lock(&shelf.log).clone();
    let by = |tool: &str| -> Vec<String> {
        log.iter()
            .filter(|(_, t, args)| t == tool && args["item_id"] == "backlog/1")
            .map(|(auth, _, _)| auth.clone())
            .collect()
    };
    assert_eq!(by("board_accept_handoff"), [local]);
    assert_eq!(by("board_complete_handoff"), [local]);
    // The session writes with the Hub's key, which did not take the work:
    // those writes are ordinary ones.
    assert!(
        log.iter()
            .filter(|(auth, _, args)| *auth == format!("Bearer {KEY}")
                && args["item_id"] == "backlog/1")
            .all(|(_, tool, args)| tool != "board_progress_handoff"
                && args.get("generation").is_none()),
        "{log:?}"
    );
    assert_eq!(shelf.item("backlog/1").unwrap()["state"], "done");
    assert!(lock(&f.warnings).is_empty(), "{:?}", lock(&f.warnings));
    f.cancel.cancel();
}

// ---- Board runs: what the board says about a picker's taken work ----------

const PICKER_KEY: &str = "synthetic-picker-key-0123456789abcdef";

/// A board that answers every call with `reply` and remembers who asked what.
struct ReplyBoard {
    reply: Mutex<serde_json::Value>,
    seen: Mutex<Vec<(String, String, serde_json::Value)>>,
}
async fn answer(
    axum::extract::State(board): axum::extract::State<Arc<ReplyBoard>>,
    headers: axum::http::HeaderMap,
    axum::Json(body): axum::Json<serde_json::Value>,
) -> axum::Json<serde_json::Value> {
    let auth = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    lock(&board.seen).push((
        auth,
        body["params"]["name"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        body["params"]["arguments"].clone(),
    ));
    let reply = lock(&board.reply).clone();
    axum::Json(serde_json::json!({
        "jsonrpc": "2.0", "id": 1, "result": {"structuredContent": reply},
    }))
}

struct RunsFixture {
    sync: Arc<BoardSync>,
    _owner: HubTaskOwner,
    board: Arc<ReplyBoard>,
    warnings: Arc<Mutex<Vec<String>>>,
    cancel: crate::process::Cancellation,
    // Last: the folder the settings and keys live in, removed when dropped.
    _root: tempfile::TempDir,
}
fn runs_section(root: &Path, url: &str) -> serde_json::Value {
    serde_json::json!({
        "schema_version": 1,
        "url": url,
        "assignee": "synthetic-bot",
        "picker_key_file": root.join("picker.key"),
        "work_root": root.join("work"),
        "provider": "synthetic-board",
        "repos": [{"project": "demo", "path": root.join("repos").join("demo-repo")}],
    })
}
/// `runs` writes `board-runs.json` from the folder and the board's URL; the
/// Hub's own board.json is written beside it, as a Hub that also syncs has.
async fn runs_fixture(runs: impl FnOnce(&Path, &str) -> Option<serde_json::Value>) -> RunsFixture {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let board = Arc::new(ReplyBoard {
        reply: Mutex::new(serde_json::json!({"ok": true, "paused": false, "items": []})),
        seen: Mutex::default(),
    });
    let app = axum::Router::new()
        .fallback(axum::routing::post(answer))
        .with_state(board.clone());
    let cancel = crate::process::Cancellation::default();
    let stopping = cancel.clone();
    tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move { stopping.cancelled().await })
            .await
            .unwrap();
    });
    let root = tempfile::tempdir().unwrap();
    let repo = root.path().join("repos").join("demo-repo");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(root.path().join("writer.key"), format!("{KEY}\n")).unwrap();
    std::fs::write(root.path().join("picker.key"), format!("{PICKER_KEY}\n")).unwrap();
    let url = format!("http://{address}/board/mcp");
    let settings = serde_json::json!({
        "schema_version": 1,
        "url": url,
        "key_file": root.path().join("writer.key"),
        "repos": [{"path": repo, "project": "demo"}],
    });
    std::fs::write(root.path().join(FILE_NAME), settings.to_string()).unwrap();
    if let Some(board_runs) = runs(root.path(), &url) {
        std::fs::write(root.path().join(RUNS_FILE_NAME), board_runs.to_string()).unwrap();
    }
    let owner = HubTaskOwner::new(tokio::runtime::Handle::current());
    let warnings = Arc::new(Mutex::new(Vec::new()));
    let sink = warnings.clone();
    let sync = BoardSync::new(
        root.path(),
        false,
        owner.handle(),
        Arc::new(move |operation: &str, detail: &str| {
            lock(&sink).push(format!("{operation}: {detail}"))
        }),
    )
    .unwrap();
    RunsFixture {
        sync,
        _owner: owner,
        board,
        warnings,
        cancel,
        _root: root,
    }
}
impl RunsFixture {
    fn answer_with(&self, reply: serde_json::Value) {
        *lock(&self.board.reply) = reply;
    }
}
fn taken_item(request: &str, by: &str, request_title: &str) -> serde_json::Value {
    serde_json::json!({
        "item_id": "backlog/1", "project": "demo", "kind": "task", "title": "The item's own title",
        "source_ref": "https://example.com/issues/1", "state": "in_progress",
        "handoff": {"state": "accepted", "request_id": request, "accepted_by": by,
                    "title": request_title, "generation": 2},
    })
}

/// The Hub asks the board with the picker's key, reads only, and opens work
/// only when the assignee took exactly this request of this item.
#[tokio::test]
async fn the_board_says_whether_the_assignee_took_the_request() {
    let f = runs_fixture(|root, url| Some(runs_section(root, url))).await;
    let settings = f.sync.board_runs().expect("the board_runs section is read");
    assert_eq!(settings.runs.assignee, "synthetic-bot");
    assert_eq!(settings.projects.len(), 1);
    assert_eq!(settings.projects[0].0, "demo");
    let request = "REQ-20260102-0a0b0c0d";
    f.answer_with(serde_json::json!({"ok": true, "paused": false,
        "items": [taken_item(request, "synthetic-bot", "Do the requested part")]}));
    assert_eq!(
        f.sync
            .taken_by_picker(&settings, "demo", "backlog/1", request)
            .await,
        Taken::Yes {
            title: "Do the requested part".into(),
            source_ref: Some("https://example.com/issues/1".into()),
        }
    );
    // Without a request title, the item's own title names the work.
    f.answer_with(serde_json::json!({"ok": true, "paused": false,
        "items": [taken_item(request, "synthetic-bot", "")]}));
    assert!(matches!(
        f.sync.taken_by_picker(&settings, "demo", "backlog/1", request).await,
        Taken::Yes { title, .. } if title == "The item's own title"
    ));
    // Another request, another assignee, another item: not this work.
    for (item, request_asked) in [
        (
            taken_item("REQ-20260102-ffffffff", "synthetic-bot", "x"),
            request,
        ),
        (taken_item(request, "someone-else", "x"), request),
    ] {
        f.answer_with(serde_json::json!({"ok": true, "paused": false, "items": [item]}));
        assert_eq!(
            f.sync
                .taken_by_picker(&settings, "demo", "backlog/1", request_asked)
                .await,
            Taken::No
        );
    }
    assert_eq!(
        f.sync
            .taken_by_picker(&settings, "demo", "backlog/2", request)
            .await,
        Taken::No
    );
    f.answer_with(serde_json::json!({"ok": true, "paused": true, "items": []}));
    assert_eq!(
        f.sync
            .taken_by_picker(&settings, "demo", "backlog/1", request)
            .await,
        Taken::Paused
    );
    f.answer_with(serde_json::json!({"ok": false}));
    assert_eq!(
        f.sync
            .taken_by_picker(&settings, "demo", "backlog/1", request)
            .await,
        Taken::Unreached
    );
    let seen = lock(&f.board.seen).clone();
    assert!(!seen.is_empty());
    for (auth, tool, args) in &seen {
        assert_eq!(auth, &format!("Bearer {PICKER_KEY}"));
        assert_eq!(tool, "board_my_work");
        assert_eq!(args, &serde_json::json!({"project": "demo"}));
    }
    f.cancel.cancel();
}

/// Without `board-runs.json` the routes stay closed. A file with a relative
/// path, an unknown field, or no repository is not half read: board runs stay
/// closed, the log says so once, and board.json is read as before.
#[tokio::test]
async fn board_runs_are_off_without_the_file_and_refused_when_it_is_unusable() {
    let f = runs_fixture(|_, _| None).await;
    assert!(f.sync.board_runs().is_none());
    f.cancel.cancel();
    let broken: [fn(&mut serde_json::Value); 4] = [
        |runs| runs["picker_key_file"] = "picker.key".into(),
        |runs| runs["work_root"] = "work".into(),
        |runs| runs["unknown"] = true.into(),
        |runs| runs["repos"] = serde_json::json!([]),
    ];
    for change in broken {
        let f = runs_fixture(|root, url| {
            let mut runs = runs_section(root, url);
            change(&mut runs);
            Some(runs)
        })
        .await;
        assert!(f.sync.board_runs().is_none());
        assert!(f.sync.board_runs().is_none());
        let said = lock(&f.warnings).clone();
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(
            said[0].starts_with("board runs: board-runs.json"),
            "{said:?}"
        );
        f.cancel.cancel();
    }
}

/// A Hub that opens board work needs no board.json: `board-runs.json` alone
/// is read, and nothing of it is taken from board.json.
#[tokio::test]
async fn board_runs_need_no_board_json() {
    let f = runs_fixture(|root, url| Some(runs_section(root, url))).await;
    std::fs::remove_file(f._root.path().join(FILE_NAME)).unwrap();
    let settings = f
        .sync
        .board_runs()
        .expect("board-runs.json alone is enough");
    assert_eq!(settings.projects.len(), 1);
    assert_eq!(settings.projects[0].0, "demo");
    f.cancel.cancel();
}
