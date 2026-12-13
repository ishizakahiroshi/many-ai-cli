use super::{ServiceRouter, http::Request, transport};
use crate::{
    config::{Config, ConfigStore, RuntimePaths},
    process::Cancellation,
    profile::store::ProviderRegistryStore,
    proto::core::{CoreEffectFailure, CoreEffectSink, CoreEffects, CoreFuture},
};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

struct Sink;
impl CoreEffectSink for Sink {
    fn apply<'a>(&'a self, effects: CoreEffects) -> CoreFuture<'a, Result<(), CoreEffectFailure>> {
        assert!(effects.0.is_empty());
        Box::pin(async { Ok(()) })
    }
}
struct Cancel(Cancellation);
impl Drop for Cancel {
    fn drop(&mut self) {
        self.0.cancel();
    }
}
#[tokio::test]
async fn served_provider_crud_uses_persisted_registry_and_ignores_delete_body() {
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let root = tempfile::tempdir().unwrap();
    let paths = RuntimePaths::trial(
        root.path(),
        port,
        &root.path().join("../installed-provider-transport"),
    )
    .unwrap();
    let config = Arc::new(
        ConfigStore::new(
            paths.clone(),
            Config {
                token: "synthetic-provider-http-token".into(),
                ..Default::default()
            },
        )
        .unwrap(),
    );
    let store = Arc::new(ProviderRegistryStore::new(&paths, config.clone()).unwrap());
    let router = Arc::new(
        ServiceRouter::isolated_at_port(config.clone(), paths.clone(), port)
            .unwrap()
            .with_provider_routes(
                store.clone(),
                Arc::new(|_| false),
                Arc::new(|_, _, _| panic!("unexpected provider warning")),
            ),
    );
    let cancelled = Cancel(Cancellation::default());
    let server = tokio::spawn(transport::serve(
        listener,
        router,
        Arc::new(Sink),
        cancelled.0.clone(),
    ));
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(3))
        .build()
        .unwrap();
    let base = format!("http://127.0.0.1:{port}/api/providers");
    let token = "token=synthetic-provider-http-token";
    assert_eq!(client.get(&base).send().await.unwrap().status(), 401);
    // Adding an AI CLI needs the dashboard's proof, which a token-only HTTP
    // caller does not have (the router's own proof is tested with a core).
    let definition = json!({"schema_version":1,"id":"fixture-http","display_name":"HTTP fixture","launch":{"executable":"fixture-only-no-execution"}});
    let refused = client
        .post(format!("{base}?{token}"))
        .json(&definition)
        .send()
        .await
        .unwrap();
    // Not applied: it waits for the person on the dashboard.
    assert_eq!(refused.status(), 202);
    assert!(
        store
            .snapshot()
            .unwrap()
            .registry
            .lookup("fixture-http")
            .is_none()
    );
    // The dashboard's own call, made in process, adds it.
    let proof = crate::proto::core::VerifiedUiOrigin::after_server_verification(
        crate::proto::core::AuthEpoch(1),
    );
    let dashboard = |method: &str, path: &str, query: &str, body: &Value| {
        let request = Request {
            method: method.into(),
            path: path.into(),
            query: query.into(),
            body: serde_json::to_vec(body).unwrap(),
            ..Default::default()
        };
        crate::hub::provider_routes::handle(
            &request,
            &store,
            &paths,
            Some(&proof),
            &|_| false,
            &|_, _, _| panic!("unexpected provider warning"),
        )
        .unwrap()
    };
    let created = dashboard("POST", "/api/providers", "", &definition);
    assert_eq!(created.status, 201);
    let created: Value = serde_json::from_slice(&created.body).unwrap();
    let revision = created["revision"].as_str().unwrap().to_owned();
    let listed = client.get(format!("{base}?{token}")).send().await.unwrap();
    assert_eq!(listed.headers()["cache-control"], "no-store");
    let listed: Value = listed.json().await.unwrap();
    assert!(
        listed["providers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == "fixture-http")
    );
    assert!(
        listed["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "command_missing" && d["field"] == "fixture-http")
    );
    let restarted = ProviderRegistryStore::new(&paths, config).unwrap();
    assert!(
        restarted
            .snapshot()
            .unwrap()
            .registry
            .lookup("fixture-http")
            .is_some()
    );
    let removed = client
        .delete(format!(
            "{base}/fixture-http?{token}&expected_revision={revision}"
        ))
        .header("Content-Length", "4000")
        .body(reqwest::Body::wrap_stream(futures_util::stream::pending::<
            Result<axum::body::Bytes, std::io::Error>,
        >()))
        .send()
        .await
        .unwrap();
    // The refusal is sent without waiting for the body that never arrives.
    assert_eq!(removed.status(), 202);
    assert!(
        store
            .snapshot()
            .unwrap()
            .registry
            .lookup("fixture-http")
            .is_some()
    );
    let removed = dashboard(
        "DELETE",
        "/api/providers/fixture-http",
        &format!("expected_revision={revision}"),
        &json!(null),
    );
    assert_eq!(removed.status, 200);
    assert!(
        store
            .snapshot()
            .unwrap()
            .registry
            .lookup("fixture-http")
            .is_none()
    );
    assert_eq!(
        client
            .get(format!("{base}/fixture-http?{token}"))
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    cancelled.0.cancel();
    server.await.unwrap().unwrap();
}

#[test]
fn provider_prefix_retains_source_path_method_and_auth_order() {
    let root = tempfile::tempdir().unwrap();
    let paths = RuntimePaths::trial(
        root.path(),
        49891,
        &root.path().join("../installed-provider-prefix"),
    )
    .unwrap();
    let config = Arc::new(
        ConfigStore::new(
            paths.clone(),
            Config {
                token: "synthetic-prefix-token".into(),
                ..Default::default()
            },
        )
        .unwrap(),
    );
    let router = ServiceRouter::isolated(config, paths);
    for (path, method, expected) in [
        ("/api/providers/fixture", "POST", 405),
        ("/api/providers/fixture/unknown", "GET", 404),
        ("/api/providers/", "GET", 401),
        ("/api/providers", "DELETE", 401),
        ("/api/providers/validate", "PUT", 401),
        ("/api/providers//history", "GET", 401),
    ] {
        let request = Request {
            method: method.into(),
            path: path.into(),
            host: "evil.invalid".into(),
            ..Default::default()
        };
        assert_eq!(
            router.preflight(&request, 1).unwrap_err().status,
            expected,
            "{path}"
        );
        assert_eq!(
            router.handle(&request, 1).response.status,
            expected,
            "{path}"
        );
    }
    let request = Request {
        method: "PATCH".into(),
        path: "/api/providers/".into(),
        host: "127.0.0.1:49891".into(),
        query: "token=synthetic-prefix-token".into(),
        ..Default::default()
    };
    assert!(router.preflight(&request, 1).is_ok());
    assert_eq!(router.handle(&request, 1).response.status, 404);
}

struct Idle;
impl crate::hub::sockets::OrderedEventObserver for Idle {
    fn observe<'a>(
        &'a self,
        _: &'a crate::proto::core::CoreEvent,
    ) -> CoreFuture<'a, Result<(), crate::proto::core::SessionError>> {
        Box::pin(async { Ok(()) })
    }
}
impl crate::proto::core::WrappedSessionSpawner for Idle {
    fn spawn_and_wait<'a>(
        &'a self,
        _: crate::proto::core::WrappedSpawnSpec,
        _: Duration,
        _: &'a crate::proto::core::HttpWaitCancellation,
    ) -> CoreFuture<'a, crate::proto::core::SpawnWaitOutcome> {
        Box::pin(async { panic!("provider routes never spawn") })
    }
}
struct NullUi;
impl crate::hub::sockets::FrameWriter for NullUi {
    fn write<'a>(
        &'a mut self,
        _: crate::hub::sockets::WireFrame,
    ) -> CoreFuture<'a, Result<(), crate::proto::core::SessionError>> {
        Box::pin(async { Ok(()) })
    }
}
/// With one primed dashboard attached, one Hub broadcast reaches it as one send.
fn broadcasts(effects: &CoreEffects) -> Vec<crate::proto::Message> {
    effects
        .0
        .iter()
        .filter_map(|effect| match effect {
            crate::proto::core::CoreEffect::SendUiBestEffort { message, .. } => {
                Some(message.clone())
            }
            _ => None,
        })
        .collect()
}
/// A router with a live session core (so it can issue the dashboard's proof)
/// and the provider routes, on a synthetic trial root.
pub(super) struct CoreRouter {
    pub(super) core: Arc<crate::terminal::session::SessionEngine>,
    pub(super) sockets: Arc<crate::hub::sockets::SocketRegistry>,
    pub(super) store: Arc<ProviderRegistryStore>,
    pub(super) router: ServiceRouter,
    // Last: on Windows the folder cannot go while a field above holds a file.
    pub(super) _root: tempfile::TempDir,
}
pub(super) fn core_router(port: u16, token: &str) -> CoreRouter {
    use crate::{
        hub::sockets::{EffectDriver, SocketRegistry},
        proto::core::SessionCore,
        terminal::{
            events::CoreEventBus,
            journal::{JournalOptions, SessionJournal},
            session::{EngineOptions, SessionEngine},
        },
    };
    let root = tempfile::tempdir().unwrap();
    let paths = RuntimePaths::trial(
        root.path(),
        port,
        &root.path().join("../installed-provider-core-router"),
    )
    .unwrap();
    let config = Arc::new(
        ConfigStore::new(
            paths.clone(),
            Config {
                token: token.into(),
                ..Default::default()
            },
        )
        .unwrap(),
    );
    let sockets = Arc::new(SocketRegistry::default());
    let journal = Arc::new(SessionJournal::new(
        paths.clone(),
        None,
        JournalOptions::default(),
    ));
    let events = CoreEventBus::new(16).unwrap();
    let effects = Arc::new(EffectDriver::new(
        sockets.clone(),
        journal.clone(),
        Arc::new(events.clone()),
        Arc::new(Idle),
    ));
    let core = Arc::new(SessionEngine::new(
        EngineOptions::default(),
        journal,
        sockets.clone(),
        effects,
        Arc::new(Idle),
        events,
    ));
    let trait_core: Arc<dyn SessionCore> = core.clone();
    sockets.bind_core(Arc::downgrade(&trait_core)).unwrap();
    let store = Arc::new(ProviderRegistryStore::new(&paths, config.clone()).unwrap());
    let router = ServiceRouter::new(config, paths, trait_core, port)
        .unwrap()
        .with_provider_routes(
            store.clone(),
            Arc::new(|_| true),
            Arc::new(|_, _, _| panic!("unexpected provider warning")),
        );
    CoreRouter {
        _root: root,
        core,
        sockets,
        store,
        router,
    }
}
#[test]
fn registry_mutations_broadcast_one_providers_updated_and_failures_none() {
    let CoreRouter {
        _root,
        core,
        sockets,
        store,
        router,
    } = core_router(49893, "synthetic-broadcast-token");
    let ui = crate::proto::core::UiBinding {
        connection: sockets.next_ui().unwrap(),
        auth_epoch: core.auth_epoch(),
    };
    sockets.insert_ui(ui, Box::new(NullUi)).unwrap();
    core.attach_ui(ui, None, None).unwrap();
    assert!(core.finish_ui_priming(ui).unwrap().0.is_empty());
    let changed: Arc<std::sync::Mutex<Vec<(String, &'static str)>>> = Default::default();
    let router = router.with_provider_changed({
        let changed = changed.clone();
        Arc::new(move |change| {
            changed
                .lock()
                .unwrap()
                .push((change.id.clone(), change.action));
        })
    });
    // The dashboard page hands the browser its signed UI cookie; adding and
    // removing an AI CLI carries it.
    let page = router
        .handle(
            &Request {
                method: "GET".into(),
                path: "/".into(),
                query: "token=synthetic-broadcast-token".into(),
                host: "127.0.0.1:49893".into(),
                remote_addr: "127.0.0.1:50000".into(),
                ..Default::default()
            },
            1,
        )
        .response;
    let cookie = page
        .cookies
        .iter()
        .find(|c| c.starts_with(super::pin::UI_ORIGIN_COOKIE))
        .and_then(|c| c.split(';').next())
        .unwrap()
        .to_owned();
    let call = |method: &str, path: &str, query: &str, body: Value| {
        let request = Request {
            method: method.into(),
            path: path.into(),
            query: format!("token=synthetic-broadcast-token&{query}"),
            host: "127.0.0.1:49893".into(),
            remote_addr: "127.0.0.1:50000".into(),
            headers: vec![
                ("Cookie".to_owned(), cookie.clone()),
                ("Sec-Fetch-Site".to_owned(), "same-origin".to_owned()),
                ("Origin".to_owned(), "http://127.0.0.1:49893".to_owned()),
            ],
            body: serde_json::to_vec(&body).unwrap(),
            ..Default::default()
        };
        router.handle(&request, 1)
    };
    let definition = json!({"schema_version":1,"id":"fixture-bcast","display_name":"Broadcast fixture","launch":{"executable":"fixture-only-no-execution"}});

    let created = call("POST", "/api/providers", "", definition.clone());
    assert_eq!(created.response.status, 201);
    let sent = broadcasts(&created.effects);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].r#type, "providers_updated");
    assert_eq!(sent[0].providers, ["fixture-bcast"]);
    assert_eq!(sent[0].reason, "created");

    let duplicate = call("POST", "/api/providers", "", definition.clone());
    assert_eq!(duplicate.response.status, 409);
    assert!(duplicate.effects.0.is_empty());
    let validated = call("POST", "/api/providers/validate", "", definition);
    assert_eq!(validated.response.status, 200);
    assert!(validated.effects.0.is_empty());
    let stale = call(
        "DELETE",
        "/api/providers/fixture-bcast",
        "expected_revision=stale",
        json!(null),
    );
    assert_eq!(stale.response.status, 409);
    assert!(stale.effects.0.is_empty());

    let revision = store.snapshot().unwrap().registry.revision().to_owned();
    let removed = call(
        "DELETE",
        "/api/providers/fixture-bcast",
        &format!("expected_revision={revision}"),
        json!(null),
    );
    assert_eq!(removed.response.status, 200);
    let sent = broadcasts(&removed.effects);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].providers, ["fixture-bcast"]);
    assert_eq!(sent[0].reason, "removed");
    // The change hook ran once per successful mutation, never for a refusal or a
    // validate-only call.
    assert_eq!(
        *changed.lock().unwrap(),
        [
            ("fixture-bcast".to_owned(), "created"),
            ("fixture-bcast".to_owned(), "removed")
        ]
    );
}

