//! Synthetic transcripts and synthetic repositories only.
use super::diff::{self, Area};
use super::label::Reason;
use super::transcripts::{self, Format, Limits, Records, Source};
use super::*;
use serde_json::json;
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

const SESSION_A: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const SESSION_B: &str = "bbbbbbbb-0000-4000-8000-000000000002";
const PROVIDER_A: &str = transcripts::CLAUDE;
const PROVIDER_B: &str = transcripts::CODEX;

fn lines(values: &[serde_json::Value]) -> String {
    values.iter().map(|v| v.to_string() + "\n").collect()
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// Read one transcript, as found below the source folder `root`.
fn read_one(format: Format, root: &Path, path: &Path, limits: &Limits) -> Records {
    let paths = RuntimePaths::production(root).unwrap();
    let mut records = Records::default();
    let size = fs::metadata(path).unwrap().len();
    transcripts::read_file(
        &paths,
        &Source {
            format,
            root: root.into(),
            home: "synthetic".into(),
        },
        path,
        size,
        Some(SystemTime::now()),
        limits,
        &mut records,
    );
    records
}

fn claude_edit(path: &str, at: &str, patch: &[&str]) -> serde_json::Value {
    json!({
        "type": "user",
        "timestamp": at,
        "toolUseResult": {
            "filePath": path,
            "oldString": "synthetic old",
            "newString": "synthetic new",
            "originalFile": "synthetic original",
            "structuredPatch": [{"oldStart": 1, "oldLines": 1, "newStart": 1, "newLines": 1, "lines": patch}],
            "userModified": false,
            "replaceAll": false
        }
    })
}

fn claude_create(path: &str, at: &str, content: &str) -> serde_json::Value {
    json!({
        "type": "user",
        "timestamp": at,
        "toolUseResult": {"type": "create", "filePath": path, "content": content, "structuredPatch": [], "originalFile": null}
    })
}

fn codex_meta(id: &str, cwd: &str) -> serde_json::Value {
    json!({"timestamp": "2026-12-01T00:00:00Z", "type": "session_meta", "payload": {"id": id, "cwd": cwd, "source": "cli"}})
}

fn codex_change(at: &str, status: &str, changes: serde_json::Value) -> serde_json::Value {
    json!({
        "timestamp": at,
        "type": "event_msg",
        "payload": {"type": "item_completed", "item": {"type": "FileChange", "id": "synthetic", "changes": changes, "status": status}}
    })
}

#[test]
fn claude_reader_keeps_known_edit_shapes_and_counts_unknown_ones() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp
        .path()
        .join("project")
        .join(format!("{SESSION_A}.jsonl"));
    let text = lines(&[
        json!({"type": "user", "cwd": "/synthetic/repo", "sessionId": SESSION_A}),
        claude_edit(
            "/synthetic/repo/a.md",
            "2026-12-01T00:00:01Z",
            &[" keep", "-old line here", "+new line here"],
        ),
        claude_create(
            "/synthetic/repo/new.md",
            "2026-12-01T00:00:02Z",
            "first line\nsecond line\n",
        ),
        json!({"type": "user", "toolUseResult": {"type": "update", "filePath": "/synthetic/repo/w.md", "content": "x",
            "structuredPatch": [{"oldStart": 1, "oldLines": 1, "newStart": 1, "newLines": 1, "lines": ["-before text", "+after text"]}]}}),
        // A failed tool call: a string, not an edit.
        json!({"type": "user", "toolUseResult": "Error: synthetic failure"}),
        // A read result: no top-level filePath.
        json!({"type": "user", "toolUseResult": {"type": "text", "file": {"filePath": "/synthetic/repo/a.md"}}}),
        // An edit in a shape the reader does not know.
        json!({"type": "user", "toolUseResult": {"filePath": "/synthetic/repo/odd.md", "edits": []}}),
    ]) + "{\"toolUseResult\": broken\n";
    write(&file, &text);
    let records = read_one(Format::Claude, temp.path(), &file, &Limits::default());
    assert_eq!(records.stats.edit_records, 3);
    assert_eq!(records.stats.unreadable, 2);
    assert!(records.unreadable_paths.contains("/synthetic/repo/odd.md"));
    let first = &records.edits[0];
    assert_eq!(first.writer.session, SESSION_A);
    assert_eq!(first.writer.agent, None);
    assert_eq!(first.added, ["new line here"]);
    assert_eq!(first.removed, ["old line here"]);
    assert_eq!(first.at, "2026-12-01T00:00:01Z");
    assert_eq!(records.edits[1].added, ["first line", "second line"]);
    assert_eq!(records.edits[2].path, "/synthetic/repo/w.md");
    let info = &records.sessions[&(PROVIDER_A.to_owned(), SESSION_A.to_owned())];
    assert_eq!(info.cwd.as_deref(), Some("/synthetic/repo"));
}

