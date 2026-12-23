//! Continuing a session of an AI CLI that names no conversation to the Hub:
//! the conversation is found in the CLI's own record. Synthetic stores only;
//! no AI CLI runs (the native start is captured).
use super::resume_tests::{Fixture, settings};
use super::*;
use crate::{
    application::agent_history::ResumeSource,
    profile::{
        declared::install_test_registry,
        registry::{Registry, default_adapters, embedded_definitions},
    },
    proto::{
        core::{DbSessionId, SessionCardMeta, SessionStorage},
        provider::Layers,
    },
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::path::Path;

/// 2026-01-01T19:00:00Z, while the fixture's rows ran.
const DURING: i64 = 1_767_294_000_000;
const DURING_TEXT: &str = "2026-01-01T19:00:00Z";
const ADDED: &str = "synthetic-added";

fn added() -> crate::proto::provider::Definition {
    serde_json::from_value(json!({
        "schema_version":1,"id":ADDED,"display_name":"Synthetic","human_only":true,
        "launch":{"executable":"agy"},
        "permissions":{"modes":{"acceptEdits":["--mode","accept-edits"]},"choices":["default","acceptEdits"]}
    }))
    .unwrap()
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn database(path: &Path, schema: &str) -> Connection {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let db = Connection::open(path).unwrap();
    db.execute_batch(schema).unwrap();
    db
}

/// The id of the `n`th synthetic conversation of a layout.
fn id(source: ResumeSource, n: i64) -> String {
    match source {
        ResumeSource::OpencodeSqlite => format!("ses_synthetic{n}"),
        ResumeSource::GrokSessions => {
            let hex = format!("{:012x}", DURING + n * 1000);
            format!("{}-{}-7000-8000-{n:012}", &hex[..8], &hex[8..])
        }
        _ => format!("0f0f0f0f-0f0f-4f0f-8f0f-{n:012}"),
    }
}

/// One conversation, as each CLI keeps it: asked "synthetic request N",
/// answered "synthetic answer N".
fn keep(f: &Fixture, source: ResumeSource, n: i64) {
    let id = id(source, n);
    let cwd = f.project.to_string_lossy().into_owned();
    let asked = format!("synthetic request {n}");
    let answered = format!("synthetic answer {n}");
    let at = DURING + n * 1000;
    match source {
        ResumeSource::OpencodeSqlite => {
            let db = database(
                &f.home.join(".local/share/opencode/opencode.db"),
                "CREATE TABLE IF NOT EXISTS session(id TEXT, parent_id TEXT, directory TEXT, title TEXT, time_created INTEGER, time_updated INTEGER);
                 CREATE TABLE IF NOT EXISTS message(id TEXT, session_id TEXT, time_created INTEGER, data TEXT);
                 CREATE TABLE IF NOT EXISTS part(id TEXT, message_id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
            );
            db.execute(
                "INSERT INTO session VALUES(?1,NULL,?2,'synthetic title',?3,?3)",
                params![id, cwd, at],
            )
            .unwrap();
            for (role, text) in [("user", &asked), ("assistant", &answered)] {
                let message = format!("msg_{}{role}{n}", u8::from(role == "assistant"));
                db.execute(
                    "INSERT INTO message VALUES(?1,?2,?3,?4)",
                    params![message, id, at, json!({"role":role}).to_string()],
                )
                .unwrap();
                db.execute(
                    "INSERT INTO part VALUES(?1,?2,?3,?4,?5)",
                    params![
                        format!("prt_{role}{n}"),
                        message,
                        id,
                        at,
                        json!({"type":"text","text":text}).to_string()
                    ],
                )
                .unwrap();
            }
        }
        ResumeSource::GrokSessions => {
            // Grok names the folder by the escaped working directory.
            let folder: String = cwd
                .bytes()
                .map(|b| {
                    if b.is_ascii_alphanumeric() {
                        char::from(b).to_string()
                    } else {
                        format!("%{b:02X}")
                    }
                })
                .collect();
            write(
                &f.home
                    .join(".grok/sessions")
                    .join(folder)
                    .join(&id)
                    .join("chat_history.jsonl"),
                &format!(
                    "{}\n{}\n",
                    json!({"type":"user","content":format!("<user_query>{asked}</user_query>")}),
                    json!({"type":"assistant","content":answered})
                ),
            );
        }
        ResumeSource::CopilotStore => {
            let db = database(
                &f.home.join(".copilot/session-store.db"),
                "CREATE TABLE IF NOT EXISTS sessions(id TEXT, cwd TEXT, summary TEXT, created_at TEXT, updated_at TEXT);
                 CREATE TABLE IF NOT EXISTS turns(session_id TEXT, turn_index INTEGER, user_message TEXT, assistant_response TEXT, timestamp TEXT);",
            );
            db.execute(
                "INSERT INTO sessions VALUES(?1,?2,'synthetic title',?3,?3)",
                params![id, cwd, DURING_TEXT],
            )
            .unwrap();
            db.execute(
                "INSERT INTO turns VALUES(?1,0,?2,?3,?4)",
                params![id, asked, answered, DURING_TEXT],
            )
            .unwrap();
        }
        ResumeSource::CursorChats => {
            write(
                &f.home
                    .join(".cursor/chats/synthetic")
                    .join(&id)
                    .join("meta.json"),
                &json!({"cwd":cwd,"createdAtMs":at}).to_string(),
            );
            let line = |role: &str, text: String| {
                json!({"role":role,"message":{"content":[{"type":"text","text":text}]}}).to_string()
            };
            write(
                &f.home
                    .join(".cursor/projects/synthetic/agent-transcripts")
                    .join(&id)
                    .join(format!("{id}.jsonl")),
                &format!(
                    "{}\n{}\n",
                    line("user", format!("<user_query>{asked}</user_query>")),
                    line("assistant", answered)
                ),
            );
        }
        ResumeSource::AntigravitySummaries => {
            let root = f.home.join(".gemini/antigravity-cli");
            let db = database(
                &root.join("conversation_summaries.db"),
                "CREATE TABLE IF NOT EXISTS conversation_summaries(conversation_id TEXT, title TEXT, workspace_uris TEXT, parent_conversation_id TEXT, nesting_depth INTEGER, last_user_input_time TEXT, last_modified_time TEXT);",
            );
            let slashes = cwd.replace('\\', "/");
            let uri = format!("file:///{}", slashes.trim_start_matches('/'));
            let stamp = "2026-01-01 19:00:00.1234567+00:00";
            db.execute(
                "INSERT INTO conversation_summaries VALUES(?1,'synthetic title',?2,'',0,?3,?3)",
                params![id, json!([uri]).to_string(), stamp],
            )
            .unwrap();
            // A subagent's conversation is nobody's to continue.
            db.execute(
                "INSERT INTO conversation_summaries VALUES(?1,'synthetic child',?2,?3,1,?4,?4)",
                params![format!("child-{n}"), json!([uri]).to_string(), id, stamp],
            )
            .unwrap();
            let step = |kind: &str, source: &str, content: String| {
                json!({"type":kind,"source":source,"content":content,"created_at":DURING_TEXT})
                    .to_string()
            };
            write(
                &root
                    .join("brain")
                    .join(&id)
                    .join(".system_generated/logs/transcript.jsonl"),
                &format!(
                    "{}\n{}\n",
                    step(
                        "USER_INPUT",
                        "USER_EXPLICIT",
                        format!(
                            "<USER_REQUEST>\n{asked}\n</USER_REQUEST>\n<ADDITIONAL_METADATA>x</ADDITIONAL_METADATA>"
                        )
                    ),
                    step("PLANNER_RESPONSE", "MODEL", answered)
                ),
            );
        }
    }
}

const LAYOUTS: [(&str, ResumeSource); 5] = [
    ("opencode", ResumeSource::OpencodeSqlite),
    ("grok", ResumeSource::GrokSessions),
    ("copilot", ResumeSource::CopilotStore),
    ("cursor-agent", ResumeSource::CursorChats),
    (ADDED, ResumeSource::AntigravitySummaries),
];

fn fixture() -> Fixture {
    Fixture::with_added(vec![added()])
}

/// What the running Hub's lookups see, for the calls made on this thread.
fn installed() -> crate::profile::declared::TestRegistryGuard {
    install_test_registry(Registry::build(
        Layers {
            embedded: Some(embedded_definitions().unwrap()),
            user: Some(vec![added()]),
            ..Default::default()
        },
        &default_adapters(),
    ))
}

/// A stopped row in which the person asked something.
fn typed_row(f: &Fixture, provider: &str, conversation: &str) -> DbSessionId {
    let row = f.row(provider, conversation, &settings(), |_| {}, None);
    let live = LiveSessionId(900 + f.rows.get());
    f.storage
        .update_session_card_meta(
            live,
            SessionCardMeta {
                auto_title: "synthetic input".into(),
                ..Default::default()
            },
        )
        .unwrap();
    f.storage.end_session(
        live,
        "disconnected",
        "",
        super::resume_tests::now() + std::time::Duration::from_secs(f.rows.get() as u64),
    );
    row
}

/// The layouts' candidate ids of a refused press.
fn offered(body: &Value) -> Vec<String> {
    body["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["conversation_id"].as_str().unwrap().to_owned())
        .collect()
}

async fn listed_card(f: &Fixture, row: DbSessionId) -> Value {
    let list = f
        .service
        .conversations(f.storage.clone(), Some(f.history.clone()), 20, "")
        .unwrap();
    let list = serde_json::to_value(list).unwrap();
    list["cards"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["session_db_id"] == row.0)
        .cloned()
        .unwrap_or(Value::Null)
}

/// A child's conversation is the only one in the folder: it is not the
/// person's session's, so it is neither opened nor shown.
#[tokio::test]
async fn a_childs_conversation_is_never_taken_for_the_persons() {
    let _installed = installed();
    for (provider, source) in LAYOUTS {
        let f = fixture();
        let row = typed_row(&f, provider, "");
        f.row(
            provider,
            "",
            &settings(),
            |s| s.parent_session_id = LiveSessionId(1),
            Some(""),
        );
        keep(&f, source, 1);

        assert_eq!(
            listed_card(&f, row).await["first_request"],
            "",
            "{provider}"
        );
        let (status, body) = press(&f, row, "").await;
        assert_eq!(
            (status, body["reason"].as_str()),
            (409, Some("ambiguous_conversation")),
            "{provider} {body}"
        );
        assert!(f.started().is_empty(), "{provider}");
    }
}

/// Nothing is known to have been typed here: a conversation used in the folder
/// meanwhile (outside the Hub, say) is offered, not opened.
#[tokio::test]
async fn a_session_without_input_is_asked_about() {
    let _installed = installed();
    for (provider, source) in LAYOUTS {
        let f = fixture();
        let row = f.stopped(provider, "", &settings());
        keep(&f, source, 1);

        assert_eq!(
            listed_card(&f, row).await["first_request"],
            "",
            "{provider}"
        );
        let (status, body) = press(&f, row, "").await;
        assert_eq!(
            (status, body["reason"].as_str()),
            (409, Some("ambiguous_conversation")),
            "{provider} {body}"
        );
        assert_eq!(offered(&body), [id(source, 1)], "{provider}");
    }
}

/// The saved conversation was not used and another one was: both are offered,
/// the saved one first.
#[tokio::test]
async fn the_saved_conversation_stays_a_choice() {
    let _installed = installed();
    for (provider, source) in LAYOUTS {
        let f = fixture();
        let saved = id(source, 7);
        let row = typed_row(&f, provider, &saved);
        keep(&f, source, 1);

        let (status, body) = press(&f, row, "").await;
        assert_eq!(
            (status, body["reason"].as_str()),
            (409, Some("ambiguous_conversation")),
            "{provider} {body}"
        );
        assert_eq!(offered(&body), [saved.clone(), id(source, 1)], "{provider}");
        let (status, body) = press(&f, row, &saved).await;
        assert_eq!(status, 200, "{provider} {body}");
        assert_eq!(opened(&f), [saved], "{provider}");
    }
}

#[tokio::test]
async fn a_command_is_not_a_title() {
    let _installed = installed();
    let f = fixture();
    let source = ResumeSource::CopilotStore;
    let row = typed_row(&f, "copilot", "");
    keep(&f, source, 1);
    let db = Connection::open(f.home.join(".copilot/session-store.db")).unwrap();
    db.execute("UPDATE turns SET user_message='/model synthetic'", [])
        .unwrap();
    let stored = f.storage.session_card_row(row).unwrap().unwrap();
    let identity = f
        .service
        .recorded_identity(f.storage.as_ref(), &f.history, &stored)
        .unwrap();
    let digest = f.history.conversation_digest(&identity).unwrap();
    assert_eq!(
        (digest.first_request.as_str(), digest.silent),
        ("", true),
        "{digest:?}"
    );
    db.execute(
        "INSERT INTO turns VALUES(?1,1,'synthetic request 1','synthetic answer 1',?2)",
        params![id(source, 1), DURING_TEXT],
    )
    .unwrap();
    let digest = f.history.conversation_digest(&identity).unwrap();
    assert_eq!(digest.first_request, "synthetic request 1");
}

fn saved_lines(f: &Fixture, row: DbSessionId) -> (String, String) {
    let digest = f
        .storage
        .session_card_row(row)
        .unwrap()
        .unwrap()
        .card_digest;
    (digest.first_request, digest.last_line)
}

fn save_lines(f: &Fixture, on: bool) {
    let mut snapshot = f.service.config.snapshot().unwrap();
    snapshot.config.hub.save_conversation_lines = on;
    f.service
        .config
        .persist(snapshot.revision, snapshot.config)
        .unwrap();
    f.storage.set_session_card_lines_kept(on).unwrap();
}

#[tokio::test]
async fn conversation_lines_reach_the_database_only_when_the_person_asks() {
    let _installed = installed();
    let f = fixture();
    let row = typed_row(&f, "copilot", "");
    keep(&f, ResumeSource::CopilotStore, 1);
    let lines = (
        "synthetic request 1".to_owned(),
        "synthetic answer 1".to_owned(),
    );
    let none = (String::new(), String::new());

    // Off, as it starts: the screen and the search have them, the file not.
    let card = listed_card(&f, row).await;
    assert_eq!(card["first_request"], lines.0.as_str());
    assert_eq!(card["last_line"], lines.1.as_str());
    let found = f
        .service
        .conversations(f.storage.clone(), Some(f.history.clone()), 20, "request")
        .unwrap();
    assert_eq!(found.matched, 1);
    assert_eq!(saved_lines(&f, row), none);

    save_lines(&f, true);
    assert_eq!(
        listed_card(&f, row).await["first_request"],
        lines.0.as_str()
    );
    assert_eq!(saved_lines(&f, row), lines);

    save_lines(&f, false);
    assert_eq!(saved_lines(&f, row), none);
    assert_eq!(
        listed_card(&f, row).await["first_request"],
        lines.0.as_str()
    );
    assert_eq!(saved_lines(&f, row), none);
}
async fn press(f: &Fixture, row: DbSessionId, chosen: &str) -> (u16, Value) {
    f.call(
        "POST",
        "/api/session-cards/resume",
        json!({"db_session_id":row.0,"conversation_id":chosen}),
        true,
    )
    .await
}

fn opened(f: &Fixture) -> Vec<String> {
    f.started()
        .iter()
        .map(|start| match start.kind {
            WrappedStartKind::Resume { conversation, .. } => conversation.as_str().to_owned(),
            _ => panic!("not a continued session"),
        })
        .collect()
}

#[tokio::test]
async fn the_only_conversation_of_a_row_is_found_read_and_opened() {
    let _installed = installed();
    for (provider, source) in LAYOUTS {
        let f = fixture();
        let row = typed_row(&f, provider, "");
        keep(&f, source, 1);

        let stored = f.storage.session_card_row(row).unwrap().unwrap();
        let identity = f
            .service
            .recorded_identity(f.storage.as_ref(), &f.history, &stored)
            .unwrap();
        assert_eq!(identity.agent_session_id, id(source, 1), "{provider}");
        let chat = f.history.chat_for(&identity, "", "", "").unwrap();
        let texts: Vec<_> = chat["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["text"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            texts,
            ["synthetic request 1", "synthetic answer 1"],
            "{provider}"
        );
        let digest = f.history.conversation_digest(&identity).unwrap();
        assert_eq!(digest.first_request, "synthetic request 1", "{provider}");
        assert_eq!(digest.last_line, "synthetic answer 1", "{provider}");

        let (status, body) = press(&f, row, "").await;
        assert_eq!(
            (status, &body["status"]),
            (200, &json!("started")),
            "{provider} {body}"
        );
        assert_eq!(opened(&f), [id(source, 1)], "{provider}");
    }
}

#[tokio::test]
async fn two_conversations_at_the_same_time_are_asked_about_never_picked() {
    let _installed = installed();
    for (provider, source) in LAYOUTS {
        let f = fixture();
        let row = typed_row(&f, provider, "");
        keep(&f, source, 1);
        keep(&f, source, 2);

        for chosen in ["", "not-a-candidate"] {
            let (status, body) = press(&f, row, chosen).await;
            assert_eq!(
                (status, body["reason"].as_str()),
                (409, Some("ambiguous_conversation")),
                "{provider} {body}"
            );
            let candidates = body["candidates"].as_array().unwrap();
            assert_eq!(candidates.len(), 2, "{provider} {body}");
            for c in candidates {
                assert!(
                    c["title"]
                        .as_str()
                        .unwrap()
                        .starts_with("synthetic request"),
                    "{provider} {c}"
                );
                assert!(!c["started_at"].as_str().unwrap().is_empty(), "{provider}");
            }
            assert!(f.started().is_empty(), "{provider}");
        }
        let stored = f.storage.session_card_row(row).unwrap().unwrap();
        assert!(
            f.service
                .recorded_identity(f.storage.as_ref(), &f.history, &stored)
                .is_none(),
            "{provider}"
        );

        let (status, body) = press(&f, row, &id(source, 1)).await;
        assert_eq!(status, 200, "{provider} {body}");
        assert_eq!(opened(&f), [id(source, 1)], "{provider}");
    }
}

#[tokio::test]
async fn another_session_in_the_folder_at_that_time_leaves_one_conversation_uncertain() {
    let _installed = installed();
    for (provider, source) in LAYOUTS {
        let f = fixture();
        let row = typed_row(&f, provider, "");
        let (status, body) = press(&f, row, "").await;
        assert_eq!(
            (status, body["reason"].as_str()),
            (409, Some("no_conversation_id")),
            "{provider} {body}"
        );

        typed_row(&f, provider, "");
        keep(&f, source, 1);
        let (status, body) = press(&f, row, "").await;
        assert_eq!(
            (status, body["reason"].as_str()),
            (409, Some("ambiguous_conversation")),
            "{provider} {body}"
        );
        assert!(f.started().is_empty(), "{provider}");
    }
}