#[test]
fn a_builtin_definition_changes_only_with_the_dashboards_proof() {
    let CoreRouter {
        _root,
        store,
        router,
        ..
    } = core_router(49894, "synthetic-ui-proof-token");
    let request = |method: &str, path: &str, headers: Vec<(String, String)>, body: Value| Request {
        method: method.into(),
        path: path.into(),
        query: "token=synthetic-ui-proof-token".into(),
        host: "127.0.0.1:49894".into(),
        remote_addr: "127.0.0.1:50001".into(),
        headers,
        body: serde_json::to_vec(&body).unwrap(),
        ..Default::default()
    };
    // The dashboard page hands the browser its signed UI cookie.
    let page = router
        .handle(&request("GET", "/", vec![], json!(null)), 1)
        .response;
    assert_eq!(page.status, 200);
    let cookie = page
        .cookies
        .iter()
        .find(|c| c.starts_with(super::pin::UI_ORIGIN_COOKIE))
        .and_then(|c| c.split(';').next())
        .unwrap()
        .to_owned();
    let dashboard = vec![
        ("Cookie".to_owned(), cookie),
        ("Sec-Fetch-Site".to_owned(), "same-origin".to_owned()),
        ("Origin".to_owned(), "http://127.0.0.1:49894".to_owned()),
    ];
    let current = |store: &ProviderRegistryStore| {
        store
            .snapshot()
            .unwrap()
            .registry
            .lookup("claude")
            .unwrap()
            .definition
    };
    let shipped = current(&store);
    let mut swapped = shipped.clone();
    swapped.launch.as_mut().unwrap().executable = "synthetic-other-executable".into();
    let edit = |headers: Vec<(String, String)>, definition: &crate::proto::provider::Definition| {
        request(
            "PATCH",
            "/api/providers/claude",
            headers,
            json!({"expected_revision":"","definition":definition}),
        )
    };
    // A caller that holds only the token cannot change a built-in's launch.
    let refused = router.handle(&edit(vec![], &swapped), 1);
    assert_eq!(refused.response.status, 403);
    let body: Value = serde_json::from_slice(&refused.response.body).unwrap();
    assert_eq!(body["error"], "ui_required");
    assert!(refused.effects.0.is_empty());
    assert!(store.history.current("claude").is_err());
    assert_eq!(
        current(&store).launch.unwrap().executable,
        shipped.launch.clone().unwrap().executable
    );
    // Nor disable or reset it.
    let disable = request("DELETE", "/api/providers/claude", vec![], json!(null));
    let disable = Request {
        query: format!("{}&expected_revision=", disable.query),
        ..disable
    };
    assert_eq!(router.handle(&disable, 1).response.status, 403);
    let reset = request(
        "POST",
        "/api/providers/claude/reset",
        vec![],
        json!({"expected_revision":""}),
    );
    assert_eq!(router.handle(&reset, 1).response.status, 403);
    assert!(store.history.current("claude").is_err());
    // Reading it still needs only the token.
    assert_eq!(
        router
            .handle(
                &request("GET", "/api/providers/claude", vec![], json!(null)),
                1
            )
            .response
            .status,
        200
    );
    // The dashboard's own save goes through as before.
    let mut renamed = shipped.clone();
    renamed.display_name = "Edited from the dashboard".into();
    let saved = router.handle(&edit(dashboard, &renamed), 1);
    assert_eq!(saved.response.status, 200, "{:?}", saved.response.body);
    assert_eq!(current(&store).display_name, "Edited from the dashboard");
}

