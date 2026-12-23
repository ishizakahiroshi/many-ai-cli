//! Board-run tests: a synthetic board that answers `board_my_work`, a real Git
//! repository made in a temporary folder, and the scripted ACP agent
//! (`crate::acp::mock_agent`). Synthetic ids, keys and folders only.
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::sync::atomic::Ordering;

use super::*;
use crate::acp::mock_agent::MockConfig;
use crate::application::acp_sessions::tests::{Fixture as AcpFixture, board_registry, fixture_for};
use crate::config::RuntimePaths;
use crate::hub::task_owner::HubTaskOwner;
use crate::orchestration::child_launch::worktree::WorktreeGit;
use crate::profile::declared;

pub(crate) const KEY: &str = "synthetic-writer-key-0123456789abcdef";
pub(crate) const PICKER_KEY: &str = "synthetic-picker-key-0123456789abcdef";
pub(crate) const REQUEST: &str = "REQ-20260102-0a0b0c0d";
const WAIT: Duration = Duration::from_secs(20);

/// A board that answers every call with `reply` and remembers who asked what.
struct Board {
    reply: Mutex<serde_json::Value>,
    seen: Mutex<Vec<(String, String, serde_json::Value)>>,
}
async fn answer(
    axum::extract::State(board): axum::extract::State<Arc<Board>>,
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

fn git_env(root: &Path) -> BTreeMap<OsString, Option<OsString>> {
    let empty = root.join("empty-git-config");
    std::fs::write(&empty, "").unwrap();
    BTreeMap::from([
        (OsString::from("GIT_CONFIG_NOSYSTEM"), Some("1".into())),
        (OsString::from("GIT_CONFIG_COUNT"), Some("0".into())),
        (
            OsString::from("GIT_CONFIG_GLOBAL"),
            Some(empty.into_os_string()),
        ),
        (OsString::from("GIT_DIR"), None),
        (OsString::from("GIT_WORK_TREE"), None),
        (OsString::from("GIT_INDEX_FILE"), None),
    ])
}

fn run_git(repo: &Path, env: &BTreeMap<OsString, Option<OsString>>, args: &[&str]) -> String {
    let mut command = std::process::Command::new("git");
    command.arg("-C").arg(repo).args(args);
    for (key, value) in env {
        match value {
            Some(value) => command.env(key, value),
            None => command.env_remove(key),
        };
    }
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

pub(crate) struct Fixture {
    pub(crate) runs: Arc<BoardRuns>,
    sync: Arc<BoardSync>,
    git: RelayGit,
    acp: AcpFixture,
    board: Arc<Board>,
    env: BTreeMap<OsString, Option<OsString>>,
    pub(crate) cancel: crate::process::Cancellation,
    _owner: HubTaskOwner,
    // Last: the folder of the settings, keys, repository and worktrees.
    root: tempfile::TempDir,
}

/// `with_file` writes `board-runs.json`; `marked` is the person's
/// mark on the synthetic ACP provider.
pub(crate) async fn fixture(with_file: bool, marked: bool) -> Fixture {
    fixture_with(
        with_file,
        marked,
        MockConfig {
            reply: Some(format!(
                "Worked on it. {DONE_OPEN} Finished the requested part. {DONE_CLOSE}"
            )),
            ..Default::default()
        },
    )
    .await
}

/// `config` scripts the ACP agent.
pub(crate) async fn fixture_with(with_file: bool, marked: bool, config: MockConfig) -> Fixture {
    crate::process::git::test_gate::hold_real_git_slot();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let board = Arc::new(Board {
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
    let base = root.path();
    let env = git_env(base);
    let repo = base.join("repos").join("demo-repo");
    std::fs::create_dir_all(&repo).unwrap();
    for args in [
        &["init", "-q"][..],
        &["config", "user.name", "Synthetic Board Fixture"],
        &["config", "user.email", "board@example.invalid"],
        &["config", "commit.gpgsign", "false"],
    ] {
        run_git(&repo, &env, args);
    }
    std::fs::write(repo.join("README.md"), "# Synthetic repository\n").unwrap();
    run_git(&repo, &env, &["add", "README.md"]);
    run_git(&repo, &env, &["commit", "-qm", "synthetic base"]);
    std::fs::write(base.join("writer.key"), format!("{KEY}\n")).unwrap();
    std::fs::write(base.join("picker.key"), format!("{PICKER_KEY}\n")).unwrap();
    // No board.json: a Hub that opens board work needs none, and writes
    // nothing to the board.
    if with_file {
        let runs = serde_json::json!({
            "schema_version": 1,
            "url": format!("http://{address}/board/mcp"),
            "assignee": "synthetic-bot",
            "picker_key_file": base.join("picker.key"),
            "work_root": base.join("work"),
            "provider": "synthetic-board",
            "repos": [{"project": "demo", "path": repo}],
        });
        std::fs::write(
            base.join(crate::application::board_sync::RUNS_FILE_NAME),
            runs.to_string(),
        )
        .unwrap();
    }
    let owner = HubTaskOwner::new(tokio::runtime::Handle::current());
    let sync =
        BoardSync::new(base, false, owner.handle(), Arc::new(|_: &str, _: &str| {})).unwrap();
    let acp = fixture_for(board_registry(marked), "synthetic-board", config);
    let home = base.join("home");
    std::fs::create_dir(&home).unwrap();
    let git = RelayGit::new(
        RuntimePaths::production(&home).unwrap(),
        WorktreeGit::new("git".into(), env.clone()),
        base.to_path_buf(),
    );
    let runs = Arc::new(BoardRuns::new(
        sync.clone(),
        acp.sessions.clone(),
        git.clone(),
        Some(&base.join("hub")),
    ));
    Fixture {
        runs,
        sync,
        git,
        acp,
        board,
        env,
        cancel,
        _owner: owner,
        root,
    }
}

impl Fixture {
    fn base(&self) -> &Path {
        self.root.path()
    }
    fn answer_with(&self, reply: serde_json::Value) {
        *lock(&self.board.reply) = reply;
    }
    pub(crate) fn answer_taken(&self, by: &str) {
        self.answer_with(serde_json::json!({"ok": true, "paused": false,
            "items": [taken_item(REQUEST, by, "Do the requested part")]}));
    }
    fn seen(&self) -> Vec<(String, String, serde_json::Value)> {
        lock(&self.board.seen).clone()
    }
    /// The Hub started again over the same ledger folder.
    fn restarted(&self, ledger: &Path) -> BoardRuns {
        BoardRuns::new(
            self.sync.clone(),
            self.acp.sessions.clone(),
            self.git.clone(),
            Some(ledger),
        )
    }
    pub(crate) async fn until_state(&self, request: &str, want: &str) -> RunView {
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let view = self.runs.state(request).unwrap();
            if view.state == want {
                return view;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out: {view:?}"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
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

fn ask(project: &str, item_id: &str, request_id: &str) -> StartRequest {
    StartRequest {
        project: project.into(),
        item_id: item_id.into(),
        request_id: request_id.into(),
    }
}

/// The card the assignee took opens once, in a worktree of its own, with the
/// board's words as the first prompt; its summary comes back to the picker.
#[tokio::test]
async fn a_taken_card_opens_once_in_its_own_folder_with_the_boards_words() {
    let f = fixture(true, true).await;
    f.answer_taken("synthetic-bot");
    let opened = f
        .runs
        .start(&ask("demo", "backlog/1", REQUEST))
        .await
        .expect("the taken card opens");
    let name = "backlog-1-REQ-20260102-0a0b0c0d";
    assert_eq!(opened.branch, format!("many-ai-cli/board/{name}"));
    let folder = PathBuf::from(&opened.cwd);
    assert_eq!(folder, f.base().join("work").join("demo").join(name));
    assert!(
        folder.join("README.md").is_file(),
        "a checkout of the repository"
    );
    assert_eq!(
        run_git(&folder, &f.env, &["rev-parse", "--abbrev-ref", "HEAD"]).trim(),
        opened.branch
    );
    let view = f.until_state(REQUEST, "turn_ended").await;
    assert_eq!(view.session_id, Some(opened.session_id));
    assert_eq!(view.stop_reason.as_deref(), Some("end_turn"));
    assert_eq!(
        view.summary.as_deref(),
        Some("Finished the requested part.")
    );
    assert_eq!(
        (view.project.as_str(), view.item_id.as_str()),
        ("demo", "backlog/1")
    );
    let prompt = f
        .acp
        .mock(0)
        .find(|m| m["method"] == "session/prompt")
        .expect("the work was sent");
    let text = prompt["params"]["prompt"][0]["text"].as_str().unwrap();
    for words in [
        "Project: demo",
        "Card: backlog/1",
        "Request: Do the requested part",
        "Reference: https://example.com/issues/1",
        DONE_OPEN,
        DONE_CLOSE,
    ] {
        assert!(text.contains(words), "{words} missing from {text}");
    }
    // The board was asked once, with the picker's key, and only read.
    assert_eq!(
        f.seen(),
        [(
            format!("Bearer {PICKER_KEY}"),
            "board_my_work".to_owned(),
            serde_json::json!({"project": "demo"}),
        )]
    );
    // Asked again: never opened twice, and the board is not asked again.
    let again = f.runs.start(&ask("demo", "backlog/1", REQUEST)).await;
    assert!(
        matches!(again, Err(BoardRunError::AlreadyStarted)),
        "{again:?}"
    );
    assert_eq!(f.seen().len(), 1);
    assert_eq!(f.acp.connects.load(Ordering::SeqCst), 1);
    f.cancel.cancel();
}

/// Work the board does not confirm opens nothing and is not remembered, so
/// the same request opens once the board says the assignee took it.
#[tokio::test]
async fn work_the_board_does_not_confirm_opens_nothing() {
    let f = fixture(true, true).await;
    let request = ask("demo", "backlog/1", REQUEST);
    let cases = [
        (
            serde_json::json!({"ok": true, "paused": false, "items": []}),
            "not taken",
        ),
        (
            serde_json::json!({"ok": true, "paused": false,
                "items": [taken_item(REQUEST, "someone-else", "x")]}),
            "someone else's",
        ),
        (
            serde_json::json!({"ok": true, "paused": true, "items": []}),
            "paused",
        ),
        (serde_json::json!({"ok": false}), "unreached"),
    ];
    for (reply, case) in cases {
        f.answer_with(reply);
        let error = f.runs.start(&request).await.unwrap_err();
        let expected = match case {
            "paused" => matches!(error, BoardRunError::Paused),
            "unreached" => matches!(error, BoardRunError::Unreached),
            _ => matches!(error, BoardRunError::NotTaken),
        };
        assert!(expected, "{case}: {error:?}");
    }
    assert!(!f.base().join("work").exists());
    assert!(!f.base().join("hub").join(LEDGER).exists());
    assert_eq!(f.acp.connects.load(Ordering::SeqCst), 0);
    assert!(matches!(
        f.runs.state(REQUEST),
        Err(BoardRunError::NotFound)
    ));
    f.answer_taken("synthetic-bot");
    f.runs.start(&request).await.expect("opens once taken");
    f.cancel.cancel();
}

/// A started request is in the ledger: a Hub started again never opens it,
/// and says the conversation was lost. A ledger it cannot read opens nothing.
#[tokio::test]
async fn a_started_request_is_not_opened_again_after_a_restart() {
    let f = fixture(true, true).await;
    f.answer_taken("synthetic-bot");
    f.runs
        .start(&ask("demo", "backlog/1", REQUEST))
        .await
        .unwrap();
    let ledger = f.base().join("hub");
    let lines = std::fs::read_to_string(ledger.join(LEDGER)).unwrap();
    assert_eq!(lines.lines().count(), 1);
    let again = f.restarted(&ledger);
    let error = again
        .start(&ask("demo", "backlog/1", REQUEST))
        .await
        .unwrap_err();
    assert!(matches!(error, BoardRunError::AlreadyStarted), "{error:?}");
    let view = again.state(REQUEST).unwrap();
    assert_eq!(view.state, "lost");
    assert_eq!(view.reason.as_deref(), Some("the Hub restarted"));
    assert_eq!(view.item_id, "backlog/1");
    assert_eq!(view.session_id, None);
    // A ledger that exists but cannot be read stops every start, before the
    // board is asked.
    let broken = f.base().join("broken-ledger");
    std::fs::create_dir_all(broken.join(LEDGER)).unwrap();
    let asked = f.seen().len();
    let error = f
        .restarted(&broken)
        .start(&ask("demo", "backlog/1", "REQ-20260102-0e0f0a0b"))
        .await
        .unwrap_err();
    assert!(matches!(error, BoardRunError::Ledger), "{error:?}");
    assert_eq!(f.seen().len(), asked);
    f.cancel.cancel();
}

/// Only the picker's writer key named in board-runs.json is taken.
#[tokio::test]
async fn only_the_pickers_key_is_taken() {
    let f = fixture(true, true).await;
    assert!(f.runs.configured());
    assert!(f.runs.picker_key_matches(PICKER_KEY));
    let longer = format!("{PICKER_KEY}0");
    for wrong in ["", KEY, &PICKER_KEY[..PICKER_KEY.len() - 1], &longer] {
        assert!(!f.runs.picker_key_matches(wrong), "{wrong}");
    }
    f.cancel.cancel();
}

/// Without board-runs.json the door stays shut: no key is taken, the board is
/// not asked.
#[tokio::test]
async fn without_the_file_nothing_opens() {
    let f = fixture(false, true).await;
    assert!(!f.runs.configured());
    assert!(!f.runs.picker_key_matches(PICKER_KEY));
    let error = f
        .runs
        .start(&ask("demo", "backlog/1", REQUEST))
        .await
        .unwrap_err();
    assert!(matches!(error, BoardRunError::NotConfigured), "{error:?}");
    assert!(f.seen().is_empty());
    f.cancel.cancel();
}

/// A provider the person did not mark is refused before the board is asked
/// and before a folder is made, so it costs no request.
#[tokio::test]
async fn an_unmarked_provider_is_refused_before_the_board_is_asked() {
    let f = fixture(true, false).await;
    f.answer_taken("synthetic-bot");
    let error = f
        .runs
        .start(&ask("demo", "backlog/1", REQUEST))
        .await
        .unwrap_err();
    assert!(
        matches!(
            error,
            BoardRunError::Agent(AcpSessionError::Refused(declared::BOARD_RUN_NOT_MARKED))
        ),
        "{error:?}"
    );
    assert!(f.seen().is_empty());
    assert!(!f.base().join("work").exists());
    assert!(matches!(
        f.runs.state(REQUEST),
        Err(BoardRunError::NotFound)
    ));
    f.cancel.cancel();
}

/// Empty fields and a project board-runs.json does not list are refused without
/// asking the board.
#[tokio::test]
async fn a_request_outside_the_listed_projects_is_refused() {
    let f = fixture(true, true).await;
    f.answer_taken("synthetic-bot");
    for request in [
        ask("", "backlog/1", REQUEST),
        ask("demo", " ", REQUEST),
        ask("demo", "backlog/1", ""),
        ask("other", "backlog/1", REQUEST),
    ] {
        let error = f.runs.start(&request).await.unwrap_err();
        assert!(matches!(error, BoardRunError::BadRequest(_)), "{error:?}");
    }
    assert!(f.seen().is_empty());
    f.cancel.cancel();
}

#[test]
fn the_summary_is_the_last_block_masked_and_kept_short() {
    assert_eq!(summary_of("no block at all"), None);
    assert_eq!(summary_of(&format!("{DONE_OPEN}   {DONE_CLOSE}")), None);
    let two = format!("{DONE_OPEN} first {DONE_CLOSE} then {DONE_OPEN} second {DONE_CLOSE}");
    assert_eq!(summary_of(&two).as_deref(), Some("second"));
    let synthetic = "q7w9ze3r".repeat(5);
    let masked = summary_of(&format!(
        "{DONE_OPEN} Done. GH_TOKEN={synthetic} was set {DONE_CLOSE}"
    ))
    .unwrap();
    assert!(
        !masked.contains(&synthetic) && masked.contains("GH_TOKEN=***"),
        "{masked}"
    );
    let long = format!("{DONE_OPEN} {} {DONE_CLOSE}", "あ".repeat(SUMMARY_MAX + 10));
    assert_eq!(summary_of(&long).unwrap().chars().count(), SUMMARY_MAX);
}

#[test]
fn the_first_prompt_carries_the_boards_words_and_the_summary_form() {
    let text = first_prompt("demo", "backlog/1", "Do it", None);
    assert!(text.contains("Request: Do it"));
    assert!(!text.contains("Reference:"));
    assert!(text.contains(&format!("{DONE_OPEN} <summary> {DONE_CLOSE}")));
    let with_reference = first_prompt("demo", "backlog/1", "Do it", Some("docs/plan.md"));
    assert!(with_reference.contains("Reference: docs/plan.md\n"));
}

#[test]
fn a_base_is_a_revision_name_only() {
    for good in [
        "HEAD",
        "main",
        "origin/main",
        "v1.2.3",
        "HEAD~1",
        "release_2026-01",
    ] {
        assert!(valid_base(good), "{good}");
    }
    for bad in ["", "-x", "--upload-pack=x", "a..b", "a b", "main;x", "a\nb"] {
        assert!(!valid_base(bad), "{bad}");
    }
}

#[test]
fn secrets_are_compared_whole() {
    assert!(same_secret("abc", "abc"));
    for (a, b) in [("abc", "abd"), ("abc", "ab"), ("", "a"), ("ab", "abc")] {
        assert!(!same_secret(a, b), "{a} {b}");
    }
}

/// When the AI's paid allowance runs out, the picker reads it, and the AI's
/// next card is refused without asking the board; another AI is not affected.
#[tokio::test]
async fn a_used_up_allowance_closes_the_ais_board_work() {
    let f = fixture_with(
        true,
        true,
        MockConfig {
            fail_with: Some("Your credit balance is too low to access the Anthropic API.".into()),
            ..Default::default()
        },
    )
    .await;
    f.acp
        .sessions
        .set_board_notices(f.runs.notice_sink(None, None));
    f.answer_taken("synthetic-bot");
    f.runs
        .start(&ask("demo", "backlog/1", REQUEST))
        .await
        .unwrap();
    let view = f.until_state(REQUEST, "turn_ended").await;
    assert!(view.allowance_used_up, "{view:?}");
    assert!(
        view.turn_error
            .as_deref()
            .is_some_and(|error| error.contains("credit balance")),
        "{view:?}"
    );
    let asked = f.seen().len();
    let error = f
        .runs
        .start(&ask("demo", "backlog/2", "REQ-20260102-0e0f0a0b"))
        .await
        .unwrap_err();
    assert!(matches!(error, BoardRunError::AllowanceUsedUp), "{error:?}");
    assert_eq!(f.seen().len(), asked, "the board is not asked");
    assert!(matches!(
        f.runs.state("REQ-20260102-0e0f0a0b"),
        Err(BoardRunError::NotFound)
    ));
    f.cancel.cancel();
}

/// A notice names the card and what it waits for, never the conversation's
/// words.
#[test]
fn a_notice_names_the_card_not_the_words() {
    let board = crate::application::acp_sessions::BoardRunView {
        project: "demo".into(),
        item_id: "backlog/1".into(),
        request_id: REQUEST.into(),
    };
    for notice in [
        BoardNotice::PermissionWaiting {
            session: 3,
            request_key: 1,
            board: board.clone(),
        },
        BoardNotice::TurnEnded {
            session: 3,
            board: board.clone(),
            failed: true,
        },
        BoardNotice::AllowanceUsedUp {
            session: 3,
            provider: "synthetic-board".into(),
            board: board.clone(),
        },
    ] {
        let (title, body) = notice_text(&notice);
        assert_eq!(title, "看板 backlog/1（ACP #3）");
        assert!(!body.is_empty());
    }
}
