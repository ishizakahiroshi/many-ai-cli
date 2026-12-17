use super::*;
use std::fs;
/// Porcelain Git outside `process::git`, for controls that show what the entry
/// refuses: it rewrites the index even with optional locks skipped.
fn porcelain(service: &FilesService, root: &Path, args: &[&str]) -> String {
    let mut command = std::process::Command::new(&service.git_executable);
    command
        .arg("-C")
        .arg(root)
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0");
    for (key, value) in &service.git_environment {
        match value {
            Some(value) => command.env(key, value),
            None => command.env_remove(key),
        };
    }
    let out = command.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}
async fn repo() -> (tempfile::TempDir, FilesService, PathBuf) {
    crate::process::git::test_gate::hold_real_git_slot();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("synthetic repo 日本語");
    fs::create_dir(&root).unwrap();
    let app = dir.path().join("runtime");
    fs::create_dir(&app).unwrap();
    let paths =
        crate::config::RuntimePaths::trial(&app, 49222, &dir.path().join("installed")).unwrap();
    let mut service = FilesService::new(root.clone(), paths);
    let empty = dir.path().join("empty-git-config");
    fs::write(&empty, b"").unwrap();
    service.git_environment = BTreeMap::from([
        ("GIT_CONFIG_GLOBAL".into(), Some(empty.into_os_string())),
        ("GIT_CONFIG_NOSYSTEM".into(), Some("1".into())),
        ("GIT_AUTHOR_NAME".into(), Some("Synthetic Author".into())),
        (
            "GIT_AUTHOR_EMAIL".into(),
            Some("synthetic@example.invalid".into()),
        ),
        ("GIT_COMMITTER_NAME".into(), Some("Synthetic Author".into())),
        (
            "GIT_COMMITTER_EMAIL".into(),
            Some("synthetic@example.invalid".into()),
        ),
        ("GIT_INDEX_FILE".into(), None),
        ("GIT_DIR".into(), None),
        ("GIT_WORK_TREE".into(), None),
    ]);
    // A budget in these tests is the harness's allowance, not what is under
    // test. Unfrozen, one budget is shared by every Git command of a scenario
    // (two commits with hooks, status, diffs), and a busy machine used it up:
    // the last commands failed with "git command timed out" or came back
    // empty. With the budget clock frozen each command keeps its full budget;
    // Git still runs for real and is still killed after that. Expiry is tested
    // by expiring a budget on purpose (`expire_completed_resolution_for_test`).
    service.pin_git_clock();
    // Likewise the 250 ms an exited Git has to close its pipes: on a busy
    // machine reading the pipes' end can take longer, and Git's real answer
    // (an error naming index.lock, say) became "pipes failed to close".
    // These tests are about the answer, so the pipes get longer to close.
    service.git_pipe_drain = Some(Duration::from_secs(10));
    // Setting up is not what any test here checks: give `git init` the 20 s
    // the test bodies use, not the 5 s it once had (audit X4: on a machine
    // running every test thread it was stopped at 5 s with nothing on stderr).
    Git::new(&service, 20)
        .run(&root, &["init", "-b", "synthetic"])
        .await
        .unwrap();
    (dir, service, root)
}
/// The product keeps 250 ms for an exited Git to close its pipes; only a test
/// fixture lifts it (`repo` does), so lifting it changes no production path.
#[test]
fn git_pipe_drain_is_250ms_unless_a_test_lifts_it() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("runtime");
    fs::create_dir(&app).unwrap();
    let paths =
        crate::config::RuntimePaths::trial(&app, 49223, &dir.path().join("installed")).unwrap();
    let mut service = FilesService::new(dir.path().into(), paths);
    assert_eq!(GIT_PIPE_DRAIN, Duration::from_millis(250));
    assert_eq!(service.git_pipe_drain(), GIT_PIPE_DRAIN);
    service.git_pipe_drain = Some(Duration::from_secs(10));
    assert_eq!(service.git_pipe_drain(), Duration::from_secs(10));
}
#[test]
fn revision_and_process_error_guards() {
    for bad in ["", "--help", "HEAD^{tree}", "a b", "a\nb", "$(id)"] {
        assert!(!valid_revision(bad));
    }
    for good in ["HEAD", "refs/heads/develop", "abc012", "feature/new-work"] {
        assert!(valid_revision(good));
    }
    assert_eq!(
        classify_error("push", "rejected (non-fast-forward)"),
        (409, "rejected_non_fast_forward")
    );
    assert_eq!(
        classify_error("pull", "Please commit your changes or stash them"),
        (409, "local_changes")
    );
    assert_eq!(
        classify_error("push", "Permission denied (publickey)"),
        (502, "auth_failed")
    );
    assert_eq!(
        classify_error("commit", "Author identity unknown"),
        (400, "commit_identity_missing")
    );
    let message = sanitize_error(
        "git fetch: https://name:synthetic@example.invalid/private /home/synthetic/file C:\\fake\\file", // secrets-scan: allow /home/synthetic/ -- synthetic home-path redaction fixture
    );
    assert!(!message.contains("synthetic@"));
    assert!(!message.contains("/home/synthetic"));
}
#[test]
fn porcelain_z_preserves_spaces_unicode_and_rename_source_consumption() {
    let files = parse_status("R  new file 日本語.md\0old.md\0?? a\tb.txt\0 M other.rs\0");
    assert_eq!(files.len(), 3);
    assert_eq!(files[0].path, "new file 日本語.md");
    assert_eq!(files[0].status, "R");
    assert_eq!(files[1].path, "a\tb.txt");
    assert_eq!(files[2].status, "M");
    assert_eq!(rename_path("src/{old => new}/file.rs"), "src/new/file.rs");
    assert_eq!(rename_path("src/{old => }/file.rs"), "src/file.rs");
    assert_eq!(
        parse_numstat("-\t-\tbinary.png\n2\t3\told => new")["new"],
        (2, 3)
    );
}
#[test]
fn decorations_and_github_urls_preserve_shapes() {
    assert!(parse_decorate("").is_none());
    let refs =
        parse_decorate("HEAD -> refs/heads/main, tag: refs/tags/v1, refs/remotes/origin/main")
            .unwrap();
    assert_eq!(refs.len(), 3);
    assert_eq!(refs[0].kind, "local");
    assert_eq!(refs[1].name, "v1");
    assert_eq!(
        github_url("git@github.com:owner/repo.git"), // secrets-scan: allow git@github.com -- public SSH URL fixture
        Some("https://github.com/owner/repo".into())
    );
    assert_eq!(
        github_url("https://synthetic:git@github.com/owner/repo.git"), // secrets-scan: allow git@github.com -- synthetic URL userinfo is stripped
        Some("https://github.com/owner/repo".into())
    );
    assert!(github_url("https://not-github.invalid/owner/repo").is_none());
}
#[tokio::test]
async fn leftover_lock_is_listed_and_removed_only_on_request() {
    let (_dir, service, root) = repo().await;
    let lock = root.join(".git").join("index.lock");
    fs::write(&lock, b"137 synthetic bytes").unwrap();
    let since = std::time::SystemTime::now() - Duration::from_secs(60);
    let found = service
        .locks
        .inspect(
            &root,
            since,
            std::time::SystemTime::now(),
            "session",
            3,
            crate::process::live_git::using,
        )
        .unwrap();
    let listed = serde_json::to_value(service.locks.list()).unwrap();
    assert_eq!(listed[0]["id"], found.id);
    assert_eq!(listed[0]["session"], 3);
    assert!(listed[0].get("modified").is_none());
    let post = |body: &str| Request {
        method: "POST".into(),
        path: "/api/git-lock-remove".into(),
        body: body.as_bytes().to_vec(),
        ..Default::default()
    };
    assert_eq!(
        service
            .remove_leftover_lock(&post("{}"))
            .unwrap_err()
            .status,
        400
    );
    assert!(lock.exists());
    let original = fs::read(&lock).unwrap();
    let removal = service.remove_leftover_lock(&post(&format!("{{\"id\":{}}}", found.id)));
    if cfg!(any(windows, target_os = "linux")) {
        let removed = removal.unwrap();
        assert_eq!(removed.status, 200);
        assert!(!lock.exists());
        let again = service
            .remove_leftover_lock(&post(&format!("{{\"id\":{}}}", found.id)))
            .unwrap_err();
        assert_eq!(
            (again.status, value_of(&again)["error"].clone()),
            (404, json!("lock_gone"))
        );
    } else {
        // Unsupported process lookup may list the lock, but cannot authorize removal.
        assert_eq!(
            crate::process::live_git::using(&root).unwrap_err().kind(),
            std::io::ErrorKind::Unsupported
        );
        let refused = removal.unwrap_err();
        assert_eq!(refused.status, 409);
        assert_eq!(value_of(&refused)["error"], json!("git_unverifiable"));
        assert_eq!(fs::read(&lock).unwrap(), original);
        assert_eq!(service.locks.list(), vec![found]);
    }
}
fn value_of(response: &Response) -> Value {
    serde_json::from_slice(&response.body).unwrap()
}
/// The whole path with a real Git: a commit held by its pre-commit hook is
/// stopped at its limit and leaves index.lock. Windows/Linux can verify its
/// owner and remove it after the stop; unsupported systems list it but keep it.
/// A verified removal lets the next `git add` work.
#[tokio::test]
async fn a_commit_stopped_at_its_limit_leaves_a_lock_that_is_listed_and_removed() {
    let (_dir, service, root) = repo().await;
    let git = Git::new(&service, 20);
    fs::write(root.join("a.txt"), b"one\n").unwrap();
    git.run(&root, &["add", "a.txt"]).await.unwrap();
    git.run(&root, &["commit", "-m", "synthetic"])
        .await
        .unwrap();
    fs::write(root.join("a.txt"), b"two\n").unwrap();
    let hook = root.join(".git").join("hooks").join("pre-commit");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, "#!/bin/sh\nsleep 30\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let limit = Duration::from_secs(4);
    let plan = crate::process::git::GitCommand {
        executable: service.git_executable.clone(),
        args: ["-C", &root.to_string_lossy(), "commit", "-a", "-m", "held"]
            .into_iter()
            .map(std::ffi::OsString::from)
            .collect(),
        cwd: root.clone(),
        env: service.git_environment.clone(),
        stdin: vec![],
        timeout: limit,
        output_cap: 64 * 1024,
        pipe_drain_timeout: Duration::from_millis(250),
        // The user's own commit: its pre-commit hook holds the lock here.
        user_action: true,
    }
    .plan()
    .unwrap();
    let lock = root.join(".git").join("index.lock");
    let started = std::time::SystemTime::now();
    let running = tokio::spawn({
        let plan = plan.clone();
        async move { crate::process::run_capped(&plan, &Cancellation::default()).await }
    });
    // Wait for the lock for as long as the commit can run, not a count of
    // polls: the commit ends (stopped at its limit) before this wait does,
    // and an ended commit stops the wait. The margin only bounds a commit
    // that never ends at all.
    let waited = std::time::Instant::now();
    while !lock.exists() && !running.is_finished() && waited.elapsed() < limit * 3 {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let lock_was_present = lock.exists();
    let lock_wait = (waited.elapsed(), running.is_finished());
    let while_running = service.locks.inspect(
        &root,
        started,
        std::time::SystemTime::now(),
        "timeout",
        0,
        crate::process::live_git::using,
    );
    // Finish the owned process's timeout/cleanup before any observation can panic.
    let out = running.await.unwrap().unwrap();
    assert!(
        lock_was_present,
        "the hook holds the commit with index.lock taken \
         (waited {:?}, commit already ended: {}, outcome {:?}, stderr {})",
        lock_wait.0,
        lock_wait.1,
        out.outcome,
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.outcome, ExitOutcome::TimedOut);
    if cfg!(any(windows, target_os = "linux")) {
        assert_eq!(while_running, None);
    } else {
        assert_eq!(
            crate::process::live_git::using(&root).unwrap_err().kind(),
            std::io::ErrorKind::Unsupported
        );
        let visible = while_running.expect("an unverifiable owner does not hide the lock");
        assert_eq!(visible.repository, root.to_string_lossy());
        assert_eq!(visible.lock, lock.to_string_lossy());
        assert_eq!(visible.cause, "timeout");
        assert_eq!(visible.session, 0);
    }
    let stopped = crate::process::git::stopped(&plan, &out.outcome, started).unwrap();
    assert!(
        lock.exists(),
        "a commit stopped at its limit leaves index.lock"
    );
    // The stop ends the whole process tree, but a Git process that was just
    // ended can still be listed for a moment. What is under test is that the
    // leftover is listed once no Git works in the repository, so wait for
    // that (bounded) instead of inspecting at the instant of the stop.
    if cfg!(any(windows, target_os = "linux")) {
        let ending = std::time::Instant::now();
        let mut last = crate::process::live_git::using(&root);
        while matches!(last, Ok(crate::process::live_git::Using::Running(_)))
            && ending.elapsed() < Duration::from_secs(10)
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
            last = crate::process::live_git::using(&root);
        }
        assert!(
            !matches!(last, Ok(crate::process::live_git::Using::Running(_))),
            "the stopped commit's Git is still running in the repository: {last:?}"
        );
    }
    let found = service
        .locks
        .inspect(
            &stopped.directory,
            stopped.started,
            stopped.stopped,
            "timeout",
            0,
            crate::process::live_git::using,
        )
        .expect("the leftover is listed once no Git works in the repository");
    let blocked = git.run(&root, &["add", "a.txt"]).await.unwrap_err();
    assert!(blocked.contains("index.lock"), "{blocked}");
    let original = fs::read(&lock).unwrap();
    let removal = service.remove_leftover_lock(&Request {
        method: "POST".into(),
        path: "/api/git-lock-remove".into(),
        body: format!("{{\"id\":{}}}", found.id).into_bytes(),
        ..Default::default()
    });
    if cfg!(any(windows, target_os = "linux")) {
        let removed = removal.unwrap();
        assert_eq!(removed.status, 200);
        assert!(!lock.exists());
        git.run(&root, &["add", "a.txt"]).await.unwrap();
    } else {
        let refused = removal.unwrap_err();
        assert_eq!(refused.status, 409);
        assert_eq!(value_of(&refused)["error"], json!("git_unverifiable"));
        assert_eq!(fs::read(&lock).unwrap(), original);
        assert_eq!(service.locks.list(), vec![found]);
    }
}
/// The seam the turn-capture budget tests rely on: with the clock frozen a
/// budget is spent only by being expired, and one operation's expiry never
/// reaches another operation's budget. Real Git still runs under the fresh one.
#[tokio::test]
async fn a_frozen_budget_clock_expires_only_the_budget_that_was_expired() {
    use std::sync::atomic::Ordering;
    let (_dir, service, root) = repo().await;
    service.pin_git_clock();
    let fresh = Git::new(&service, 5);
    let mut spent = Git::new(&service, 5);
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(fresh.remaining(), Duration::from_secs(5));
    assert_eq!(spent.remaining(), Duration::from_secs(5));
    service
        .expire_next_git_resolution
        .store(true, Ordering::SeqCst);
    spent.expire_completed_resolution_for_test();
    assert_eq!(service.expired_git_resolutions.load(Ordering::SeqCst), 1);
    assert_eq!(spent.remaining(), Duration::ZERO);
    assert_eq!(fresh.remaining(), Duration::from_secs(5));
    // An expired budget refuses before any process is started.
    assert_eq!(
        spent.run(&root, &["rev-parse", "--git-dir"]).await,
        Err("git command timed out".into())
    );
    assert_eq!(
        fresh
            .run(&root, &["rev-parse", "--git-dir"])
            .await
            .unwrap()
            .trim(),
        ".git"
    );
    assert_eq!(fresh.remaining(), Duration::from_secs(5));
}
#[tokio::test]
async fn empty_repository_log_is_successful_empty_array() {
    let (_dir, service, root) = repo().await;
    let git = Git::new(&service, 5);
    let r = Request {
        query: "limit=2000&skip=-1".into(),
        ..Default::default()
    };
    let value = git.log(&r, &root, &root).await.unwrap();
    assert_eq!(value["commits"], json!([]));
    assert_eq!(value["limit"], 1000);
    assert_eq!(value["skip"], 0);
    assert_eq!(value["has_more"], false);
}
#[tokio::test]
async fn actual_synthetic_commit_status_show_log_and_refs() {
    let (_dir, service, root) = repo().await;
    fs::write(root.join("hello 日本語.md"), "one\ntwo\n").unwrap();
    let git = Git::new(&service, 20);
    let before = git.status(&root, &root).await.unwrap();
    assert_eq!(before["files"][0]["added"], Value::Null);
    let diff = git.diff(&root, &root, None).await.unwrap();
    assert_eq!(diff["files"][0]["added"], 2);
    let commit = git
        .commit(
            &root,
            &root,
            &GitRequest {
                subject: "docs: synthetic fixture".into(),
                body: "Only owned temporary data.".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(commit["files_changed"], 1);
    let hash = commit["hash"].as_str().unwrap();
    assert!(!hash.is_empty());
    let show = git.show(hash, &root, &root).await.unwrap();
    assert_eq!(show["subject"], "docs: synthetic fixture");
    assert_eq!(show["body"], "Only owned temporary data.");
    assert_eq!(show["files"][0]["path"], "hello 日本語.md");
    assert_eq!(show["files"][0]["added"], 2);
    let log = git.log(&Request::default(), &root, &root).await.unwrap();
    assert_eq!(log["commits"].as_array().unwrap().len(), 1);
    assert_eq!(log["commits"][0]["parents"], json!([]));
    assert_eq!(git.refs(&root).await.unwrap()["head"], "synthetic");
    assert_eq!(
        git.status(&root, &root).await.unwrap()["has_changes"],
        false
    );
    let no = git
        .commit(
            &root,
            &root,
            &GitRequest {
                subject: "empty".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
    assert_eq!(no.status, 400);
}
#[tokio::test]
async fn git_diff_from_subdirectory_uses_repo_root_pathspec() {
    let (_dir, service, root) = repo().await;
    fs::create_dir(root.join("sub")).unwrap();
    fs::write(root.join("top.md"), "old\n").unwrap();
    let git = Git::new(&service, 20);
    git.commit(
        &root,
        &root,
        &GitRequest {
            subject: "initial".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    fs::write(root.join("top.md"), "new\n").unwrap();
    let diff = git.diff(&root, &root.join("sub"), None).await.unwrap();
    assert!(diff["files"][0]["diff"].as_str().unwrap().contains("+new"));
}
#[tokio::test]
async fn display_reads_leave_the_index_and_its_lock_alone() {
    let (_dir, service, root) = repo().await;
    let git = Git::new(&service, 20);
    fs::write(root.join("same.md"), "same\n").unwrap();
    fs::write(root.join("edit.md"), "old\n").unwrap();
    fs::write(root.join("rename-me.md"), "a\nb\nc\nd\ne\n").unwrap();
    git.commit(
        &root,
        &root,
        &GitRequest {
            subject: "initial".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    git.run(&root, &["mv", "rename-me.md", "renamed.md"])
        .await
        .unwrap();
    fs::write(root.join("renamed.md"), "a\nb\nc\nd\ne\nf\n").unwrap();
    fs::write(root.join("edit.md"), "new\n").unwrap();
    // Same content, newer stat data: a refresh would rewrite the index.
    fs::File::options()
        .write(true)
        .open(root.join("same.md"))
        .unwrap()
        .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(30))
        .unwrap();
    let index = root.join(".git").join("index");
    let before = fs::read(&index).unwrap();
    let status = git.status(&root, &root).await.unwrap();
    let paths: Vec<_> = status["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(paths, ["edit.md", "renamed.md"]);
    assert_eq!(status["files"][0]["added"], 1);
    assert_eq!(status["files"][1]["added"], 1);
    let diff = git.diff(&root, &root, None).await.unwrap();
    assert!(diff["files"][0]["diff"].as_str().unwrap().contains("+new"));
    let (stat, patch, numstat) = git.message_inputs(&root).await;
    assert!(stat.contains("edit.md") && !stat.contains("same.md"));
    assert!(patch.contains("+new") && !patch.contains("same.md"));
    assert_eq!(fs::read(&index).unwrap(), before);
    assert!(!root.join(".git").join("index.lock").exists());
    // The entry refuses the porcelain read that would rewrite it.
    let refused = git
        .run(&root, &["diff", "--numstat", "HEAD", "--"])
        .await
        .unwrap_err();
    assert!(refused.contains("diff-index"), "{refused}");
    assert_eq!(fs::read(&index).unwrap(), before);
    // Control: the porcelain reads used before rewrite it in the same state,
    // so the unchanged index above is the display reads' doing. Their counts
    // must still match what the plumbing reads returned.
    let porcelain_numstat = porcelain(&service, &root, &["diff", "--numstat", "HEAD", "--"]);
    assert_ne!(fs::read(&index).unwrap(), before);
    let plumbing = git
        .run(&root, &["diff-index", "-M", "--numstat", "HEAD", "--"])
        .await
        .unwrap();
    assert_eq!(parse_numstat(&plumbing), parse_numstat(&porcelain_numstat));
    let unrenamed = porcelain(
        &service,
        &root,
        &["diff", "--numstat", "--no-renames", "HEAD", "--"],
    );
    assert_eq!(parse_numstat(&numstat), parse_numstat(&unrenamed));
}
#[tokio::test]
async fn turn_snapshot_uses_private_temporary_index_and_preserves_real_index() {
    let (_dir, service, root) = repo().await;
    fs::write(root.join("a.md"), "one\n").unwrap();
    let git = Git::new(&service, 20);
    git.commit(
        &root,
        &root,
        &GitRequest {
            subject: "initial".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let before = fs::read(root.join(".git/index")).unwrap();
    fs::write(root.join("a.md"), "two\n").unwrap();
    let tree = git
        .for_turn(&root, "synthetic-turn", true)
        .await
        .unwrap()
        .worktree_tree(&root)
        .await
        .unwrap();
    assert!(valid_revision(&tree));
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), before);
    let tmp = service.paths.root().join("tmp");
    assert_eq!(fs::read_dir(tmp).unwrap().count(), 0);
    let current = git
        .run(&root, &["diff", "--cached", "--name-only"])
        .await
        .unwrap();
    assert!(current.is_empty());
}
fn loose_objects(objects: &Path) -> std::collections::BTreeSet<PathBuf> {
    let mut found = std::collections::BTreeSet::new();
    let mut pending = vec![objects.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                found.insert(path);
            }
        }
    }
    found
}
#[tokio::test]
async fn audit_u4_s2_turn_snapshots_write_no_object_into_the_repository() {
    // An untracked, unignored secret is part of the turn, but its bytes go to
    // the turn's own store under the Hub root, never into the user's .git.
    let (_dir, service, root) = repo().await;
    let git = Git::new(&service, 20);
    fs::write(root.join("a.md"), "one\n").unwrap();
    git.commit(
        &root,
        &root,
        &GitRequest {
            subject: "initial".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let repository = loose_objects(&root.join(".git/objects"));
    fs::write(root.join("a.md"), "two\n").unwrap();
    fs::write(root.join(".env"), "SYNTHETIC_TOKEN=not-a-secret\n").unwrap();
    // Without a private store the snapshot is refused, not sent to .git.
    assert!(git.worktree_tree(&root).await.is_err());
    let turn = git.for_turn(&root, "synthetic-turn", true).await.unwrap();
    let start = turn.worktree_tree(&root).await.unwrap();
    fs::write(root.join(".env"), "SYNTHETIC_TOKEN=changed\n").unwrap();
    let end = turn.worktree_tree(&root).await.unwrap();
    assert_eq!(loose_objects(&root.join(".git/objects")), repository);
    let store = service
        .paths
        .root()
        .join(super::turns::TURN_OBJECTS)
        .join("synthetic-turn");
    assert!(!loose_objects(&store.join("objects")).is_empty());
    // The turn diff reads both trees through the same store.
    let diff = git
        .for_turn(&root, "synthetic-turn", false)
        .await
        .unwrap()
        .diff(&root, &root, Some((&start, &end)))
        .await
        .unwrap();
    let text = diff["files"][0]["diff"].as_str().unwrap();
    assert!(text.contains("+SYNTHETIC_TOKEN=changed"), "{text}");
    // Plain Git in the repository cannot see the snapshot.
    assert!(git.run(&root, &["cat-file", "-e", &end]).await.is_err());
    // A store that is gone is not recreated by a later read.
    service.clear_git_turn_objects();
    assert!(!store.exists());
    assert!(git.for_turn(&root, "synthetic-turn", false).await.is_err());
    assert!(!store.exists());
}
#[cfg(unix)]
#[tokio::test]
async fn untracked_symlink_diff_exposes_link_text_never_target_bytes() {
    use std::os::unix::fs::symlink;
    let (dir, service, root) = repo().await;
    let external = dir.path().join("outside-fixture");
    fs::write(&external, b"never appear in diff").unwrap();
    symlink(&external, root.join("link.md")).unwrap();
    let diff = Git::new(&service, 5)
        .diff(&root, &root, None)
        .await
        .unwrap();
    let text = diff["files"][0]["diff"].as_str().unwrap();
    assert!(text.contains("new file mode 120000"));
    assert!(!text.contains("never appear"));
}
#[cfg(unix)]
#[tokio::test]
async fn fake_network_command_receives_fixed_args_and_noninteractive_environment() {
    use std::os::unix::fs::PermissionsExt;
    let (_dir, mut service, root) = repo().await;
    let fake = root.join("fake-git");
    fs::write(&fake,"#!/bin/sh\nprintf '%s\\n' \"$GIT_TERMINAL_PROMPT\" \"$GIT_ASKPASS\"\nprintf '<%s>\\n' \"$@\"\n").unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
    service.git_executable = fake;
    let env = BTreeMap::from([
        ("GIT_TERMINAL_PROMPT".into(), Some("0".into())),
        ("GIT_ASKPASS".into(), Some("echo".into())),
    ]);
    let out = Git::new(&service, 5)
        .env(&root, &["push"], env, true, true)
        .await
        .unwrap();
    assert!(out.starts_with("0\necho\n"));
    assert!(out.ends_with("<push>\n"));
    assert!(!out.contains("--force"));
    assert!(out.contains(&format!("<{}>", root.display())));
}
#[test]
fn deterministic_suggestion_uses_symbols_scopes_weights_and_languages() {
    let files = vec![StatusFile {
        status: "M".into(),
        path: "internal/hub/example.go".into(),
        added: None,
        removed: None,
    }];
    let diff = "+++ b/internal/hub/example.go\n+func NewEndpoint() {\n+ mux.HandleFunc(\"/api/new\", handler)\n";
    let (subject, body) = suggest::suggest(&files, "", "", "", "en", &BTreeMap::new());
    assert_eq!(subject, "refactor(hub): rework example.go");
    assert_eq!(body, "1 file(s): 0 added / 1 modified / 0 deleted.");
    let (subject, body) = suggest::suggest(&files, "", "", "", "ja", &BTreeMap::new());
    assert_eq!(subject, "refactor(hub): example.go を整理");
    assert!(body.starts_with("ファイル 1 件"));
    let (subject, body) = suggest::suggest(&files, "", diff, "", "en", &BTreeMap::new());
    assert_eq!(subject, "feat(hub): add /api/new");
    assert!(body.contains("- API added: /api/new"));
}
#[test]
fn marker_scanner_tui_reflow_echo_latest_block_and_prompt_bytes() {
    use super::turns::{ai_prompt, extract_markers};
    assert!(extract_markers(&ai_prompt(false)).is_none());
    assert!(extract_markers(&ai_prompt(true)).is_none());
    let pair =
        extract_markers("●[MANY-AI-CLI-COMMIT]feat: synthetic\n\n│ body line[/MANY-AI-CLI-COMMIT]")
            .unwrap();
    assert_eq!(pair, ("feat: synthetic".into(), "body line".into()));
    assert_eq!(extract_markers("[MANY-AI-CLI-COMMIT]one[/MANY-AI-CLI-COMMIT]\n[MANY-AI-CLI-COMMIT]two[/MANY-AI-CLI-COMMIT]").unwrap().0,"two");
}
#[test]
fn per_route_git_bodies_ignore_fields_from_other_endpoints() {
    let body = br#"{"SESSION":3,"subject":false,"token":"synthetic","unknown":1e999}"#;
    assert_eq!(
        crate::proto::decode_http_json::<GitActionBody>(body)
            .unwrap()
            .0
            .session,
        3
    );
    assert!(crate::proto::decode_http_json::<GitCommitBody>(body).is_err());
}

#[cfg(unix)]
#[test]
fn git_turn_timestamps_preserve_source_local_offset() {
    const CHILD: &str = "MANY_AI_TEST_GIT_TURN_TIMEZONE";
    if std::env::var(CHILD).as_deref() == Ok("1") {
        let at =
            crate::proto::time::UNIX_EPOCH + std::time::Duration::new(1_700_000_000, 123_456_789);
        assert_eq!(
            super::turns::format_turn_timestamp(at).unwrap(),
            "2023-11-15T07:13:20+09:00"
        );
        return;
    }
    // Change TZ only in an owned test subprocess; concurrent tests never share
    // mutated process-global timezone state. Asia/Tokyo has no modern DST delta.
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "files::git::tests::git_turn_timestamps_preserve_source_local_offset",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .env("TZ", "Asia/Tokyo")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(String::from_utf8_lossy(&result.stdout).contains("1 passed"));
}

/// A shell script at `path` that appends a line to `marker` each time it runs.
/// Returned with forward slashes, which Git's shell accepts on every OS.
fn recorder(path: &Path, marker: &Path) -> String {
    let marker = marker.to_string_lossy().replace('\\', "/");
    fs::write(path, format!("#!/bin/sh\necho ran >> '{marker}'\nexit 0\n")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    path.to_string_lossy().replace('\\', "/")
}
#[tokio::test]
async fn hub_git_runs_no_program_the_repository_config_names() {
    // Audit U13: a folder's own .git (an unpacked archive, a shared folder)
    // can name programs. Hub Git that only looks or captures a turn runs none
    // of them; plain Git in the same repository does (the controls below).
    let (dir, service, root) = repo().await;
    let git = Git::new(&service, 20);
    let user = |subject: &str| GitRequest {
        subject: subject.into(),
        ..Default::default()
    };
    fs::write(root.join(".gitattributes"), "*.txt diff=record\n").unwrap();
    fs::write(root.join("a.txt"), "one\n").unwrap();
    git.commit(&root, &root, &user("base")).await.unwrap();
    let marker = |name: &str| dir.path().join(format!("ran-{name}.txt"));
    let fsmonitor = recorder(&dir.path().join("fsmonitor.sh"), &marker("fsmonitor"));
    let differ = recorder(&dir.path().join("differ.sh"), &marker("diff"));
    for (key, value) in [
        ("core.fsmonitor", fsmonitor.as_str()),
        ("diff.record.command", differ.as_str()),
        ("diff.record.textconv", differ.as_str()),
    ] {
        git.run(&root, &["config", key, value]).await.unwrap();
    }
    let hooks = root.join(".git").join("hooks");
    fs::create_dir_all(&hooks).unwrap();
    recorder(&hooks.join("post-index-change"), &marker("hook"));
    fs::write(root.join("a.txt"), "two\n").unwrap();
    git.status(&root, &root).await.unwrap();
    git.diff(&root, &root, None).await.unwrap();
    let turn_git = git.for_turn(&root, "synthetic-turn", true).await.unwrap();
    let tree = turn_git.worktree_tree(&root).await.unwrap();
    let head = git.head(&root).await;
    git.show(&head, &root, &root).await.unwrap();
    let turn = turn_git
        .diff(&root, &root, Some(("HEAD", &tree)))
        .await
        .unwrap();
    assert!(turn["files"][0]["diff"].as_str().unwrap().contains("+two"));
    for name in ["fsmonitor", "diff", "hook"] {
        assert!(
            !marker(name).exists(),
            "Hub Git ran the repository's {name}"
        );
    }
    // Controls: plain Git runs each of them here.
    porcelain(&service, &root, &["status", "--porcelain"]);
    assert!(marker("fsmonitor").exists(), "fsmonitor control");
    porcelain(&service, &root, &["show", "HEAD"]);
    assert!(marker("diff").exists(), "textconv control");
    porcelain(&service, &root, &["add", "-A"]);
    assert!(marker("hook").exists(), "post-index-change control");
    // The user's own commit from the Git tab keeps the repository's hooks.
    recorder(&hooks.join("pre-commit"), &marker("pre-commit"));
    git.commit(&root, &root, &user("second")).await.unwrap();
    assert!(
        marker("pre-commit").exists(),
        "the user's commit runs pre-commit"
    );
}
#[tokio::test]
async fn hub_git_runs_no_hook_or_filter_the_repository_names_by_a_name_of_its_own() {
    // Audit N09, N10: a config-defined hook and a filter driver carry a name
    // the repository chooses, so no fixed setting turns them off. Hub Git that
    // only looks or captures a turn asks for the names and runs neither; plain
    // Git in the same repository runs both (the controls below).
    let (dir, service, root) = repo().await;
    let git = Git::new(&service, 20);
    let user = |subject: &str| GitRequest {
        subject: subject.into(),
        ..Default::default()
    };
    fs::write(root.join(".gitattributes"), "*.txt filter=record\n").unwrap();
    fs::write(root.join("a.txt"), "one\n").unwrap();
    git.commit(&root, &root, &user("base")).await.unwrap();
    let marker = |name: &str| dir.path().join(format!("ran-{name}.txt"));
    let quoted = |script: String| format!("'{script}'");
    let hook = quoted(recorder(&dir.path().join("hook.sh"), &marker("hook")));
    // A clean filter passes its input on.
    let filter = dir.path().join("filter.sh");
    let filter_marker = marker("filter").to_string_lossy().replace('\\', "/");
    fs::write(
        &filter,
        format!("#!/bin/sh\necho ran >> '{filter_marker}'\ncat\n"),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&filter, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let filter = quoted(filter.to_string_lossy().replace('\\', "/"));
    for (key, value) in [
        ("hook.Audit Name.command", hook.as_str()),
        ("hook.Audit Name.event", "post-index-change"),
        ("filter.record.clean", filter.as_str()),
        ("filter.record.required", "true"),
    ] {
        git.run(&root, &["config", key, value]).await.unwrap();
    }
    fs::write(root.join("a.txt"), "two\n").unwrap();
    git.status(&root, &root).await.unwrap();
    git.diff(&root, &root, None).await.unwrap();
    let turn_git = git.for_turn(&root, "synthetic-turn", true).await.unwrap();
    let tree = turn_git.worktree_tree(&root).await.unwrap();
    let turn = turn_git
        .diff(&root, &root, Some(("HEAD", &tree)))
        .await
        .unwrap();
    assert!(turn["files"][0]["diff"].as_str().unwrap().contains("+two"));
    for name in ["hook", "filter"] {
        assert!(
            !marker(name).exists(),
            "Hub Git ran the repository's {name}"
        );
    }
    // Controls: plain Git runs both here.
    porcelain(&service, &root, &["add", "-A"]);
    assert!(marker("filter").exists(), "clean filter control");
    assert!(marker("hook").exists(), "config hook control");
}
#[tokio::test]
async fn per_file_diffs_match_each_name_literally() {
    // Audit U16: `a[b].txt` is not a glob that takes in `ab.txt`, and a name
    // Git would C-quote keeps its raw path, its own diff and its counts.
    let (_dir, service, root) = repo().await;
    let git = Git::new(&service, 20);
    let mut names = vec!["ab.txt", "a[b].txt", "hidden\u{7f}.js"];
    if cfg!(unix) {
        names.extend([":foo", "star*.txt", "q\"uote.txt", "x => y.txt", "a\tb.txt"]);
    }
    for name in &names {
        fs::write(root.join(name), "one\n").unwrap();
    }
    let user = |subject: &str| GitRequest {
        subject: subject.into(),
        ..Default::default()
    };
    git.commit(&root, &root, &user("base")).await.unwrap();
    for name in &names {
        fs::write(root.join(name), "one\ntwo\n").unwrap();
    }
    let check = |view: &str, value: &Value| {
        let files = value["files"].as_array().unwrap();
        assert_eq!(files.len(), names.len(), "{view}: {value}");
        for file in files {
            let path = file["path"].as_str().unwrap();
            assert!(
                names.contains(&path),
                "{view}: raw name expected, got {path:?}"
            );
            let diff = file["diff"].as_str().unwrap();
            assert_eq!(
                diff.matches("diff --git").count(),
                1,
                "{view} {path:?}: {diff}"
            );
            assert!(diff.contains("+two"), "{view} {path:?}: {diff}");
            assert_eq!(file["added"], 1, "{view} {path:?}");
        }
    };
    check("work tree", &git.diff(&root, &root, None).await.unwrap());
    let status = git.status(&root, &root).await.unwrap();
    for file in status["files"].as_array().unwrap() {
        assert_eq!(file["added"], 1, "status {file}");
    }
    git.commit(&root, &root, &user("second")).await.unwrap();
    let head = git.head(&root).await;
    check("commit", &git.show(&head, &root, &root).await.unwrap());
    let base = git.run(&root, &["rev-parse", "HEAD~1"]).await.unwrap();
    check(
        "trees",
        &git.diff(&root, &root, Some((base.trim(), &head)))
            .await
            .unwrap(),
    );
}
#[test]
fn z_parsers_read_renames_copies_and_binary_counts() {
    let names = parse_names_z("M\0a[b].txt\0R100\0old.txt\0new.txt\0C075\0src\0copy\0A\0x\ty\0");
    let got: Vec<_> = names
        .iter()
        .map(|f| (f.status.as_str(), f.path.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("M", "a[b].txt"),
            ("R", "new.txt"),
            ("C", "copy"),
            ("A", "x\ty")
        ]
    );
    let stats = parse_numstat_z(
        "1\t1\ta[b].txt\x000\t0\t\x00old.txt\x00new.txt\x00-\t-\tbin.png\x002\t0\tx => y.txt\x00",
    );
    assert_eq!(stats["a[b].txt"], (1, 1));
    assert_eq!(stats["new.txt"], (0, 0));
    assert!(!stats.contains_key("old.txt"));
    assert_eq!(stats["bin.png"], (0, 0));
    assert_eq!(stats["x => y.txt"], (2, 0));
    assert_eq!(literal_pathspec("a[b].txt"), ":(literal)a[b].txt");
}

#[test]
fn audit_n15_an_untracked_file_is_weighed_by_its_own_lines_from_the_repository_root() {
    // `git status` names files from the repository root, also when the
    // session works in a folder below it.
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("repo");
    std::fs::create_dir_all(root.join("sub").join("sub")).unwrap();
    std::fs::write(root.join("sub").join("new.txt"), "one\ntwo\nthree\n").unwrap();
    std::fs::write(root.join("sub").join("sub").join("new.txt"), "other\n").unwrap();
    assert_eq!(untracked_lines(&root, "sub/new.txt"), 3);
    // Joined onto the session's folder, the same name is a different file.
    assert_eq!(untracked_lines(&root.join("sub"), "sub/new.txt"), 1);
    // A last line without a line break counts; binary and missing files and
    // names that leave the repository weigh nothing.
    std::fs::write(root.join("tail.txt"), "one\ntwo").unwrap();
    std::fs::write(root.join("blob.bin"), b"a\0b\n").unwrap();
    std::fs::write(dir.path().join("outside.txt"), "one\n").unwrap();
    assert_eq!(untracked_lines(&root, "tail.txt"), 2);
    assert_eq!(untracked_lines(&root, "blob.bin"), 0);
    assert_eq!(untracked_lines(&root, "missing.txt"), 0);
    assert_eq!(untracked_lines(&root, "../outside.txt"), 0);
}

fn subject(subject: &str) -> GitRequest {
    GitRequest {
        subject: subject.into(),
        ..Default::default()
    }
}

/// Plain Git in `root` with the fixture's settings and nothing the Hub forces,
/// for controls. Its result does not matter, only what it starts.
fn plain(service: &FilesService, root: &Path, args: &[&str]) -> std::process::Output {
    let mut command = std::process::Command::new(&service.git_executable);
    command.arg("-C").arg(root).args(args);
    for (key, value) in &service.git_environment {
        match value {
            Some(value) => command.env(key, value),
            None => command.env_remove(key),
        };
    }
    command.output().unwrap()
}

#[tokio::test]
async fn audit_k01_hub_git_starts_no_transport_for_an_object_a_partial_clone_lacks() {
    // A folder's own .git can say it is a partial clone whose missing objects
    // come from `origin`, through a transport program of its choosing (here a
    // recorder; `synthetic.invalid` is never contacted). Git fetches a missing
    // object by itself, inside commands that only look. Hub Git that only
    // looks or captures a turn starts no transport.
    let (dir, service, root) = repo().await;
    let git = Git::new(&service, 20);
    fs::write(root.join("a.txt"), "one\n").unwrap();
    git.commit(&root, &root, &subject("base")).await.unwrap();
    let marker = dir.path().join("ran-transport.txt");
    let transport = format!("'{}'", recorder(&dir.path().join("transport.sh"), &marker));
    for (key, value) in [
        ("core.repositoryformatversion", "1"),
        ("extensions.partialClone", "origin"),
        ("remote.origin.url", "ssh://synthetic.invalid/repo"),
        ("remote.origin.promisor", "true"),
        ("core.sshCommand", transport.as_str()),
    ] {
        git.run(&root, &["config", key, value]).await.unwrap();
    }
    // HEAD names a commit this clone does not have.
    fs::write(
        root.join(".git")
            .join("refs")
            .join("heads")
            .join("synthetic"),
        format!("{}\n", "1".repeat(40)),
    )
    .unwrap();
    fs::write(root.join("a.txt"), "two\n").unwrap();
    // What the Hub runs unasked: the card's change count, the Git tab's
    // reads and a turn snapshot. They fail; what matters is what they start.
    let cwd = root.to_str().unwrap();
    let counted = crate::files::branch::GitBranchSource::changes(&service, cwd).await;
    assert_eq!(counted, (0, 0, 0));
    assert!(git.status(&root, &root).await.is_err());
    assert!(git.diff(&root, &root, None).await.is_err());
    let turn = git.for_turn(&root, "synthetic-turn", true).await.unwrap();
    let _ = turn.worktree_tree(&root).await;
    assert!(
        !marker.exists(),
        "Hub Git started the transport the repository names"
    );
    // A Git older than 2.45 ignores GIT_NO_LAZY_FETCH and still starts the
    // fetch; it allows no transport, so the fetch stops before the program.
    let mut plan = crate::process::git::GitCommand {
        executable: service.git_executable.clone(),
        args: ["-C", cwd, "status", "--porcelain"]
            .map(std::ffi::OsString::from)
            .to_vec(),
        cwd: root.clone(),
        env: service.git_environment.clone(),
        stdin: vec![],
        timeout: Duration::from_secs(20),
        output_cap: 1024 * 1024,
        pipe_drain_timeout: Duration::from_secs(10),
        user_action: false,
    }
    .plan()
    .unwrap();
    plan.env
        .insert(crate::process::git::NO_LAZY_FETCH.into(), None);
    let older = crate::process::run_capped(&plan, &Cancellation::default())
        .await
        .unwrap();
    assert_ne!(
        older.outcome,
        ExitOutcome::Exited {
            code: Some(0),
            signal: None
        }
    );
    assert!(
        String::from_utf8_lossy(&older.stderr).contains("not allowed"),
        "{}",
        String::from_utf8_lossy(&older.stderr)
    );
    assert!(!marker.exists(), "an older Git started the transport");
    // Control: plain Git in the same repository starts it.
    plain(&service, &root, &["status", "--porcelain"]);
    assert!(marker.exists(), "lazy fetch control");
}

/// A repository nested at `root/<name>` with one commit. Committed in `root`,
/// it is a submodule (a gitlink; no `.gitmodules` is needed); left alone, it
/// is a repository the work tree holds.
async fn nested(git: &Git<'_>, root: &Path, name: &str) -> PathBuf {
    let nested = root.join(name);
    fs::create_dir(&nested).unwrap();
    git.run(&nested, &["init", "-b", "synthetic"])
        .await
        .unwrap();
    fs::write(
        nested.join(".gitattributes"),
        "*.txt filter=record diff=record\n",
    )
    .unwrap();
    fs::write(nested.join("s.txt"), "alpha\n").unwrap();
    git.commit(&nested, &nested, &subject("nested"))
        .await
        .unwrap();
    nested
}

/// The nested repository's own config names a clean filter (`filter`), and
/// a tracked file in it changes without changing size: a Git that looks
/// inside hashes that file through the filter.
async fn arm(git: &Git<'_>, nested: &Path, filter: &str) {
    git.run(nested, &["config", "filter.record.clean", filter])
        .await
        .unwrap();
    let file = nested.join("s.txt");
    fs::write(&file, "gamma\n").unwrap();
    fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(std::time::SystemTime::now() + Duration::from_secs(10))
        .unwrap();
}

/// A recorder that passes its input on, as a clean filter must.
fn filter_recorder(dir: &Path, marker: &Path) -> String {
    let script = dir.join("filter.sh");
    let marker = marker.to_string_lossy().replace('\\', "/");
    fs::write(&script, format!("#!/bin/sh\necho ran >> '{marker}'\ncat\n")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
    }
    format!("'{}'", script.to_string_lossy().replace('\\', "/"))
}

#[tokio::test]
async fn audit_k02_hub_git_runs_no_filter_a_submodules_own_config_names() {
    // The names of the filters the Hub switches off come from the repository
    // it asks about; a submodule's own config is not read there. `status` and
    // `diff-index` start a Git inside each submodule, which reads it. Hub Git
    // that only looks starts none; a changed file of the repository itself
    // still counts.
    let (dir, service, root) = repo().await;
    let git = Git::new(&service, 20);
    fs::write(root.join("r.txt"), "root\n").unwrap();
    let sub = nested(&git, &root, "sub;module").await;
    git.commit(&root, &root, &subject("base")).await.unwrap();
    let marker = dir.path().join("ran-filter.txt");
    arm(&git, &sub, &filter_recorder(dir.path(), &marker)).await;
    fs::write(root.join("r.txt"), "root2\n").unwrap();
    let cwd = root.to_str().unwrap();
    let counted = crate::files::branch::GitBranchSource::changes(&service, cwd).await;
    let status = git.status(&root, &root).await.unwrap();
    git.diff(&root, &root, None).await.unwrap();
    git.message_inputs(&root).await;
    assert!(
        !marker.exists(),
        "Hub Git ran the filter the submodule's own config names"
    );
    assert_eq!(counted, (1, 1, 1));
    assert_eq!(status["files"][0]["path"], "r.txt");
    assert_eq!(status["files"].as_array().unwrap().len(), 1);
    // Control: plain Git in the same repository runs it.
    plain(&service, &root, &["status", "--porcelain"]);
    assert!(marker.exists(), "submodule filter control");
}

#[tokio::test]
async fn audit_k02_a_turn_snapshot_runs_no_filter_a_submodules_own_config_names() {
    // `add` looks inside each submodule it is given, through a Git that reads
    // the submodule's own config, and has no option against that. The turn's
    // `add` leaves the submodules out: they keep HEAD's commit, and every
    // other change is still captured. A repository nested in the work tree
    // that HEAD does not have is added without looking inside it.
    let (dir, service, root) = repo().await;
    let git = Git::new(&service, 20);
    fs::write(root.join("r.txt"), "root\n").unwrap();
    let sub = nested(&git, &root, "sub;module").await;
    git.commit(&root, &root, &subject("base")).await.unwrap();
    let later = nested(&git, &root, "later").await;
    let marker = dir.path().join("ran-filter.txt");
    let filter = filter_recorder(dir.path(), &marker);
    arm(&git, &sub, &filter).await;
    arm(&git, &later, &filter).await;
    fs::write(root.join("r.txt"), "root2\n").unwrap();
    let turn_git = git.for_turn(&root, "synthetic-turn", true).await.unwrap();
    let tree = turn_git.worktree_tree(&root).await.unwrap();
    assert!(
        !marker.exists(),
        "a turn snapshot ran the filter the submodule's own config names"
    );
    assert_eq!(
        turn_git
            .run(&root, &["ls-tree", &tree, "--", "sub;module"])
            .await
            .unwrap(),
        git.run(&root, &["ls-tree", "HEAD", "--", "sub;module"])
            .await
            .unwrap()
    );
    let turn = turn_git
        .diff(&root, &root, Some(("HEAD", &tree)))
        .await
        .unwrap();
    let files: Vec<&str> = turn["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file["path"].as_str().unwrap())
        .collect();
    assert_eq!(files, ["later", "r.txt"]);
    assert!(
        turn["files"][1]["diff"]
            .as_str()
            .unwrap()
            .contains("+root2")
    );
    // Control: plain Git's `add` in the same state runs it.
    plain(&service, &root, &["add", "-A"]);
    assert!(marker.exists(), "submodule filter control");
}

/// `git mktree -z` with `input` on stdin, outside `process::git`.
#[cfg(windows)]
fn mktree(service: &FilesService, root: &Path, input: &[u8]) -> String {
    use std::io::Write;
    let mut command = std::process::Command::new(&service.git_executable);
    command
        .arg("-C")
        .arg(root)
        .args(["mktree", "-z"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for (key, value) in &service.git_environment {
        match value {
            Some(value) => command.env(key, value),
            None => command.env_remove(key),
        };
    }
    let mut child = command.spawn().unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

#[cfg(windows)]
#[tokio::test]
async fn audit_k02_a_gitlink_its_exclusion_does_not_select_stops_the_snapshot() {
    // Git for Windows reads `\` in a pathspec as `/`. A gitlink named `a\b`
    // (a repository whose config turns core.protectNTFS off can hold one),
    // laid over the real submodule `a/b`, is not left out by
    // `:(exclude,literal)a\b`, and `add` looks inside the folder through a Git
    // that reads its own config. No snapshot is taken instead.
    let (dir, service, root) = repo().await;
    let git = Git::new(&service, 20);
    fs::write(root.join("r.txt"), "root\n").unwrap();
    fs::create_dir(root.join("a")).unwrap();
    let sub = nested(&git, &root, "a/b").await;
    git.commit(&root, &root, &subject("base")).await.unwrap();
    let commit = porcelain(&service, &sub, &["rev-parse", "HEAD"]);
    porcelain(&service, &root, &["config", "core.protectNTFS", "false"]);
    let mut entries = porcelain(&service, &root, &["ls-tree", "-z", "HEAD"]).into_bytes();
    entries.extend_from_slice(format!("160000 commit {}\ta\\b\0", commit.trim()).as_bytes());
    let tree = mktree(&service, &root, &entries);
    let crafted = porcelain(
        &service,
        &root,
        &[
            "commit-tree",
            &tree,
            "-p",
            "HEAD",
            "-m",
            "synthetic gitlink",
        ],
    );
    porcelain(&service, &root, &["update-ref", "HEAD", crafted.trim()]);
    let marker = dir.path().join("ran-filter.txt");
    arm(&git, &sub, &filter_recorder(dir.path(), &marker)).await;
    let turn_git = git.for_turn(&root, "synthetic-turn", true).await.unwrap();
    assert!(turn_git.worktree_tree(&root).await.is_err());
    assert!(
        !marker.exists(),
        "a turn snapshot looked inside a gitlink its exclusion did not select"
    );
    // Control: the same exclusions, given to plain Git's `add`, run it.
    porcelain(&service, &root, &["read-tree", "HEAD"]);
    plain(
        &service,
        &root,
        &[
            "add",
            "-A",
            "--",
            ".",
            ":(exclude,literal)a/b",
            ":(exclude,literal)a\\b",
        ],
    );
    assert!(marker.exists(), "backslash gitlink control");
}

#[tokio::test]
async fn audit_k02_a_shown_diff_starts_no_git_inside_a_submodule() {
    // `diff.submodule=diff` in the repository's config makes `diff`, `log`
    // and `show` start a `git diff` inside each changed submodule, which runs
    // the diff drivers the submodule's own config names. The Git tab's commit
    // view and a turn's diff show the submodule's commits only.
    let (dir, service, root) = repo().await;
    let git = Git::new(&service, 20);
    fs::write(root.join("r.txt"), "root\n").unwrap();
    let sub = nested(&git, &root, "sub").await;
    git.commit(&root, &root, &subject("one")).await.unwrap();
    let one = git.head(&root).await;
    fs::write(sub.join("s.txt"), "beta\n").unwrap();
    git.commit(&sub, &sub, &subject("nested two"))
        .await
        .unwrap();
    git.commit(&root, &root, &subject("two")).await.unwrap();
    let two = git.head(&root).await;
    let marker = dir.path().join("ran-diff.txt");
    let driver = format!("'{}'", recorder(&dir.path().join("diff.sh"), &marker));
    for (key, value) in [
        ("diff.record.textconv", driver.as_str()),
        ("diff.record.command", driver.as_str()),
    ] {
        git.run(&sub, &["config", key, value]).await.unwrap();
    }
    git.run(&root, &["config", "diff.submodule", "diff"])
        .await
        .unwrap();
    let shown = git.show(&two, &root, &root).await.unwrap();
    let turn = git.diff(&root, &root, Some((&one, &two))).await.unwrap();
    assert!(
        !marker.exists(),
        "Hub Git ran a diff driver the submodule's own config names"
    );
    assert_eq!(shown["files"][0]["path"], "sub");
    assert!(
        turn["files"][0]["diff"]
            .as_str()
            .unwrap()
            .contains("Subproject commit"),
        "{turn}"
    );
    // Control: plain Git in the same repository runs it.
    plain(&service, &root, &["show", &two]);
    assert!(marker.exists(), "submodule diff control");
}