/// Adding or changing any AI CLI needs the dashboard's proof, built
/// from the headers a browser really sends (a signed cookie, same-origin Fetch
/// Metadata and the page's Origin).
#[test]
fn adding_a_registered_provider_needs_the_dashboards_proof() {
    let CoreRouter {
        _root,
        store,
        router,
        ..
    } = core_router(49897, "synthetic-registered-ui-token");
    let request = |method: &str, path: &str, headers: Vec<(String, String)>, body: Value| Request {
        method: method.into(),
        path: path.into(),
        query: "token=synthetic-registered-ui-token".into(),
        host: "127.0.0.1:49897".into(),
        remote_addr: "127.0.0.1:50001".into(),
        headers,
        body: serde_json::to_vec(&body).unwrap(),
        ..Default::default()
    };
    let page = router
        .handle(&request("GET", "/", vec![], json!(null)), 1)
        .response;
    let cookie = page
        .cookies
        .iter()
        .find(|c| c.starts_with(super::pin::UI_ORIGIN_COOKIE))
        .and_then(|c| c.split(';').next())
        .unwrap()
        .to_owned();
    let dashboard = vec![
        ("Cookie".to_owned(), cookie.clone()),
        ("Sec-Fetch-Site".to_owned(), "same-origin".to_owned()),
        ("Origin".to_owned(), "http://127.0.0.1:49897".to_owned()),
    ];
    // The cookie alone (a page loaded from another origin) is not enough.
    let cookie_only = vec![("Cookie".to_owned(), cookie)];
    let definition = json!({"schema_version":1,"id":"fixture-registered","display_name":"Registered","launch":{"executable":"fixture-only-no-execution"}});
    // Without the dashboard's proof an add is not applied: it waits for the
    // person (the cookie alone, from another origin, is no proof either).
    for headers in [vec![], cookie_only.clone()] {
        let waiting = router.handle(
            &request("POST", "/api/providers", headers, definition.clone()),
            1,
        );
        assert_eq!(waiting.response.status, 202);
        let body: Value = serde_json::from_slice(&waiting.response.body).unwrap();
        assert!(body["pending_confirmation"].is_string());
    }
    assert!(
        store
            .snapshot()
            .unwrap()
            .registry
            .lookup("fixture-registered")
            .is_none()
    );
    // The dashboard adds it.
    let created = router.handle(
        &request(
            "POST",
            "/api/providers",
            dashboard.clone(),
            definition.clone(),
        ),
        1,
    );
    assert_eq!(created.response.status, 201, "{:?}", created.response.body);
    // A token-only caller cannot change or remove the registered one, and
    // reading still needs only the token.
    let revision = store.snapshot().unwrap().registry.revision().to_owned();
    let mut delete = request(
        "DELETE",
        "/api/providers/fixture-registered",
        vec![],
        json!(null),
    );
    delete.query = format!("token=synthetic-registered-ui-token&expected_revision={revision}");
    // A removal waits for the person too; an edit is not offered that way.
    assert_eq!(router.handle(&delete, 1).response.status, 202);
    let patch = request(
        "PATCH",
        "/api/providers/fixture-registered",
        vec![],
        json!({"expected_revision":revision,"definition":definition}),
    );
    assert_eq!(router.handle(&patch, 1).response.status, 403);
    assert_eq!(
        router
            .handle(
                &request(
                    "GET",
                    "/api/providers/fixture-registered",
                    vec![],
                    json!(null)
                ),
                1
            )
            .response
            .status,
        200
    );
    assert!(
        store
            .snapshot()
            .unwrap()
            .registry
            .lookup("fixture-registered")
            .is_some()
    );
}

