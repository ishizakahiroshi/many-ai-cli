use super::*;
use crate::{
    config::{Config, ConfigStore},
    proto::provider::{LaunchDefinition, PermissionsDefinition},
};
use std::sync::Arc;

fn setup() -> (tempfile::TempDir, RuntimePaths, ProviderRegistryStore) {
    let temp = tempfile::tempdir().unwrap();
    let paths = RuntimePaths::trial(
        temp.path(),
        49820,
        &temp.path().join("../installed-provider-confirm-fixture"),
    )
    .unwrap();
    let config = Arc::new(ConfigStore::new(paths.clone(), Config::default()).unwrap());
    let store = ProviderRegistryStore::new(&paths, config).unwrap();
    (temp, paths, store)
}
fn definition(id: &str) -> Definition {
    Definition {
        schema_version: 1,
        id: id.into(),
        display_name: "Fixture".into(),
        launch: Some(LaunchDefinition {
            executable: "fixture-agent".into(),
            ..Default::default()
        }),
        ..Default::default()
    }
}
fn post(def: &Definition) -> Request {
    Request {
        method: "POST".into(),
        path: "/api/providers".into(),
        query: "token=synthetic-secret-token".into(),
        body: serde_json::to_vec(def).unwrap(),
        ..Default::default()
    }
}
fn call(method: &str, path: &str) -> Request {
    Request {
        method: method.into(),
        path: path.into(),
        ..Default::default()
    }
}
fn proof() -> VerifiedUiOrigin {
    VerifiedUiOrigin::after_server_verification(crate::proto::core::AuthEpoch(1))
}
fn run(
    request: &Request,
    c: &ProviderConfirmations,
    store: &ProviderRegistryStore,
    paths: &RuntimePaths,
    ui: Option<&VerifiedUiOrigin>,
) -> Outcome {
    handle(request, c, store, paths, ui, &|_| true, &|_, _, _| {}).unwrap()
}
fn body(response: &Response) -> Value {
    serde_json::from_slice(&response.body).unwrap()
}
fn registered(store: &ProviderRegistryStore, id: &str) -> bool {
    store.snapshot().unwrap().registry.lookup(id).is_some()
}

#[test]
fn without_the_proof_an_add_waits_and_nothing_is_written() {
    let (_t, paths, store) = setup();
    let c = ProviderConfirmations::default();
    let outcome = run(&post(&definition("waits")), &c, &store, &paths, None);
    assert_eq!(outcome.response.status, 202);
    let id = outcome.pending.expect("a confirmation is waiting");
    assert_eq!(body(&outcome.response)["pending_confirmation"], id.as_str());
    assert!(!registered(&store, "waits"));
    // The dashboard can read it, without the Hub token it was asked with.
    let listed = run(&call("GET", PREFIX), &c, &store, &paths, None);
    let listed = body(&listed.response);
    assert_eq!(listed["pending"][0]["id"], id.as_str());
    assert_eq!(listed["pending"][0]["summary"]["kind"], "add");
    assert_eq!(listed["pending"][0]["summary"]["id"], "waits");
    assert_eq!(listed["pending"][0]["summary"]["command"], "fixture-agent");
    assert!(!listed.to_string().contains("synthetic-secret-token"));
}

#[test]
fn an_approval_with_the_proof_applies_the_stored_request() {
    let (_t, paths, store) = setup();
    let c = ProviderConfirmations::default();
    let id = run(&post(&definition("approved")), &c, &store, &paths, None)
        .pending
        .unwrap();
    let approve = call("POST", &format!("{PREFIX}/{id}/approve"));
    let approved = run(&approve, &c, &store, &paths, Some(&proof()));
    assert_eq!(approved.response.status, 200);
    assert!(registered(&store, "approved"));
    let (applied_request, applied_response) = approved.applied.expect("the applied request");
    assert_eq!(applied_request.path, "/api/providers");
    assert_eq!(applied_response.status, 201);
    // The CLI that polls hears what was applied.
    let state = body(
        &run(
            &call("GET", &format!("{PREFIX}/{id}")),
            &c,
            &store,
            &paths,
            None,
        )
        .response,
    );
    assert_eq!(state["state"], "applied");
    assert_eq!(state["status"], 201);
    // Answered once only.
    let again = run(&approve, &c, &store, &paths, Some(&proof()));
    assert_eq!(again.response.status, 404);
}

#[test]
fn an_approval_without_the_proof_is_rejected_and_the_change_keeps_waiting() {
    let (_t, paths, store) = setup();
    let c = ProviderConfirmations::default();
    let id = run(&post(&definition("unproven")), &c, &store, &paths, None)
        .pending
        .unwrap();
    for action in ["approve", "deny"] {
        let refused = run(
            &call("POST", &format!("{PREFIX}/{id}/{action}")),
            &c,
            &store,
            &paths,
            None,
        );
        assert_eq!(refused.response.status, 403, "{action}");
        assert_eq!(body(&refused.response)["error"], "ui_required");
    }
    assert!(!registered(&store, "unproven"));
    let state = body(
        &run(
            &call("GET", &format!("{PREFIX}/{id}")),
            &c,
            &store,
            &paths,
            None,
        )
        .response,
    );
    assert_eq!(state["state"], "pending");
}

