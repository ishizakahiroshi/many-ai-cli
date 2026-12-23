//! The recent conversations, through the HTTP owner against a real (temporary)
//! database and synthetic records. Nothing is started.
use super::resume_tests::{CONVERSATION, Fixture, ids, settings};
use crate::proto::core::{DbSessionId, SessionCardMeta, SessionStorage};

async fn list(f: &Fixture, query: &str) -> serde_json::Value {
    let (status, body) = f
        .call(
            "GET",
            &format!("/api/session-cards?view=all{query}"),
            serde_json::Value::Null,
            true,
        )
        .await;
    assert_eq!(status, 200, "{body}");
    body
}
fn cards(body: &serde_json::Value, key: &str) -> Vec<serde_json::Value> {
    body[key].as_array().unwrap().clone()
}
fn conversation(n: usize) -> String {
    format!("0f0f0f0f-0f0f-4f0f-8f0f-{n:012}")
}
fn record(f: &Fixture, id: &str, lines: &[&str]) {
    let dir = crate::application::agent_history::claude_project_dir(
        f.service.config.runtime_paths(),
        &f.home.join(".claude"),
        &f.project.to_string_lossy(),
    )
    .unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{id}.jsonl")), lines.join("\n") + "\n").unwrap();
}
fn user(text: &str) -> String {
    serde_json::json!({"type":"user","message":{"content":text}}).to_string()
}
fn answer(text: &str) -> String {
    serde_json::json!({"type":"assistant","message":{"content":[{"type":"text","text":text}]}})
        .to_string()
}
/// What the person typed first, as the Hub keeps it.
fn typed(f: &Fixture, row_number: i64, text: &str) -> impl FnOnce() {
    let storage = f.storage.clone();
    let text = text.to_owned();
    move || {
        storage
            .update_session_card_meta(
                crate::proto::core::LiveSessionId(900 + row_number),
                SessionCardMeta {
                    auto_title: text,
                    ..Default::default()
                },
            )
            .unwrap();
    }
}
/// A stopped claude row without a label, its first input `text`.
fn row(f: &Fixture, id: &str, text: &str) -> DbSessionId {
    let typed = typed(f, f.rows.get() + 1, text);
    let db = f.row("claude", id, &settings(), |s| s.label = String::new(), None);
    typed();
    f.storage.end_session(
        crate::proto::core::LiveSessionId(900 + f.rows.get()),
        "disconnected",
        "",
        super::resume_tests::now() + std::time::Duration::from_secs(f.rows.get() as u64),
    );
    db
}

#[tokio::test]
async fn two_hundred_rows_are_counted_filtered_and_pinned() {
    let f = Fixture::new();
    let rows: Vec<_> = (1..=200)
        .map(|n| {
            f.row(
                "claude",
                &conversation(n),
                &settings(),
                |s| s.label = format!("synthetic-{n:03}"),
                Some("hub_restart"),
            )
        })
        .collect();
    let body = list(&f, "").await;
    assert_eq!(
        (&body["limit"], &body["total"], &body["matched"]),
        (&20.into(), &200.into(), &200.into())
    );
    assert_eq!(cards(&body, "cards").len(), 20);
    assert_eq!(cards(&body, "cards")[0]["title"], "synthetic-200");
    assert_eq!(cards(&list(&f, "&limit=150").await, "cards").len(), 150);

    // Words are all required; `*` and `?` stand for characters; the folder
    // counts too; old conversations outside the limit are found.
    for (query, expected) in [
        ("synthetic-007", 1),
        ("SYNTHETIC-00?", 9),
        ("syn*-1", 100),
        ("project%20-05", 10),
        ("project%20nothing", 0),
        ("syn(", 0),
    ] {
        let body = list(&f, &format!("&q={query}")).await;
        assert_eq!(body["matched"], expected, "{query}");
        assert_eq!(body["total"], 200, "{query}");
    }

    // Pinned: above the others, outside the limit.
    let oldest = rows[0];
    for (from_ui, status) in [(false, 403), (true, 200)] {
        let (got, _) = f
            .call(
                "POST",
                "/api/session-cards/pin",
                serde_json::json!({"db_session_id": oldest.0, "pinned": true}),
                from_ui,
            )
            .await;
        assert_eq!(got, status);
    }
    let body = list(&f, "&limit=5").await;
    assert_eq!(ids(&cards(&body, "pinned")), [oldest.0]);
    assert_eq!(cards(&body, "cards").len(), 5);
    assert_eq!(body["total"], 200);
    let (status, _) = f
        .call(
            "POST",
            "/api/session-cards/pin",
            serde_json::json!({"db_session_id": oldest.0, "pinned": false}),
            true,
        )
        .await;
    assert_eq!(status, 200);
    assert!(cards(&list(&f, "").await, "pinned").is_empty());
    let (status, _) = f
        .call(
            "POST",
            "/api/session-cards/pin",
            serde_json::json!({"db_session_id": 999_999, "pinned": true}),
            true,
        )
        .await;
    assert_eq!(status, 404);
    for bad in ["&limit=0", "&limit=x", "&limit=10001"] {
        let (status, _) = f
            .call(
                "GET",
                &format!("/api/session-cards?view=all{bad}"),
                serde_json::Value::Null,
                true,
            )
            .await;
        assert_eq!(status, 400, "{bad}");
    }
}

