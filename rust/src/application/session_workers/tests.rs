use super::*;
use crate::application::agent_history::claude_project_name;
use std::fs;

#[test]
fn transcript_resolution_uses_registered_home_uuid_and_refuses_equal_time_tie() {
    let root = tempfile::tempdir().unwrap();
    let paths = RuntimePaths::trial(
        root.path(),
        49674,
        &root.path().join("../installed-transcript-fixture"),
    )
    .unwrap();
    let cwd = root.path().join("project");
    let vendor = root.path().join("owned-vendor");
    let mut identity = TranscriptSessionIdentity {
        provider: "claude".into(),
        cwd: cwd.to_string_lossy().into_owned(),
        claude_dir: vendor.to_string_lossy().into_owned(),
        started_at: "2026-10-05T00:00:00Z".into(),
        ..Default::default()
    };
    let dir = vendor
        .join("projects")
        .join(claude_project_name(&identity.cwd));
    fs::create_dir_all(&dir).unwrap();
    let id = "12345678-1234-1234-1234-123456789abc";
    let first = dir.join(format!("{id}.jsonl"));
    fs::write(
        &first,
        serde_json::json!({"cwd":identity.cwd,"timestamp":identity.started_at}).to_string() + "\n",
    )
    .unwrap();
    assert_eq!(
        transcript_path::resolve(&paths, &identity),
        Some(first.clone())
    );
    fs::copy(&first, dir.join("other.jsonl")).unwrap();
    assert!(transcript_path::resolve(&paths, &identity).is_none());
    identity.agent_session_id = id.into();
    assert_eq!(transcript_path::resolve(&paths, &identity), Some(first));
    identity.agent_session_id = "../../escape".into();
    assert!(transcript_path::resolve(&paths, &identity).is_none());
}
#[test]
fn trial_transcript_read_rejects_external_file_and_symlink_alias() {
    let root = tempfile::tempdir().unwrap();
    let trial = root.path().join("trial");
    fs::create_dir(&trial).unwrap();
    let paths = RuntimePaths::trial(&trial, 49673, &root.path().join("installed")).unwrap();
    let external = root.path().join("outside.jsonl");
    fs::write(&external, "synthetic\n").unwrap();
    assert!(transcript_path::check_trial_path(&paths, &external).is_err());
    let inside = trial.join("owned.jsonl");
    fs::write(&inside, "synthetic\n").unwrap();
    assert!(transcript_path::check_trial_path(&paths, &inside).is_ok());
    #[cfg(unix)]
    {
        let alias = trial.join("alias.jsonl");
        std::os::unix::fs::symlink(external, &alias).unwrap();
        assert!(transcript_path::check_trial_path(&paths, &alias).is_err());
    }
}

