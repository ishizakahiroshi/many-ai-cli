//! What a session's row keeps for opening it again after it stops (the AI
//! CLI's own conversation id and ［すべて終了］'s end reason), driven through
//! the engine and the journal in the order the Hub calls them. Synthetic only.
use super::*;
use std::path::PathBuf;

const LAUNCHED: &str = "0a0a0a0a-0a0a-4a0a-8a0a-0a0a0a0a0a0a";
const RESUMED: &str = "0b0b0b0b-0b0b-4b0b-8b0b-0b0b0b0b0b0b";
const THREAD: &str = "0c0c0c0c-0c0c-4c0c-8c0c-0c0c0c0c0c0c";
const NEXT_THREAD: &str = "0d0d0d0d-0d0d-4d0d-8d0d-0d0d0d0d0d0d";

async fn register_as(
    f: &Fixture,
    provider: &str,
    pid: i64,
    agent_session_id: &str,
) -> Registration {
    let mut r = f
        .engine
        .register(
            RegisterRequest {
                message: proto::Message {
                    provider: provider.into(),
                    display_name: "Synthetic".into(),
                    cwd: "/fixture/project".into(),
                    agent_session_id: agent_session_id.into(),
                    pid,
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
        .unwrap();
    f.sink
        .apply(std::mem::take(&mut r.after_registered))
        .await
        .unwrap();
    r
}

fn row(f: &Fixture, session: LiveSessionId) -> (SessionOverview, SessionResumeMeta) {
    let overview = f.store.session_overview_by_live_session(session).unwrap();
    let meta = f.store.session_resume_meta(overview.id).unwrap();
    (overview, meta)
}

fn transcript(path: PathBuf, agent_session_id: &str) -> SessionObservation {
    SessionObservation::Transcript {
        path,
        agent_session_id: agent_session_id.into(),
        safe_offset: 0,
        grew_at: String::new(),
    }
}

fn saves_conversation(effects: &CoreEffects) -> bool {
    effects.0.iter().any(|effect| {
        matches!(
            effect,
            CoreEffect::PersistBound {
                effect: PersistenceEffect::AgentSession { .. },
                ..
            }
        )
    })
}

#[tokio::test]
async fn the_launch_conversation_is_saved_and_a_resumed_one_replaces_it() {
    let f = fixture();
    let r = register_as(&f, "claude", 31, LAUNCHED).await;
    assert_eq!(row(&f, r.binding.session).1.agent_session_id, LAUNCHED);
    // The transcript file of the launch itself writes nothing again.
    let dir = f._root.path().join("claude-projects");
    let same = f
        .engine
        .apply_observation(
            r.binding,
            transcript(dir.join(format!("{LAUNCHED}.jsonl")), LAUNCHED),
            now(),
        )
        .unwrap();
    assert!(!saves_conversation(&same));
    // `/resume` (or `/clear`): the session now follows another conversation.
    let resumed = f
        .engine
        .apply_observation(
            r.binding,
            transcript(dir.join(format!("{RESUMED}.jsonl")), RESUMED),
            now(),
        )
        .unwrap();
    assert!(saves_conversation(&resumed));
    f.sink.apply(resumed).await.unwrap();
    assert_eq!(row(&f, r.binding.session).1.agent_session_id, RESUMED);
    // Read again (the file grew): no second write.
    let again = f
        .engine
        .apply_observation(
            r.binding,
            transcript(dir.join(format!("{RESUMED}.jsonl")), RESUMED),
            now(),
        )
        .unwrap();
    assert!(!saves_conversation(&again));
}

#[tokio::test]
async fn a_codex_conversation_is_named_by_its_rollout_file_and_follows_a_new_thread() {
    let f = fixture();
    let r = register_as(&f, "codex", 32, "").await;
    assert_eq!(row(&f, r.binding.session).1.agent_session_id, "");
    let dir = f._root.path().join("codex-sessions");
    for id in [THREAD, NEXT_THREAD] {
        let effects = f
            .engine
            .apply_observation(
                r.binding,
                transcript(
                    dir.join(format!("rollout-2026-01-02T03-04-05-{id}.jsonl")),
                    "",
                ),
                now(),
            )
            .unwrap();
        f.sink.apply(effects).await.unwrap();
        assert_eq!(row(&f, r.binding.session).1.agent_session_id, id);
    }
    // A file name with no id, and no id held by the session: nothing is written.
    let effects = f
        .engine
        .apply_observation(
            r.binding,
            transcript(dir.join("synthetic.jsonl"), ""),
            now(),
        )
        .unwrap();
    assert!(!saves_conversation(&effects));
    assert_eq!(row(&f, r.binding.session).1.agent_session_id, NEXT_THREAD);
}

#[tokio::test]
async fn an_id_that_could_pass_as_an_option_or_a_path_is_never_saved() {
    let f = fixture();
    let r = register_as(&f, "copilot", 33, "--resume").await;
    assert_eq!(row(&f, r.binding.session).1.agent_session_id, "");
    let effects = f
        .engine
        .apply_observation(
            r.binding,
            transcript(PathBuf::from("synthetic.jsonl"), "../x"),
            now(),
        )
        .unwrap();
    assert!(!saves_conversation(&effects));
}

#[tokio::test]
async fn exit_all_marks_the_row_before_the_stop_and_neither_the_end_nor_a_hub_restart_replaces_it()
{
    let f = fixture();
    let ended = register_as(&f, "copilot", 41, "").await.binding;
    let left_open = register_as(&f, "copilot", 42, "").await.binding;
    let untouched = register_as(&f, "copilot", 43, "").await.binding;
    // `/api/kill-all`, per connected session: the mark, then the stop.
    for binding in [ended, left_open] {
        let mark = f.engine.mark_exit_all(binding.session).unwrap();
        f.sink.apply(mark).await.unwrap();
        let (overview, _) = row(&f, binding.session);
        assert_eq!(overview.end_reason, END_REASON_USER_EXIT_ALL);
        assert_eq!(
            overview.ended_at, "",
            "the row stays open until the session ends"
        );
        let stop = f
            .engine
            .stop(binding.session, StopReason::KillAll, now())
            .unwrap();
        f.sink.apply(stop).await.unwrap();
    }
    // The first wrapper reports its end (no reason) and its socket closes.
    let end = f
        .engine
        .observe_end(
            ended,
            SessionEnd {
                declared_state: "error".into(),
                exit_code: 1,
                reason: String::new(),
            },
            now(),
        )
        .unwrap();
    f.sink.apply(end).await.unwrap();
    let gone = f.engine.disconnected(ended, now()).unwrap();
    f.sink.apply(gone).await.unwrap();
    let (overview, _) = row(&f, ended.session);
    assert_eq!(overview.end_reason, END_REASON_USER_EXIT_ALL);
    assert_ne!(overview.ended_at, "");
    // The Hub exits before the second session's end is written; the next Hub
    // start closes what is still open.
    f.store
        .close_stale_sessions(now() + Duration::from_secs(60), "hub_restart")
        .unwrap();
    assert_eq!(
        row(&f, left_open.session).0.end_reason,
        END_REASON_USER_EXIT_ALL
    );
    assert_eq!(row(&f, untouched.session).0.end_reason, "hub_restart");
    assert_eq!(
        row(&f, ended.session).0.end_reason,
        END_REASON_USER_EXIT_ALL
    );
    // A session that already ended gets no mark.
    assert!(f.engine.mark_exit_all(ended.session).unwrap().0.is_empty());
}