#[test]
fn claude_sub_agent_transcripts_belong_to_their_session() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp
        .path()
        .join("project")
        .join(SESSION_A)
        .join("subagents")
        .join("agent-helper1.jsonl");
    write(
        &file,
        &lines(&[claude_create(
            "/synthetic/repo/g.md",
            "2026-12-01T00:00:03Z",
            "golf line\n",
        )]),
    );
    let records = read_one(Format::Claude, temp.path(), &file, &Limits::default());
    assert_eq!(records.edits.len(), 1);
    assert_eq!(records.edits[0].writer.session, SESSION_A);
    assert_eq!(records.edits[0].writer.agent.as_deref(), Some("helper1"));
}

#[test]
fn an_oversized_claude_record_is_not_parsed_and_its_path_goes_unknown() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp
        .path()
        .join("project")
        .join(format!("{SESSION_A}.jsonl"));
    let mut big = claude_edit(
        "/synthetic/repo/big.md",
        "2026-12-01T00:00:01Z",
        &["+short line here"],
    );
    big["toolUseResult"]["originalFile"] = json!("x".repeat(4096));
    write(&file, &lines(&[big]));
    let limits = Limits {
        record_bytes: 1024,
        ..Limits::default()
    };
    let records = read_one(Format::Claude, temp.path(), &file, &limits);
    assert!(records.edits.is_empty());
    assert_eq!(records.stats.unreadable, 1);
    assert!(records.unreadable_paths.contains("/synthetic/repo/big.md"));
}

#[test]
fn codex_reader_keeps_applied_changes_and_drops_failed_ones() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp
        .path()
        .join(format!("rollout-2026-12-01T00-00-00-{SESSION_B}.jsonl"));
    write(
        &file,
        &lines(&[
            codex_meta(SESSION_B, "/synthetic/repo"),
            codex_change(
                "2026-12-01T00:00:01Z",
                "completed",
                json!({
                    "/synthetic/repo/added.md": {"type": "add", "content": "added one\nadded two\n"},
                    "/synthetic/repo/updated.md": {"type": "update", "unified_diff": "@@ -1 +1 @@\n-was here\n+is here\n", "move_path": null}
                }),
            ),
            codex_change(
                "2026-12-01T00:00:02Z",
                "failed",
                json!({
                    "/synthetic/repo/failed.md": {"type": "add", "content": "never applied\n"}
                }),
            ),
            codex_change(
                "2026-12-01T00:00:03Z",
                "completed",
                json!({
                    "/synthetic/repo/renamed.md": {"type": "rename", "to": "elsewhere"}
                }),
            ),
            json!({"timestamp": "2026-12-01T00:00:04Z", "type": "event_msg",
                "payload": {"type": "item_completed", "item": {"type": "fileChangeV2", "changes": {}}}}),
            // Another item kind is not an edit at all.
            json!({"timestamp": "2026-12-01T00:00:05Z", "type": "event_msg",
                "payload": {"type": "item_completed", "item": {"type": "AgentMessage", "text": "FileChange mentioned"}}}),
        ]),
    );
    let records = read_one(Format::Codex, temp.path(), &file, &Limits::default());
    assert_eq!(records.stats.edit_records, 2);
    assert_eq!(records.stats.failed_changes, 1);
    assert_eq!(records.stats.unreadable, 2);
    assert!(
        records
            .unreadable_paths
            .contains("/synthetic/repo/renamed.md")
    );
    let added = records
        .edits
        .iter()
        .find(|e| e.path.ends_with("added.md"))
        .unwrap();
    assert_eq!(added.added, ["added one", "added two"]);
    assert_eq!(added.writer.session, SESSION_B);
    let updated = records
        .edits
        .iter()
        .find(|e| e.path.ends_with("updated.md"))
        .unwrap();
    assert_eq!(
        (updated.added.clone(), updated.removed.clone()),
        (vec!["is here".to_owned()], vec!["was here".to_owned()])
    );
    assert!(!records.edits.iter().any(|e| e.path.ends_with("failed.md")));
}

#[test]
fn codex_old_apply_patch_counts_only_once_it_succeeded() {
    let patch = "*** Begin Patch\n*** Update File: notes.md\n@@\n-old note\n+new note\n*** Add File: fresh.md\n+fresh line\n*** End Patch";
    let call = |id: &str| {
        json!({"timestamp": "2026-12-01T00:00:01Z", "type": "response_item",
            "payload": {"type": "custom_tool_call", "name": "apply_patch", "call_id": id, "input": patch, "status": "completed"}})
    };
    let output = |id: &str, text: &str| {
        json!({"timestamp": "2026-12-01T00:00:02Z", "type": "response_item",
            "payload": {"type": "custom_tool_call_output", "call_id": id, "output": text}})
    };
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join(format!("rollout-x-{SESSION_B}.jsonl"));
    write(
        &file,
        &lines(&[
            codex_meta(SESSION_B, "/synthetic/repo"),
            call("ok"),
            output(
                "ok",
                "{\"output\":\"Success. Updated the following files:\\nM notes.md\\n\",\"metadata\":{\"exit_code\":0}}",
            ),
            call("bad"),
            output(
                "bad",
                "{\"output\":\"patch did not apply\",\"metadata\":{\"exit_code\":1}}",
            ),
        ]),
    );
    let records = read_one(Format::Codex, temp.path(), &file, &Limits::default());
    assert_eq!(records.stats.failed_changes, 1);
    assert_eq!(records.edits.len(), 2);
    let notes = records
        .edits
        .iter()
        .find(|e| e.path.ends_with("notes.md"))
        .unwrap();
    assert_eq!(
        Path::new(&notes.path),
        Path::new("/synthetic/repo").join("notes.md")
    );
    assert_eq!(notes.removed, ["old note"]);
    assert_eq!(notes.added, ["new note"]);
    assert!(transcripts::parse_apply_patch("not a patch").is_none());
}