/// Closed rows are listed, a continued conversation is one card that keeps its
/// pin, and the titles and last lines come from the record.
#[tokio::test]
async fn closed_and_continued_conversations_are_one_card_each_with_their_lines() {
    let f = Fixture::new();
    record(
        &f,
        CONVERSATION,
        &[
            &user("<local-command-caveat>note</local-command-caveat>"),
            &user("first synthetic request ANTHROPIC_API_KEY=synthetic_secret"),
            &answer("first answer"),
            &user("more"),
            &answer("the last answer"),
        ],
    );
    let first = row(&f, CONVERSATION, "/model");
    f.storage.dismiss_session_card(first).unwrap();
    // The old screen's list leaves it out; the new one keeps it.
    assert!(f.cards().await.is_empty());
    let body = list(&f, "").await;
    let card = &cards(&body, "cards")[0];
    assert_eq!(card["session_db_id"], first.0);
    assert_eq!(card["closed"], true);
    assert_eq!(card["last_line"], "the last answer");
    assert!(
        card["title"]
            .as_str()
            .unwrap()
            .starts_with("first synthetic request")
    );
    assert!(!body.to_string().contains("synthetic_secret"));
    let kept = f.storage.session_card_row(first).unwrap().unwrap();
    assert!(!kept.card_digest.first_request.contains("synthetic_secret"));

    f.storage.set_session_cards_pinned(&[first], true).unwrap();
    let again = f.row(
        "claude",
        CONVERSATION,
        &settings(),
        |s| {
            s.label = String::new();
            s.resumed_from = Some(first);
        },
        Some("hub_restart"),
    );
    let body = list(&f, "").await;
    assert_eq!(body["total"], 1);
    assert_eq!(ids(&cards(&body, "pinned")), [again.0]);

    // While it runs it is in the live list, not here.
    f.row("claude", CONVERSATION, &settings(), |_| {}, None);
    assert_eq!(list(&f, "").await["total"], 0);
}

#[tokio::test]
async fn only_known_command_only_conversations_are_left_out() {
    let f = Fixture::new();
    let command = "<command-name>/model</command-name>";
    // The record holds only the command.
    record(&f, &conversation(1), &[&user(command)]);
    row(&f, &conversation(1), "/model");
    // No record at all, only an information command typed.
    row(&f, &conversation(2), "/usage");
    // A command the person wrote, which was answered.
    record(
        &f,
        &conversation(3),
        &[
            &user("<command-name>/ship</command-name>"),
            &answer("shipped"),
        ],
    );
    let custom = row(&f, &conversation(3), "/ship");
    // A sentence typed, the record gone.
    let gone = row(&f, &conversation(4), "please fix it");
    // A provider whose record says nothing here: kept.
    let other = f.row(
        "codex",
        "",
        &settings(),
        |s| s.label = String::new(),
        Some("hub_restart"),
    );
    let body = list(&f, "").await;
    let mut listed = ids(&cards(&body, "cards"));
    listed.sort_unstable();
    assert_eq!(listed, [custom.0, gone.0, other.0], "{body}");
    assert_eq!(body["total"], 3);
}

/// A database written before the list's columns gets them when it opens.
#[tokio::test]
async fn an_earlier_database_gains_the_list_columns_when_it_opens() {
    let f = Fixture::new();
    let kept = f.stopped("claude", CONVERSATION, &settings());
    f.storage.close().unwrap();
    let paths = f.service.config.runtime_paths();
    let mut folders = vec![paths.root().to_path_buf()];
    let mut database = None;
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|e| e == "db") {
                database = Some(path);
            }
        }
    }
    let connection = rusqlite::Connection::open(database.unwrap()).unwrap();
    for column in [
        "card_pinned",
        "card_digest_key",
        "card_first_request",
        "card_last_line",
        "card_record",
    ] {
        connection
            .execute_batch(&format!("ALTER TABLE sessions DROP COLUMN {column}"))
            .unwrap();
    }
    drop(connection);
    let storage = crate::storage::SqliteSessionStorage::open(
        paths,
        crate::proto::core::StorageOptions::baseline(paths.resource(crate::config::Resource::Logs)),
    )
    .unwrap();
    let rows = storage.session_conversation_rows().unwrap();
    assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), [kept]);
    assert!(!rows[0].card_pinned && rows[0].card_digest.key.is_empty());
    storage.close().unwrap();
}
