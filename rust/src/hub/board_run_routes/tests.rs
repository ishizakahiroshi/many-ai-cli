//! Board-run route tests over the board-run fixture (a synthetic board, a real
//! Git repository in a temporary folder and the scripted ACP agent).
use super::*;
use crate::application::board_runs::tests::{KEY, PICKER_KEY, REQUEST, fixture};
use serde_json::Value;

fn ask(method: &str, path: &str, key: Option<&str>, body: Value) -> Request {
    Request {
        method: method.into(),
        path: path.into(),
        host: "127.0.0.1:48888".into(),
        remote_addr: "127.0.0.1:50000".into(),
        headers: key
            .map(|key| vec![("Authorization".into(), format!("Bearer {key}"))])
            .unwrap_or_default(),
        body: if body.is_null() {
            Vec::new()
        } else {
            serde_json::to_vec(&body).unwrap()
        },
        ..Default::default()
    }
}

fn json_of(response: &Response) -> Value {
    serde_json::from_slice(&response.body).unwrap()
}

fn the_card() -> Value {
    json!({"project": "demo", "item_id": "backlog/1", "request_id": REQUEST})
}

#[test]
fn the_routes_are_recognized_and_served_by_the_owned_dispatcher() {
    let state = format!("{PREFIX}{REQUEST}");
    assert!(is_route(PATH));
    assert!(is_route(&state));
    for path in [
        PREFIX,
        "/api/board-runs/a/b",
        "/api/board-runsx",
        "/api/board-run",
    ] {
        assert!(!is_route(path), "{path}");
    }
    assert_eq!(methods(PATH), Some(&["POST"][..]));
    assert_eq!(methods(&state), Some(&["GET"][..]));
    assert!(crate::hub::router::needs_owned_request(PATH));
    assert!(crate::hub::router::needs_owned_request(&state));
}

/// The picker opens the card it took and reads how it went, with its key.
#[tokio::test]
async fn the_picker_opens_its_card_and_reads_how_it_went() {
    let f = fixture(true, true).await;
    let http = BoardRunHttp::new(f.runs.clone());
    f.answer_taken("synthetic-bot");
    let opened = http
        .handle_authenticated(&ask("POST", PATH, Some(PICKER_KEY), the_card()))
        .await;
    assert_eq!(
        opened.status,
        200,
        "{}",
        String::from_utf8_lossy(&opened.body)
    );
    let run = &json_of(&opened)["run"];
    assert_eq!(run["request_id"], REQUEST);
    assert_eq!(
        run["branch"],
        "many-ai-cli/board/backlog-1-REQ-20260102-0a0b0c0d"
    );
    f.until_state(REQUEST, "turn_ended").await;
    let state = http
        .handle_authenticated(&ask(
            "GET",
            &format!("{PREFIX}{REQUEST}"),
            Some(PICKER_KEY),
            Value::Null,
        ))
        .await;
    assert_eq!(state.status, 200);
    let run = &json_of(&state)["run"];
    assert_eq!(run["state"], "turn_ended");
    assert_eq!(run["summary"], "Finished the requested part.");
    assert_eq!(run["item_id"], "backlog/1");
    // Asked twice: refused, never opened again.
    let again = http
        .handle_authenticated(&ask("POST", PATH, Some(PICKER_KEY), the_card()))
        .await;
    assert_eq!(again.status, 409);
    assert_eq!(json_of(&again)["error"], "already_started");
    let unknown = http
        .handle_authenticated(&ask(
            "GET",
            &format!("{PREFIX}REQ-20260102-ffffffff"),
            Some(PICKER_KEY),
            Value::Null,
        ))
        .await;
    assert_eq!(unknown.status, 404);
    let bad = http
        .handle_authenticated(&ask(
            "POST",
            PATH,
            Some(PICKER_KEY),
            json!({"project": "demo", "item_id": "backlog/1", "request_id": REQUEST, "prompt": "x"}),
        ))
        .await;
    assert_eq!(bad.status, 400, "the caller cannot add words to the work");
    f.cancel.cancel();
}

/// Only the picker's key, from a program on this machine, gets in.
#[tokio::test]
async fn only_a_local_program_with_the_pickers_key_gets_in() {
    let f = fixture(true, true).await;
    let http = BoardRunHttp::new(f.runs.clone());
    let path = format!("{PREFIX}{REQUEST}");
    let good = ask("GET", &path, Some(PICKER_KEY), Value::Null);
    assert!(http.preflight(&good).is_ok());
    // No key, the writer key, a broken scheme, two Authorization headers.
    let mut twice = good.clone();
    twice
        .headers
        .push(("authorization".into(), format!("Bearer {PICKER_KEY}")));
    let mut basic = good.clone();
    basic.headers = vec![("Authorization".into(), format!("Basic {PICKER_KEY}"))];
    for (case, request) in [
        ("no key", ask("GET", &path, None, Value::Null)),
        ("writer key", ask("GET", &path, Some(KEY), Value::Null)),
        ("basic", basic),
        ("twice", twice),
    ] {
        let refused = http.preflight(&request).unwrap_err();
        assert_eq!(refused.status, 401, "{case}");
    }
    // From elsewhere, through a proxy, from a page, or with a query.
    let mut remote = good.clone();
    remote.remote_addr = "192.0.2.10:50000".into();
    let mut forwarded = good.clone();
    forwarded
        .headers
        .push(("X-Forwarded-For".into(), "192.0.2.10".into()));
    let mut foreign_host = good.clone();
    foreign_host.host = "board.example:48888".into();
    let mut page = good.clone();
    page.headers
        .push(("Origin".into(), "http://127.0.0.1:48888".into()));
    let mut cookie = good.clone();
    cookie
        .headers
        .push(("Cookie".into(), "ui=synthetic".into()));
    let mut query = good.clone();
    query.query = "token=synthetic".into();
    for (case, request) in [
        ("remote", remote),
        ("forwarded", forwarded),
        ("foreign host", foreign_host),
        ("page", page),
        ("cookie", cookie),
        ("query", query),
    ] {
        let refused = http.preflight(&request).unwrap_err();
        assert_eq!(refused.status, 403, "{case}");
    }
    let mut wrong_method = good.clone();
    wrong_method.method = "POST".into();
    assert_eq!(http.preflight(&wrong_method).unwrap_err().status, 405);
    let listing = ask("GET", PATH, Some(PICKER_KEY), Value::Null);
    assert_eq!(http.preflight(&listing).unwrap_err().status, 405);
    // A refused request opens nothing, even with the board saying yes.
    f.answer_taken("synthetic-bot");
    let refused = http
        .handle_authenticated(&ask("POST", PATH, Some(KEY), the_card()))
        .await;
    assert_eq!(refused.status, 401);
    assert!(matches!(
        f.runs.state(REQUEST),
        Err(BoardRunError::NotFound)
    ));
    f.cancel.cancel();
}

/// Without board-runs.json the routes are closed, whatever is presented.
#[tokio::test]
async fn without_the_file_the_routes_are_closed() {
    let f = fixture(false, true).await;
    let http = BoardRunHttp::new(f.runs.clone());
    let refused = http
        .preflight(&ask("POST", PATH, Some(PICKER_KEY), the_card()))
        .unwrap_err();
    assert_eq!(refused.status, 503);
    f.cancel.cancel();
}