#[test]
fn a_denial_writes_nothing() {
    let (_t, paths, store) = setup();
    let c = ProviderConfirmations::default();
    let id = run(&post(&definition("denied")), &c, &store, &paths, None)
        .pending
        .unwrap();
    let denied = run(
        &call("POST", &format!("{PREFIX}/{id}/deny")),
        &c,
        &store,
        &paths,
        Some(&proof()),
    );
    assert_eq!(denied.response.status, 200);
    assert!(!registered(&store, "denied"));
    let state = body(
        &run(
            &call("GET", &format!("{PREFIX}/{id}")),
            &c,
            &store,
            &paths,
            None,
        )
        .response,
    );
    assert_eq!(state["state"], "denied");
    // Approving it afterwards does not bring it back.
    let late = run(
        &call("POST", &format!("{PREFIX}/{id}/approve")),
        &c,
        &store,
        &paths,
        Some(&proof()),
    );
    assert_eq!(late.response.status, 404);
    assert!(!registered(&store, "denied"));
}

#[test]
fn no_answer_in_time_writes_nothing() {
    let (_t, paths, store) = setup();
    let c = ProviderConfirmations::new(Duration::from_millis(30));
    let id = run(&post(&definition("silent")), &c, &store, &paths, None)
        .pending
        .unwrap();
    std::thread::sleep(Duration::from_millis(80));
    let late = run(
        &call("POST", &format!("{PREFIX}/{id}/approve")),
        &c,
        &store,
        &paths,
        Some(&proof()),
    );
    assert_eq!(late.response.status, 404);
    assert!(!registered(&store, "silent"));
    let state = body(
        &run(
            &call("GET", &format!("{PREFIX}/{id}")),
            &c,
            &store,
            &paths,
            None,
        )
        .response,
    );
    assert_eq!(state["state"], "expired");
}

#[test]
fn a_caller_cannot_queue_more_than_the_cap_and_a_repeat_is_the_same_entry() {
    let (_t, paths, store) = setup();
    let c = ProviderConfirmations::default();
    let first = run(&post(&definition("repeat")), &c, &store, &paths, None);
    let again = run(&post(&definition("repeat")), &c, &store, &paths, None);
    assert_eq!(
        first.pending, again.pending,
        "the same request is one entry"
    );
    for n in 1..MAX_PENDING {
        let waiting = run(
            &post(&definition(&format!("queued-{n}"))),
            &c,
            &store,
            &paths,
            None,
        );
        assert_eq!(waiting.response.status, 202, "{n}");
    }
    let refused = run(&post(&definition("one-too-many")), &c, &store, &paths, None);
    assert_eq!(refused.response.status, 429);
    assert_eq!(c.pending_views().len(), MAX_PENDING);
}

#[test]
fn a_removal_names_the_provider_and_waits() {
    let (_t, paths, store) = setup();
    let c = ProviderConfirmations::default();
    // Added by the dashboard first.
    let added = run(
        &post(&definition("to-remove")),
        &c,
        &store,
        &paths,
        Some(&proof()),
    );
    assert_eq!(added.response.status, 201);
    let revision = store.snapshot().unwrap().registry.revision().to_owned();
    let mut delete = call("DELETE", "/api/providers/to-remove");
    delete.query = format!("token=synthetic-secret-token&expected_revision={revision}");
    let waiting = run(&delete, &c, &store, &paths, None);
    assert_eq!(waiting.response.status, 202);
    assert!(registered(&store, "to-remove"));
    let listed = body(&run(&call("GET", PREFIX), &c, &store, &paths, None).response);
    assert_eq!(listed["pending"][0]["summary"]["kind"], "remove");
    assert_eq!(listed["pending"][0]["summary"]["id"], "to-remove");
    let id = waiting.pending.unwrap();
    let approved = run(
        &call("POST", &format!("{PREFIX}/{id}/approve")),
        &c,
        &store,
        &paths,
        Some(&proof()),
    );
    assert_eq!(approved.response.status, 200);
    assert!(!registered(&store, "to-remove"));
}

#[test]
fn every_auto_approve_argument_and_every_mode_outside_the_choices_is_marked_dangerous() {
    let mut def = definition("risky");
    let launch = def.launch.as_mut().unwrap();
    launch.args = vec!["--safe".into(), "--dangerously-skip-permissions".into()];
    launch.model_args = vec!["--dangerously-skip-permissions=1".into()];
    def.permissions = Some(PermissionsDefinition {
        modes: std::collections::BTreeMap::from([
            ("plan".into(), vec!["--plan".into()]),
            ("yolo".into(), vec!["--plain".into()]),
            (
                "bypassPermissions".into(),
                vec!["--dangerously-skip-permissions".into()],
            ),
        ]),
        choices: vec!["default".into(), "plan".into(), "bypassPermissions".into()],
        ..Default::default()
    });
    let summary = summarize_add(&def);
    let args = summary["args"].as_array().unwrap();
    let flagged: Vec<(&str, bool)> = args
        .iter()
        .map(|a| (a["text"].as_str().unwrap(), a["dangerous"] == true))
        .collect();
    assert_eq!(
        flagged,
        [
            ("--safe", false),
            ("--dangerously-skip-permissions", true),
            ("--dangerously-skip-permissions=1", true)
        ]
    );
    let mode = |name: &str| {
        summary["permission_modes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["name"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(mode("plan")["dangerous"], false);
    // Not among the declared choices: dangerous whatever it passes.
    assert_eq!(mode("yolo")["dangerous"], true);
    assert_eq!(mode("yolo")["not_in_choices"], true);
    // Declared, but it approves every tool call on its own.
    assert_eq!(mode("bypassPermissions")["dangerous"], true);
    assert_eq!(summary["dangerous"], true);
    assert_eq!(summarize_add(&definition("plain"))["dangerous"], false);
}