#[test]
fn diff_parser_reads_hunks_binary_files_and_quoted_paths() {
    let text = concat!(
        "diff --git a/a.md b/a.md\n",
        "index 1111111..2222222 100644\n",
        "--- a/a.md\n",
        "+++ b/a.md\n",
        "@@ -2 +2,2 @@ heading\n",
        "-old\n",
        "+new\n",
        "++++ a line that starts with pluses\n",
        "@@ -9,0 +11 @@\n",
        "+appended\n",
        "\\ No newline at end of file\n",
        "diff --git a/img.png b/img.png\n",
        "new file mode 100644\n",
        "index 0000000..3333333\n",
        "Binary files /dev/null and b/img.png differ\n",
        "diff --git \"a/tab\\tname.md\" \"b/tab\\tname.md\"\n",
        "--- \"a/tab\\tname.md\"\n",
        "+++ \"b/tab\\tname.md\"\n",
        "@@ -1 +1 @@\n",
        "-x\n",
        "+y\n",
    );
    let hunks = diff::parse(text.as_bytes(), Area::Worktree, 1024);
    assert_eq!(hunks.len(), 4);
    assert_eq!(
        (
            hunks[0].old_start,
            hunks[0].old_lines,
            hunks[0].new_start,
            hunks[0].new_lines
        ),
        (2, 1, 2, 2)
    );
    assert_eq!(
        hunks[0].added,
        ["new", "+++ a line that starts with pluses"]
    );
    assert_eq!(hunks[1].new_start, 11);
    assert_eq!(hunks[1].added, ["appended"]);
    assert!(hunks[2].binary && hunks[2].path == "img.png");
    assert_eq!(hunks[3].path, "tab\tname.md");
    assert!(hunks.iter().all(|h| !h.fingerprint.is_empty()));
    let long = format!(
        "diff --git a/g b/g\n--- a/g\n+++ b/g\n@@ -0,0 +1 @@\n+{}\n",
        "z".repeat(2000)
    );
    assert!(diff::parse(long.as_bytes(), Area::Index, 1024)[0].oversized);
}

// Not `Repo`: `process::test_temp_order` matches structs by name, so the name
// would mark other `Repo` structs as owners of a temporary folder too.
struct SyntheticRepo {
    root: PathBuf,
    logs: PathBuf,
    env: BTreeMap<OsString, Option<OsString>>,
    _temp: tempfile::TempDir,
}

impl SyntheticRepo {
    fn new() -> Self {
        crate::process::git::test_gate::hold_real_git_slot();
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("work tree");
        fs::create_dir(&root).unwrap();
        let empty = temp.path().join("empty-git-config");
        fs::write(&empty, b"").unwrap();
        let env = BTreeMap::from([
            ("GIT_CONFIG_GLOBAL".into(), Some(empty.into_os_string())),
            ("GIT_CONFIG_NOSYSTEM".into(), Some("1".into())),
            ("GIT_AUTHOR_NAME".into(), Some("Synthetic Author".into())),
            ("GIT_AUTHOR_EMAIL".into(), Some("synthetic-author".into())),
            ("GIT_COMMITTER_NAME".into(), Some("Synthetic Author".into())),
            (
                "GIT_COMMITTER_EMAIL".into(),
                Some("synthetic-author".into()),
            ),
            ("GIT_INDEX_FILE".into(), None),
            ("GIT_DIR".into(), None),
            ("GIT_WORK_TREE".into(), None),
        ]);
        let logs = temp.path().join("homes");
        let repo = Self {
            _temp: temp,
            root,
            logs,
            env,
        };
        repo.git(&["init", "-q", "-b", "main"]);
        repo
    }