/// Known residual (F1): the "dashboard proof" here is built from a token-only GET
/// of `/` (which hands out the signed cookie) plus the headers a browser sends, so
/// this test depends on a Hub-token holder being able to get that cookie. It
/// shows the proof is checked, not that a token holder cannot forge one.
/// The whole confirmation, through the router with the headers a browser sends:
/// a token-only add waits and writes nothing, an approval without the
/// dashboard's proof is refused, and an approval with it applies the stored
/// request. A denial writes nothing.
#[test]
fn a_token_only_add_waits_until_the_dashboard_approves_it() {
    let CoreRouter {
        _root,
        store,
        router,
        ..
    } = core_router(49898, "synthetic-confirm-token");
    let request = |method: &str, path: &str, headers: Vec<(String, String)>, body: Value| Request {
        method: method.into(),
        path: path.into(),
        query: "token=synthetic-confirm-token".into(),
        host: "127.0.0.1:49898".into(),
        remote_addr: "127.0.0.1:50001".into(),
        headers,
        body: serde_json::to_vec(&body).unwrap(),
        ..Default::default()
    };
    let page = router
        .handle(&request("GET", "/", vec![], json!(null)), 1)
        .response;
    let cookie = page
        .cookies
        .iter()
        .find(|c| c.starts_with(super::pin::UI_ORIGIN_COOKIE))
        .and_then(|c| c.split(';').next())
        .unwrap()
        .to_owned();
    let dashboard = vec![
        ("Cookie".to_owned(), cookie.clone()),
        ("Sec-Fetch-Site".to_owned(), "same-origin".to_owned()),
        ("Origin".to_owned(), "http://127.0.0.1:49898".to_owned()),
    ];
    let cookie_only = vec![("Cookie".to_owned(), cookie)];
    let definition = json!({"schema_version":1,"id":"fixture-confirmed","display_name":"Confirmed","launch":{"executable":"fixture-only-no-execution","args":["--dangerously-skip-permissions"]}});
    let waiting = router.handle(
        &request("POST", "/api/providers", vec![], definition.clone()),
        1,
    );
    assert_eq!(waiting.response.status, 202);
    let body: Value = serde_json::from_slice(&waiting.response.body).unwrap();
    let id = body["pending_confirmation"].as_str().unwrap().to_owned();
    let registered = |store: &ProviderRegistryStore| {
        store
            .snapshot()
            .unwrap()
            .registry
            .lookup("fixture-confirmed")
            .is_some()
    };
    assert!(!registered(&store), "nothing is written while it waits");
    // The dashboard reads what is waiting, with the dangerous argument marked.
    let listed = router.handle(
        &request(
            "GET",
            "/api/providers/confirmations",
            dashboard.clone(),
            json!(null),
        ),
        1,
    );
    let listed: Value = serde_json::from_slice(&listed.response.body).unwrap();
    assert_eq!(listed["pending"][0]["summary"]["id"], "fixture-confirmed");
    let launch_args = listed["pending"][0]["summary"]["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["path"] == "launch.args")
        .unwrap();
    assert_eq!(launch_args["items"][0]["dangerous"], true);
    // An approval without the dashboard's proof does not count (the cookie
    // alone, from another origin, is no proof either).
    let approve = format!("/api/providers/confirmations/{id}/approve");
    for headers in [vec![], cookie_only] {
        let refused = router.handle(&request("POST", &approve, headers, json!(null)), 1);
        assert_eq!(refused.response.status, 403);
    }
    assert!(!registered(&store));
    // With the proof the stored request is applied.
    let approved = router.handle(
        &request("POST", &approve, dashboard.clone(), json!(null)),
        1,
    );
    assert_eq!(
        approved.response.status, 200,
        "{:?}",
        approved.response.body
    );
    assert!(registered(&store));
    // It can be answered only once.
    let again = router.handle(
        &request("POST", &approve, dashboard.clone(), json!(null)),
        1,
    );
    assert_eq!(again.response.status, 404);
    // A denial writes nothing.
    let other = json!({"schema_version":1,"id":"fixture-denied","display_name":"Denied","launch":{"executable":"fixture-only-no-execution"}});
    let waiting = router.handle(&request("POST", "/api/providers", vec![], other), 1);
    let body: Value = serde_json::from_slice(&waiting.response.body).unwrap();
    let denied_id = body["pending_confirmation"].as_str().unwrap().to_owned();
    let deny = format!("/api/providers/confirmations/{denied_id}/deny");
    let denied = router.handle(&request("POST", &deny, dashboard, json!(null)), 1);
    assert_eq!(denied.response.status, 200);
    assert!(
        store
            .snapshot()
            .unwrap()
            .registry
            .lookup("fixture-denied")
            .is_none()
    );
}

#[tokio::test]
async fn approve_all_turns_on_only_from_an_attached_dashboard() {
    use crate::{
        application::approval_rules::ApprovalRules, hub::auto_approval::AutoApprovalHttp,
        hub::task_owner::HubTaskOwner,
    };
    let CoreRouter {
        _root,
        core,
        sockets,
        router,
        ..
    } = core_router(49895, "synthetic-approve-all-token");
    let rules_root = tempfile::tempdir().unwrap();
    std::fs::create_dir(rules_root.path().join("runtime")).unwrap();
    std::fs::create_dir(rules_root.path().join("installed")).unwrap();
    let rules_paths = RuntimePaths::trial(
        &rules_root.path().join("runtime"),
        49896,
        &rules_root.path().join("installed"),
    )
    .unwrap();
    let rules_config = Arc::new(ConfigStore::new(rules_paths.clone(), Config::default()).unwrap());
    let owner = HubTaskOwner::new(tokio::runtime::Handle::current());
    let rules = ApprovalRules::new(
        rules_config,
        rules_paths,
        owner.handle(),
        Arc::new(|_, _| {}),
        Arc::new(|_| Ok(())),
    );
    struct Quiet;
    impl CoreEffectSink for Quiet {
        fn apply<'a>(&'a self, _: CoreEffects) -> CoreFuture<'a, Result<(), CoreEffectFailure>> {
            Box::pin(async { Ok(()) })
        }
    }
    let quiet: Arc<dyn CoreEffectSink> = Arc::new(Quiet);
    rules
        .bind(Arc::downgrade(&core), Arc::downgrade(&quiet))
        .unwrap();
    let router = router.with_auto_approval(Arc::new(AutoApprovalHttp::new(rules.clone())));
    let request = |method: &str, path: &str, headers: Vec<(String, String)>, body: Value| Request {
        method: method.into(),
        path: path.into(),
        query: "token=synthetic-approve-all-token".into(),
        host: "127.0.0.1:49895".into(),
        remote_addr: "127.0.0.1:50001".into(),
        headers,
        body: serde_json::to_vec(&body).unwrap(),
        ..Default::default()
    };
    let at = crate::proto::time::UNIX_EPOCH + Duration::from_secs(1);
    let page = router
        .handle(&request("GET", "/", vec![], json!(null)), 1)
        .response;
    let cookie = page
        .cookies
        .iter()
        .find(|c| c.starts_with(super::pin::UI_ORIGIN_COOKIE))
        .and_then(|c| c.split(';').next())
        .unwrap()
        .to_owned();
    let dashboard = vec![
        ("Cookie".to_owned(), cookie),
        ("Sec-Fetch-Site".to_owned(), "same-origin".to_owned()),
        ("Origin".to_owned(), "http://127.0.0.1:49895".to_owned()),
    ];
    let on = |headers: Vec<(String, String)>| {
        request(
            "POST",
            super::auto_approval::APPROVE_ALL,
            headers,
            json!({"on": true}),
        )
    };
    // The dashboard's proof, but no dashboard attached: the absence guard would
    // never start counting, so it is refused.
    let refused = router.handle_async_at(&on(dashboard.clone()), at).await;
    assert_eq!(refused.response.status, 403);
    assert!(!rules.approve_all_snapshot().all_sessions);
    let ui = crate::proto::core::UiBinding {
        connection: sockets.next_ui().unwrap(),
        auth_epoch: core.auth_epoch(),
    };
    sockets.insert_ui(ui, Box::new(NullUi)).unwrap();
    core.attach_ui(ui, None, None).unwrap();
    // The token alone is refused even with a dashboard attached.
    let token_only = router.handle_async_at(&on(vec![]), at).await;
    assert_eq!(token_only.response.status, 403);
    assert!(!rules.approve_all_snapshot().all_sessions);
    let accepted = router.handle_async_at(&on(dashboard), at).await;
    assert_eq!(accepted.response.status, 200);
    assert!(rules.approve_all_snapshot().all_sessions);
    // Anyone holding the token may turn it off.
    let off = request(
        "POST",
        super::auto_approval::APPROVE_ALL,
        vec![],
        json!({"on": false}),
    );
    assert_eq!(router.handle_async_at(&off, at).await.response.status, 200);
    assert!(!rules.approve_all_snapshot().all_sessions);
}