fn view(
    identity: &TranscriptSessionIdentity,
    peers: &[TranscriptSessionIdentity],
    released: &[ReleasedRollout],
) -> CodexThreadView {
    CodexThreadView {
        identity: identity.clone(),
        peers: peers.to_vec(),
        released: released.to_vec(),
    }
}
#[test]
fn trial_discovery_thread_follow_and_parser_refuse_outside_directory_alias() {
    use crate::application::session_observations::subagents::open_artifact;
    let temp = tempfile::tempdir().unwrap();
    let trial = temp.path().join("trial");
    let outside = temp.path().join("outside");
    fs::create_dir(&trial).unwrap();
    fs::create_dir(&outside).unwrap();
    let paths = RuntimePaths::trial(&trial, 49675, &temp.path().join("installed")).unwrap();
    let cwd = trial.join("project");
    let id = "12345678-1234-1234-1234-123456789abc";
    let project = outside
        .join("projects")
        .join(claude_project_name(&cwd.to_string_lossy()));
    fs::create_dir_all(&project).unwrap();
    let file = project.join(format!("{id}.jsonl"));
    let content =
        serde_json::json!({"cwd":cwd,"timestamp":"2026-10-05T00:00:00Z"}).to_string() + "\n";
    fs::write(&file, &content).unwrap();
    let alias = trial.join("vendor-alias");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, &alias).unwrap();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let status = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(&alias)
            .arg(&outside)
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
    let identity = TranscriptSessionIdentity {
        provider: "claude".into(),
        cwd: cwd.to_string_lossy().into(),
        claude_dir: alias.to_string_lossy().into(),
        agent_session_id: id.into(),
        started_at: "2026-10-05T00:00:00Z".into(),
        ..Default::default()
    };
    let linked = alias
        .join("projects")
        .join(claude_project_name(&cwd.to_string_lossy()))
        .join(format!("{id}.jsonl"));
    assert!(transcript_path::resolve(&paths, &identity).is_none());
    assert!(open_artifact(&paths, &linked).is_err());
    let codex = TranscriptSessionIdentity {
        provider: "codex".into(),
        native_log_path: linked.to_string_lossy().into(),
        codex_home: alias.to_string_lossy().into(),
        ..identity
    };
    assert!(transcript_path::resolve(&paths, &codex).is_none());
    assert_eq!(
        transcript_path::thread_switch(
            &paths,
            &view(&codex, &[], &[]),
            &linked,
            parse_rfc3339("2026-10-05T01:00:00Z").unwrap()
        ),
        (None, false)
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), content);
}
#[test]
fn codex_thread_follow_rejects_subagent_and_parallel_peer_then_selects_latest_user_thread() {
    use chrono::{Datelike, Local};
    let root = tempfile::tempdir().unwrap();
    let paths = RuntimePaths::trial(
        root.path(),
        49674,
        &root.path().join("../installed-transcript-fixture"),
    )
    .unwrap();
    let start = parse_rfc3339("2026-10-05T00:00:00Z").unwrap();
    let day = crate::proto::time::utc(start)
        .unwrap()
        .with_timezone(&Local);
    let dir = root
        .path()
        .join("sessions")
        .join(format!("{:04}", day.year()))
        .join(format!("{:02}", day.month()))
        .join(format!("{:02}", day.day()));
    fs::create_dir_all(&dir).unwrap();
    let write = |name: &str, stamp: &str, parent: &str| {
        let path = dir.join(name);
        fs::write(&path,serde_json::json!({"type":"session_meta","payload":{"cwd":"synthetic-cwd","timestamp":stamp,"parent_thread_id":parent,"thread_source":"user"}}).to_string()+"\n").unwrap();
        let modified = parse_rfc3339(stamp)
            .unwrap()
            .to_system_time_exact()
            .unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        path
    };
    let current = write("current.jsonl", "2026-10-05T00:00:00Z", "");
    let identity = TranscriptSessionIdentity {
        provider: "codex".into(),
        cwd: "synthetic-cwd".into(),
        codex_home: root.path().to_string_lossy().into_owned(),
        started_at: "2026-10-05T00:00:00Z".into(),
        native_log_path: current.to_string_lossy().into_owned(),
        ..Default::default()
    };
    write("subagent.jsonl", "2026-10-05T01:00:00Z", "parent");
    let now = parse_rfc3339("2026-10-05T03:00:00Z").unwrap();
    assert_eq!(
        transcript_path::thread_switch(&paths, &view(&identity, &[], &[]), &current, now),
        (None, false)
    );
    let next = write("next.jsonl", "2026-10-05T02:00:00Z", "");
    let peer = TranscriptSessionIdentity {
        provider: "codex".into(),
        cwd: identity.cwd.clone(),
        codex_home: identity.codex_home.clone(),
        started_at: "2026-10-04T00:00:00Z".into(),
        ..Default::default()
    };
    assert_eq!(
        transcript_path::thread_switch(&paths, &view(&identity, &[peer], &[]), &current, now),
        (None, true)
    );
    assert_eq!(
        transcript_path::thread_switch(&paths, &view(&identity, &[], &[]), &current, now),
        (Some(next), false)
    );
    fs::File::options()
        .write(true)
        .open(&current)
        .unwrap()
        .set_modified(now.to_system_time_exact().unwrap())
        .unwrap();
    assert_eq!(
        transcript_path::thread_switch(&paths, &view(&identity, &[], &[]), &current, now),
        (None, false)
    );
}
/// Windows keeps the modification time of a rollout Codex still holds open at
/// about its start. The conversation is still the one being written, so a
/// rollout that began later in the same directory is not its next thread.
#[test]
fn codex_thread_follow_reads_the_last_record_when_the_modification_time_stands_still() {
    use chrono::{Datelike, Local};
    let root = tempfile::tempdir().unwrap();
    let paths = RuntimePaths::trial(
        root.path(),
        49673,
        &root.path().join("../installed-transcript-fixture"),
    )
    .unwrap();
    let start = parse_rfc3339("2026-10-05T00:00:00Z").unwrap();
    let day = crate::proto::time::utc(start)
        .unwrap()
        .with_timezone(&Local);
    let dir = root
        .path()
        .join("sessions")
        .join(format!("{:04}", day.year()))
        .join(format!("{:02}", day.month()))
        .join(format!("{:02}", day.day()));
    fs::create_dir_all(&dir).unwrap();
    // Every file keeps the modification time of its own first record.
    let write = |name: &str, stamp: &str, later: &[String]| {
        let path = dir.join(name);
        let meta = serde_json::json!({"timestamp":stamp,"type":"session_meta","payload":{"cwd":"synthetic-cwd","timestamp":stamp,"thread_source":"user"}});
        let mut content = meta.to_string() + "\n";
        for line in later {
            content += line;
        }
        fs::write(&path, content).unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(
                parse_rfc3339(stamp)
                    .unwrap()
                    .to_system_time_exact()
                    .unwrap(),
            )
            .unwrap();
        path
    };
    let record = |stamp: &str, text: &str| {
        serde_json::json!({"timestamp":stamp,"type":"event_msg","payload":{"message":text}})
            .to_string()
            + "\n"
    };
    // The newest record sits behind one longer than the first tail window, and
    // the line being written at this moment is still unfinished.
    let current = write(
        "current.jsonl",
        "2026-10-05T00:00:00Z",
        &[
            record("2026-10-05T02:30:00Z", &"x".repeat(100 * 1024)),
            "{\"timestamp\":\"2026-10-05T02:31:".to_owned(),
        ],
    );
    write("other.jsonl", "2026-10-05T02:00:00Z", &[]);
    let identity = TranscriptSessionIdentity {
        provider: "codex".into(),
        cwd: "synthetic-cwd".into(),
        codex_home: root.path().to_string_lossy().into_owned(),
        started_at: "2026-10-05T00:00:00Z".into(),
        native_log_path: current.to_string_lossy().into_owned(),
        ..Default::default()
    };
    let peer = TranscriptSessionIdentity {
        started_at: "2026-10-04T00:00:00Z".into(),
        native_log_path: String::new(),
        ..identity.clone()
    };
    let now = parse_rfc3339("2026-10-05T03:00:00Z").unwrap();
    assert_eq!(
        transcript_path::thread_switch(
            &paths,
            &view(&identity, std::slice::from_ref(&peer), &[]),
            &current,
            now
        ),
        (None, false)
    );
    assert_eq!(
        transcript_path::thread_switch(&paths, &view(&identity, &[], &[]), &current, now),
        (None, false)
    );
    // An idle conversation: another session ran its own rollout meanwhile and
    // closed. That rollout is left behind, not this session's next thread.
    let later = write("later.jsonl", "2026-10-05T02:45:00Z", &[]);
    let released = [ReleasedRollout {
        path: later.to_string_lossy().into_owned(),
        released_at: parse_rfc3339("2026-10-05T02:50:00Z").unwrap(),
    }];
    for peers in [vec![peer.clone()], vec![]] {
        assert_eq!(
            transcript_path::thread_switch(
                &paths,
                &view(&identity, &peers, &released),
                &current,
                now
            ),
            (None, false)
        );
    }
    // Written to again after it was left: someone resumed it.
    fs::write(
        &later,
        fs::read_to_string(&later).unwrap() + &record("2026-10-05T02:55:00Z", "resumed"),
    )
    .unwrap();
    assert_eq!(
        transcript_path::thread_switch(&paths, &view(&identity, &[], &released), &current, now),
        (Some(later), false)
    );
}
#[test]
fn intent_line_keeps_next_and_unverified_and_leaves_the_board_tails_out() {
    assert_eq!(
        intent_text("done. 次: A 未検証: B").as_deref(),
        Some("次: A / 未検証: B")
    );
    assert_eq!(
        intent_text("done. 次: A 計画: docs/local/plan_x.md").as_deref(),
        Some("次: A")
    );
    assert_eq!(
        intent_text("done. 次: A 未検証: B 計画: docs/plan_x.md 成果: https://example.com/pull/1")
            .as_deref(),
        Some("次: A / 未検証: B")
    );
    assert_eq!(
        intent_text("done. 計画: docs/plan_x.md 次: A").as_deref(),
        Some("次: A")
    );
    assert_eq!(
        intent_text("done. 計画: docs/plan_x.md 未検証: B 成果: https://example.com/c/1")
            .as_deref(),
        Some("未検証: B")
    );
    assert_eq!(intent_text("done. 計画: docs/plan_x.md"), None);
    assert_eq!(intent_text("done."), None);
}

/// A transcript the session switched to (`/clear`, `/new`) is read from its
/// start as live when it was written moments ago, so a turn that ended in a
/// DONE block before the switch was noticed is not lost to the prime (which
/// reads only the last entry). A resumed, older conversation is still primed.
#[test]
fn a_switched_transcript_is_read_from_its_start_only_when_it_is_new() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("new.jsonl");
    fs::write(&path, "{}\n").unwrap();
    assert!(super::file_is_fresh(&fs::File::open(&path).unwrap()));
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_modified(old).unwrap();
    drop(file);
    assert!(!super::file_is_fresh(&fs::File::open(&path).unwrap()));
}