    /// Test setup only: a writing Git outside the command under test.
    fn git(&self, args: &[&str]) -> String {
        let mut command = std::process::Command::new(crate::files::resolve_git());
        command.arg("-C").arg(&self.root).args(args);
        for (key, value) in &self.env {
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

    fn file(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    fn path(&self, name: &str) -> String {
        self.file(name).to_string_lossy().into_owned()
    }

    fn put(&self, name: &str, text: &str) {
        write(&self.file(name), text);
    }

    fn runner(&self) -> GitRunner {
        GitRunner {
            executable: crate::files::resolve_git(),
            env: self.env.clone(),
            timeout: Duration::from_secs(60),
        }
    }

    fn sources(&self) -> Vec<Source> {
        vec![
            Source {
                format: Format::Claude,
                root: self.logs.join("claude").join("projects"),
                home: "home-a".into(),
            },
            Source {
                format: Format::Codex,
                root: self.logs.join("codex").join("sessions"),
                home: "home-b".into(),
            },
        ]
    }

    async fn owners(&self, session: Option<&str>, limits: Limits) -> Report {
        self.owners_with(session, limits, diff::UNTRACKED_TOTAL_CAP)
            .await
    }

    async fn owners_with(
        &self,
        session: Option<&str>,
        limits: Limits,
        untracked_total: u64,
    ) -> Report {
        let paths = RuntimePaths::production(self._temp.path()).unwrap();
        collect(
            &paths,
            &self.sources(),
            &self.runner(),
            &Options {
                dir: self.root.clone(),
                session: session.map(str::to_owned),
                limits,
                untracked_total,
            },
            &Cancellation::default(),
        )
        .await
        .unwrap()
    }
}

fn set_age(path: &Path, age: Duration) {
    let file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(SystemTime::now() - age).unwrap();
}

fn find<'a>(report: &'a Report, path: &str, area: Area) -> Vec<&'a HunkView> {
    report
        .hunks
        .iter()
        .filter(|h| h.path == path && h.area == area)
        .collect()
}

fn reason(hunk: &HunkView) -> Option<Reason> {
    match &hunk.label {
        LabelView::Unknown { reason, .. } => Some(*reason),
        _ => None,
    }
}

fn owner(hunk: &HunkView) -> &OwnerView {
    match &hunk.label {
        LabelView::Owned { owner } => owner,
        other => panic!("{} is not owned: {other:?}", hunk.path),
    }
}

#[tokio::test]
async fn hunks_get_single_child_mixed_and_unknown_labels_without_touching_the_index() {
    let repo = SyntheticRepo::new();
    repo.put("a.md", "alpha line one\nalpha line two\nalpha line three\n");
    repo.put("b.md", "bravo line one\nbravo line two\n");
    repo.put("c.md", "charlie one\ncharlie two\ncharlie three\n");
    repo.put("d.md", "delta original\n");
    repo.put("e.html", "<p>echo</p>\n");
    repo.put("f.md", "foxtrot one\n");
    repo.put("i.md", "india original\n");
    repo.put("old.md", "old original\n");
    repo.git(&["add", "."]);
    repo.git(&["commit", "-q", "-m", "synthetic base"]);

    // The work: A (Claude) edits a.md and c.md, creates h.md; A's sub-agent
    // creates g.md; B (Codex) edits b.md and c.md; nobody records the rest.
    repo.put(
        "a.md",
        "alpha line one\nalpha line two edited by A\nalpha line three\n",
    );
    repo.put(
        "b.md",
        "bravo line one\nbravo line two\nbravo appended by codex B\n",
    );
    repo.put(
        "c.md",
        "charlie one\ncharlie two by A\ncharlie two by B\ncharlie three\n",
    );
    repo.put("d.md", "delta original\ndelta added by nobody\n");
    repo.put(
        "e.html",
        &format!("<p>echo</p>\n<p>{}</p>\n", "x".repeat(20_000)),
    );
    repo.put("f.md", "foxtrot one\n}\n");
    repo.put("g.md", "golf written by a sub-agent\n");
    repo.put("h.md", "hotel created by A\nhotel appended by a script\n");
    repo.put("i.md", "india original\nindia edited in a huge record\n");
    repo.put("old.md", "old original\nold change nobody recorded\n");
    set_age(&repo.file("old.md"), Duration::from_secs(61 * 24 * 60 * 60));
    repo.git(&["add", "a.md", "b.md"]);

    let cwd = repo.root.to_string_lossy().into_owned();
    let project = repo
        .logs
        .join("claude")
        .join("projects")
        .join("synthetic-project");
    let mut huge = claude_edit(
        &repo.path("i.md"),
        "2026-12-01T00:00:09Z",
        &["+india edited in a huge record"],
    );
    huge["toolUseResult"]["originalFile"] = json!("y".repeat(80 * 1024));
    write(
        &project.join(format!("{SESSION_A}.jsonl")),
        &lines(&[
            json!({"type": "user", "cwd": cwd, "sessionId": SESSION_A}),
            claude_edit(
                &repo.path("a.md"),
                "2026-12-01T00:00:01Z",
                &[
                    " alpha line one",
                    "-alpha line two",
                    "+alpha line two edited by A",
                ],
            ),
            claude_edit(
                &repo.path("c.md"),
                "2026-12-01T00:00:02Z",
                &["-charlie two", "+charlie two by A"],
            ),
            claude_create(
                &repo.path("h.md"),
                "2026-12-01T00:00:03Z",
                "hotel created by A\n",
            ),
            claude_edit(
                &repo.path("e.html"),
                "2026-12-01T00:00:04Z",
                &["+<p>echo</p>"],
            ),
            huge,
        ]),
    );
    write(
        &project
            .join(SESSION_A)
            .join("subagents")
            .join("agent-helper1.jsonl"),
        &lines(&[claude_create(
            &repo.path("g.md"),
            "2026-12-01T00:00:05Z",
            "golf written by a sub-agent\n",
        )]),
    );
    let codex = repo
        .logs
        .join("codex/sessions/2026/12/01")
        .join(format!("rollout-2026-12-01T00-00-00-{SESSION_B}.jsonl"));
    write(
        &codex,
        &lines(&[
            codex_meta(SESSION_B, &cwd),
            codex_change(
                "2026-12-01T00:00:06Z",
                "completed",
                json!({
                    (repo.path("b.md")): {"type": "update", "unified_diff": "@@ -2,0 +3 @@\n+bravo appended by codex B\n", "move_path": null}
                }),
            ),
            codex_change(
                "2026-12-01T00:00:07Z",
                "completed",
                json!({
                    (repo.path("c.md")): {"type": "update", "unified_diff": "@@ -2,0 +3 @@\n+charlie two by B\n", "move_path": null}
                }),
            ),
        ]),
    );
    // Codex wrote an hour ago: read, but not recently active.
    set_age(&codex, Duration::from_secs(60 * 60));
    // A transcript past the retention period is not read at all.
    let expired = project.join("cccccccc-0000-4000-8000-000000000003.jsonl");
    write(
        &expired,
        &lines(&[claude_edit(
            &repo.path("d.md"),
            "2026-09-01T00:00:00Z",
            &["+delta added by nobody"],
        )]),
    );
    set_age(&expired, Duration::from_secs(61 * 24 * 60 * 60));

    let index = repo.root.join(".git").join("index");
    let index_before = fs::read(&index).unwrap();
    let limits = Limits {
        record_bytes: 64 * 1024,
        ..Limits::default()
    };
    let report = repo.owners(Some(SESSION_A), limits.clone()).await;
    assert_eq!(
        fs::read(&index).unwrap(),
        index_before,
        "the index must not change"
    );
    assert!(!repo.root.join(".git").join("index.lock").exists());

    let a = find(&report, "a.md", Area::Worktree);
    assert_eq!(a.len(), 1);
    let a_owner = owner(a[0]);
    assert_eq!(
        (a_owner.provider.as_str(), a_owner.session.as_str()),
        (PROVIDER_A, SESSION_A)
    );
    assert_eq!(a_owner.relation, Some(Relation::Mine));
    assert_eq!(a_owner.home, "home-a");
    assert_eq!(a_owner.last_edit, "2026-12-01T00:00:01Z");
    assert!(!a_owner.child);

    let b_owner = owner(find(&report, "b.md", Area::Worktree)[0]);
    assert_eq!(
        (b_owner.provider.as_str(), b_owner.session.as_str()),
        (PROVIDER_B, SESSION_B)
    );
    assert_eq!(b_owner.relation, Some(Relation::Other));

    match &find(&report, "c.md", Area::Worktree)[0].label {
        LabelView::Mixed { sessions } => {
            let ids: Vec<_> = sessions.iter().map(|s| s.session.as_str()).collect();
            assert_eq!(ids, [SESSION_A, SESSION_B]);
        }
        other => panic!("c.md should be mixed: {other:?}"),
    }
    assert_eq!(
        reason(find(&report, "d.md", Area::Worktree)[0]),
        Some(Reason::NoRecord)
    );
    assert_eq!(
        reason(find(&report, "e.html", Area::Worktree)[0]),
        Some(Reason::GeneratedSuspected)
    );
    assert_eq!(
        reason(find(&report, "f.md", Area::Worktree)[0]),
        Some(Reason::ShortLinesOnly)
    );
    let g = find(&report, "g.md", Area::Worktree);
    assert!(g[0].untracked);
    let g_owner = owner(g[0]);
    assert!(g_owner.child);
    assert_eq!(g_owner.agent.as_deref(), Some("helper1"));
    assert_eq!(g_owner.relation, Some(Relation::MyChild));
    assert_eq!(
        reason(find(&report, "h.md", Area::Worktree)[0]),
        Some(Reason::PartlyUnrecorded)
    );
    assert_eq!(
        reason(find(&report, "i.md", Area::Worktree)[0]),
        Some(Reason::UnreadableRecord)
    );
    assert_eq!(
        reason(find(&report, "old.md", Area::Worktree)[0]),
        Some(Reason::OlderThanRetention)
    );

    let s = &report.summary;
    assert_eq!(s.hunks, 10);
    assert_eq!((s.owned, s.mixed, s.unknown), (3, 1, 6));
    assert_eq!((s.mine, s.my_children, s.others), (1, 1, 1));
    assert_eq!(s.owned_by_child, 1);
    assert_eq!((s.staged, s.staged_not_mine), (2, 1));
    assert_eq!(report.records.stats.unreadable, 1);
    assert_eq!(report.records.stats.skipped_old, 1);
    assert_eq!(report.records.stats.transcripts, 3);
    // Unknown hunks come first.
    assert!(matches!(report.hunks[0].label, LabelView::Unknown { .. }));

    // Only A wrote its transcript recently in this work tree.
    let live: Vec<_> = report.live.iter().map(|l| l.session.as_str()).collect();
    assert_eq!(live, [SESSION_A]);

    let table = render(&report);
    assert!(table.contains("unknown 6 | mixed 1 | staged by others 1"));
    assert!(table.contains("(my child)"));
    assert!(table.contains("warning: 1 transcript records could not be read"));
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["hunks"][0]["label"]["kind"], "unknown");
    assert!(
        json["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["path"] == "a.md" && f["index_blob"].is_string())
    );

    // Without --session nobody is "mine", and every staged hunk counts.
    let anonymous = repo.owners(None, limits).await;
    assert_eq!(
        owner(find(&anonymous, "a.md", Area::Worktree)[0]).relation,
        None
    );
    assert_eq!(anonymous.summary.staged_not_mine, 2);
    assert!(render(&anonymous).contains("| staged 2 |"));
    assert_eq!(fs::read(&index).unwrap(), index_before);
}

#[tokio::test]
async fn fingerprint_follows_the_diff_and_blob_ids_follow_the_index() {
    let repo = SyntheticRepo::new();
    repo.put("note.md", "first\n");
    repo.git(&["add", "."]);
    repo.git(&["commit", "-q", "-m", "synthetic base"]);
    repo.put("note.md", "first\nsecond line\n");
    let one = repo.owners(None, Limits::default()).await;
    repo.put("note.md", "first\nsecond lime\n");
    let two = repo.owners(None, Limits::default()).await;
    assert_ne!(one.diff_fingerprint, two.diff_fingerprint);
    assert_ne!(one.hunks[0].fingerprint, two.hunks[0].fingerprint);
    assert_eq!(one.files[0].index_blob, two.files[0].index_blob);
    repo.git(&["add", "note.md"]);
    let three = repo.owners(None, Limits::default()).await;
    assert_ne!(two.files[0].index_blob, three.files[0].index_blob);
    assert_ne!(two.diff_fingerprint, three.diff_fingerprint);
}

#[tokio::test]
async fn an_unknown_session_and_a_repository_without_commits_are_handled() {
    let repo = SyntheticRepo::new();
    repo.put("first.md", "the very first file\n");
    let paths = RuntimePaths::production(repo._temp.path()).unwrap();
    let error = collect(
        &paths,
        &repo.sources(),
        &repo.runner(),
        &Options {
            dir: repo.root.clone(),
            session: Some("cccccccc-not-recorded".into()),
            limits: Limits::default(),
            untracked_total: diff::UNTRACKED_TOTAL_CAP,
        },
        &Cancellation::default(),
    )
    .await
    .unwrap_err();
    assert!(error.contains("no transcript"));
    let report = repo.owners(None, Limits::default()).await;
    assert_eq!(report.head, None);
    assert_eq!(report.hunks.len(), 1);
    assert!(report.hunks[0].untracked);
    assert_eq!(reason(&report.hunks[0]), Some(Reason::NoRecord));
}

#[test]
fn owners_arguments() {
    let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let parsed = parse(&args(&["--json", "--session", "abc"]))
        .unwrap()
        .unwrap();
    assert!(parsed.json);
    assert_eq!(parsed.session.as_deref(), Some("abc"));
    assert!(parse(&args(&["--help"])).unwrap().is_none());
    assert!(parse(&args(&["--session", " "])).is_err());
    assert!(parse(&args(&["stray"])).is_err());
    assert!(parse(&args(&["--stage-mine"])).is_err());
}

fn claude_call(id: &str, name: &str, input: serde_json::Value) -> serde_json::Value {
    json!({
        "type": "assistant",
        "sessionId": SESSION_A,
        "message": {"role": "assistant", "content": [{"type": "tool_use", "id": id, "name": name, "input": input}]}
    })
}

fn claude_result(id: &str, text: &str, is_error: bool) -> serde_json::Value {
    json!({
        "type": "user",
        "sessionId": SESSION_A,
        "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": id, "content": text, "is_error": is_error}]}
    })
}

/// `record` (a line with a `toolUseResult`) as the result of call `id`.
fn answering(mut record: serde_json::Value, id: &str) -> serde_json::Value {
    record["message"] = json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": id, "content": "synthetic"}]});
    record
}

#[test]
fn claude_workflow_agents_belong_to_their_session_and_edits_without_a_result_record_are_unreadable()
{
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("projects");
    let run = root
        .join("project")
        .join(SESSION_A)
        .join("subagents")
        .join("workflows")
        .join("run1");
    write(
        &run.join("agent-worker1.jsonl"),
        &lines(&[
            json!({"type": "user", "sessionId": SESSION_A, "agentId": "worker1", "cwd": "/synthetic/repo"}),
            claude_call(
                "call-edit",
                "Edit",
                json!({"file_path": "/synthetic/repo/w.md", "old_string": "before", "new_string": "after"}),
            ),
            claude_result(
                "call-edit",
                "The file /synthetic/repo/w.md has been updated successfully.",
                false,
            ),
            claude_call(
                "call-failed",
                "Write",
                json!({"file_path": "/synthetic/repo/failed.md", "content": "never written"}),
            ),
            json!({"type": "user", "toolUseResult": "Error: synthetic failure",
                "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "call-failed", "content": "<tool_use_error>synthetic</tool_use_error>", "is_error": true}]}}),
            claude_call("call-bash", "Bash", json!({"command": "echo synthetic"})),
            claude_result("call-bash", "synthetic", false),
        ]),
    );
    // Deeper than any known layout: counted, not read.
    write(
        &run.join("a").join("b").join("deep.jsonl"),
        &lines(&[claude_create("/synthetic/repo/deep.md", "", "deep line\n")]),
    );
    let paths = RuntimePaths::production(temp.path()).unwrap();
    let records = transcripts::read_all(
        &paths,
        &[Source {
            format: Format::Claude,
            root: root.clone(),
            home: "synthetic".into(),
        }],
        &Limits::default(),
        SystemTime::now(),
    );
    assert_eq!(records.stats.transcripts, 1);
    assert_eq!(records.stats.skipped_deep, 1);
    assert!(records.edits.is_empty());
    assert_eq!(records.stats.unreadable, 1);
    assert!(records.unreadable_paths.contains("/synthetic/repo/w.md"));
    assert!(
        !records
            .unreadable_paths
            .contains("/synthetic/repo/failed.md")
    );
    assert!(
        records
            .sessions
            .contains_key(&(PROVIDER_A.to_owned(), SESSION_A.to_owned()))
    );
    assert_eq!(records.sessions.len(), 1);
}

#[test]
fn claude_calls_are_followed_to_their_results() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp
        .path()
        .join("project")
        .join(format!("{SESSION_A}.jsonl"));
    write(
        &file,
        &lines(&[
            claude_call(
                "call-a",
                "Edit",
                json!({"file_path": "/synthetic/repo/a.sql", "old_string": "x", "new_string": "y"}),
            ),
            answering(
                claude_edit(
                    "/synthetic/repo/a.sql",
                    "2026-12-01T00:00:01Z",
                    &["--- old sql comment", "+-- new sql comment"],
                ),
                "call-a",
            ),
            // A condensed copy of the same result, without the record.
            json!({"type": "user", "sessionId": SESSION_A, "hash": "synthetic",
                "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "call-a", "content": "synthetic"}]}}),
            claude_call(
                "call-b",
                "Edit",
                json!({"file_path": "/synthetic/repo/b.md", "old_string": "x", "new_string": "y"}),
            ),
            // The record's keys renamed: the call's path goes unknown.
            answering(
                json!({"type": "user", "toolUseResult": {"path": "/synthetic/repo/b.md", "patch": []}}),
                "call-b",
            ),
            // A patch whose path is not a string, with no call seen.
            json!({"type": "user", "toolUseResult": {"filePath": 7, "structuredPatch": []}}),
            // A patch with no path at all, with no call seen.
            json!({"type": "user", "toolUseResult": {"file": "/synthetic/repo/c.md", "structuredPatch": []}}),
        ]),
    );
    let records = read_one(Format::Claude, temp.path(), &file, &Limits::default());
    assert_eq!(records.stats.edit_records, 1);
    assert_eq!(records.edits[0].removed, ["-- old sql comment"]);
    assert_eq!(records.edits[0].added, ["-- new sql comment"]);
    assert_eq!(records.stats.unreadable, 3);
    assert!(records.unreadable_paths.contains("/synthetic/repo/b.md"));
    assert!(!records.unreadable_paths.contains("/synthetic/repo/a.sql"));
}

#[test]
fn codex_file_change_items_under_unknown_records_are_unreadable() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join(format!("rollout-x-{SESSION_B}.jsonl"));
    write(
        &file,
        &lines(&[
            codex_meta(SESSION_B, "/synthetic/repo"),
            json!({"timestamp": "2026-12-01T00:00:01Z", "type": "event_msg",
                "payload": {"type": "item_started", "item": {"type": "FileChange", "changes": {}, "status": "in_progress"}}}),
            // A mention in text is not an item.
            json!({"timestamp": "2026-12-01T00:00:02Z", "type": "response_item",
                "payload": {"type": "message", "content": [{"type": "output_text", "text": "a FileChange item"}]}}),
            codex_change(
                "2026-12-01T00:00:03Z",
                "completed",
                json!({
                    "/synthetic/repo/q.sql": {"type": "update", "unified_diff": "--- a/q.sql\n+++ b/q.sql\n@@ -1 +1 @@\n--- old sql comment\n+-- new sql comment\n", "move_path": null}
                }),
            ),
        ]),
    );
    let records = read_one(Format::Codex, temp.path(), &file, &Limits::default());
    assert_eq!(records.stats.unreadable, 1);
    assert_eq!(records.stats.edit_records, 1);
    assert_eq!(records.edits[0].removed, ["-- old sql comment"]);
    assert_eq!(records.edits[0].added, ["-- new sql comment"]);
}

#[tokio::test]
async fn a_codex_child_is_my_child_and_both_live_sessions_show() {
    let repo = SyntheticRepo::new();
    repo.put("x.md", "xray one\n");
    repo.git(&["add", "."]);
    repo.git(&["commit", "-q", "-m", "synthetic base"]);
    repo.put("x.md", "xray one\nxray line by the codex child\n");
    let cwd = repo.root.to_string_lossy().into_owned();
    write(
        &repo
            .logs
            .join("claude/projects/synthetic-project")
            .join(format!("{SESSION_A}.jsonl")),
        &lines(&[json!({"type": "user", "cwd": cwd, "sessionId": SESSION_A})]),
    );
    write(
        &repo
            .logs
            .join("codex/sessions/2026/12/01")
            .join(format!("rollout-2026-12-01T00-00-00-{SESSION_B}.jsonl")),
        &lines(&[
            json!({"timestamp": "2026-12-01T00:00:00Z", "type": "session_meta", "payload": {
                "id": SESSION_B, "cwd": cwd,
                "source": {"subagent": {"thread_spawn": {"parent_thread_id": SESSION_A, "depth": 1}}}}}),
            codex_change(
                "2026-12-01T00:00:01Z",
                "completed",
                json!({
                    (repo.path("x.md")): {"type": "update", "unified_diff": "@@ -1,0 +2 @@\n+xray line by the codex child\n", "move_path": null}
                }),
            ),
        ]),
    );
    let report = repo.owners(Some(SESSION_A), Limits::default()).await;
    let x = owner(find(&report, "x.md", Area::Worktree)[0]);
    assert_eq!(x.session, SESSION_B);
    assert!(x.child);
    assert_eq!(x.relation, Some(Relation::MyChild));
    assert_eq!(report.summary.my_children, 1);
    let mut live: Vec<_> = report.live.iter().map(|l| l.session.as_str()).collect();
    live.sort();
    assert_eq!(live, [SESSION_A, SESSION_B]);
    assert!(!render(&report).contains("warning: transcripts left unread"));

    // With room for one transcript only, the table says one was left unread.
    let limits = Limits {
        max_files: 1,
        ..Limits::default()
    };
    let short = repo.owners(None, limits).await;
    assert_eq!(short.records.stats.skipped_budget, 1);
    assert!(render(&short).contains("warning: transcripts left unread: 1 over the reading budget"));
}

#[tokio::test]
async fn untracked_files_are_read_within_a_total_budget_and_links_are_not_followed() {
    let repo = SyntheticRepo::new();
    repo.put("base.md", "base\n");
    repo.git(&["add", "."]);
    repo.git(&["commit", "-q", "-m", "synthetic base"]);
    repo.put("u1.md", &"first untracked line\n".repeat(5));
    repo.put("u2.md", &"second untracked line\n".repeat(5));
    let report = repo.owners_with(None, Limits::default(), 150).await;
    let u1 = find(&report, "u1.md", Area::Worktree);
    let u2 = find(&report, "u2.md", Area::Worktree);
    assert_eq!(reason(u1[0]), Some(Reason::NoRecord));
    assert_eq!(reason(u2[0]), Some(Reason::GeneratedSuspected));

    // A link: its content is the target's name, never the target's text.
    let outside = repo._temp.path().join("outside.md");
    fs::write(&outside, "outside text recorded by A\n").unwrap();
    #[cfg(unix)]
    let linked = std::os::unix::fs::symlink(&outside, repo.file("link.md")).is_ok();
    #[cfg(windows)]
    let linked = std::os::windows::fs::symlink_file(&outside, repo.file("link.md")).is_ok();
    if !linked {
        // Creating links needs a privilege this machine may not grant.
        return;
    }
    write(
        &repo
            .logs
            .join("claude/projects/synthetic-project")
            .join(format!("{SESSION_A}.jsonl")),
        &lines(&[claude_create(
            &repo.path("link.md"),
            "2026-12-01T00:00:01Z",
            "outside text recorded by A\n",
        )]),
    );
    let report = repo.owners(None, Limits::default()).await;
    let link = find(&report, "link.md", Area::Worktree);
    assert!(link[0].untracked);
    assert_eq!(reason(link[0]), Some(Reason::NoRecord));
}

#[test]
fn the_text_table_escapes_control_characters_in_values() {
    assert_eq!(safe("a\u{1b}[31mb"), "a\\u{1b}[31mb");
    assert_eq!(safe("x\ny\rz\u{7f}\u{9b}"), "x\\ny\\rz\\u{7f}\\u{9b}");
    assert_eq!(safe("日本語/ok.md"), "日本語/ok.md");
}
