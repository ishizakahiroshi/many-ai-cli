use super::*;
use crate::{
    config::Config,
    proto::core::*,
    terminal::{
        events::CoreEventBus,
        journal::{JournalOptions, SessionJournal},
        session::{EngineOptions, SessionEngine},
    },
};
use std::sync::Mutex;
struct Boundary;
impl WrapperTransport for Boundary {
    fn send<'a>(
        &'a self,
        _: SessionBinding,
        _: crate::proto::Message,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async { panic!("read-only handoff never sends terminal input") })
    }
}
impl CoreEffectSink for Boundary {
    fn apply<'a>(&'a self, _: CoreEffects) -> CoreFuture<'a, Result<(), CoreEffectFailure>> {
        Box::pin(async { panic!("read-only handoff never emits session effects") })
    }
}
impl WrappedSessionSpawner for Boundary {
    fn spawn_and_wait<'a>(
        &'a self,
        _: WrappedSpawnSpec,
        _: std::time::Duration,
        _: &'a HttpWaitCancellation,
    ) -> CoreFuture<'a, SpawnWaitOutcome> {
        Box::pin(async { panic!("handoff HTTP never starts provider") })
    }
}

#[derive(Default)]
struct Dispatch {
    opened: Mutex<Vec<(OpenKind, PathBuf, String)>>,
    picked: Mutex<Vec<PickerKind>>,
}
impl HostDispatch for Dispatch {
    fn pick<'a>(&'a self, kind: PickerKind) -> CoreFuture<'a, std::io::Result<String>> {
        Box::pin(async move {
            self.picked.lock().unwrap().push(kind);
            Ok("synthetic-selection".into())
        })
    }
    fn open(&self, kind: OpenKind, path: &Path, app: &str) -> std::io::Result<()> {
        self.opened
            .lock()
            .unwrap()
            .push((kind, path.into(), app.into()));
        Ok(())
    }
}
struct Fixture {
    http: HostHttp,
    dispatch: Arc<Dispatch>,
    // Last: fields drop in this order, and on Windows the folder cannot be
    // removed while a field above still holds a file inside it.
    _root: tempfile::TempDir,
    _installed: tempfile::TempDir,
}
fn fixture() -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let installed = tempfile::tempdir().unwrap();
    let paths = RuntimePaths::trial(root.path(), 49297, installed.path()).unwrap();
    std::fs::create_dir_all(paths.root()).unwrap();
    let config = Arc::new(ConfigStore::new(paths.clone(), Config::defaults(&paths)).unwrap());
    let core = Arc::new(SessionEngine::new(
        EngineOptions::default(),
        Arc::new(SessionJournal::new(
            paths.clone(),
            None,
            JournalOptions::default(),
        )),
        Arc::new(Boundary),
        Arc::new(Boundary),
        Arc::new(Boundary),
        CoreEventBus::new(32).unwrap(),
    ));
    let files = Arc::new(FilesService::new(paths.root().to_owned(), paths.clone()));
    let dispatch = Arc::new(Dispatch::default());
    Fixture {
        http: HostHttp::new(paths, config, core, files, dispatch.clone(), None),
        dispatch,
        _root: root,
        _installed: installed,
    }
}
fn request(path: &str, body: serde_json::Value) -> Request {
    Request {
        method: "POST".into(),
        path: path.into(),
        remote_addr: "127.0.0.1:49997".into(),
        body: serde_json::to_vec(&body).unwrap(),
        ..Default::default()
    }
}
fn value(r: Response) -> serde_json::Value {
    serde_json::from_slice(&r.body).unwrap()
}
fn canonical(path: &Path) -> PathBuf {
    crate::config::paths::equivalent_root_prefix(&std::fs::canonicalize(path).unwrap())
}
async fn open(f: &Fixture, route: &str, path: impl serde::Serialize) -> (u16, serde_json::Value) {
    let response = f
        .http
        .handle_authenticated(&request(route, serde_json::json!({ "path": path })))
        .await
        .unwrap();
    (response.status, value(response))
}
#[tokio::test]
async fn completion_preserves_raw_exists_keys_sorted_hidden_filter_and_remote_boundaries() {
    let f = fixture();
    let root = f.http.paths.root();
    for name in ["zeta", "alpha", ".hidden"] {
        std::fs::create_dir(root.join(name)).unwrap();
    }
    std::fs::write(root.join("file"), b"synthetic").unwrap();
    let raw = root.to_string_lossy().into_owned();
    let response = f
        .http
        .handle_authenticated(&request(
            "/api/path-exists",
            serde_json::json!({"paths":["",raw,"alpha","file","missing"]}),
        ))
        .await
        .unwrap();
    let body = value(response);
    assert_eq!(body["results"][&raw], true);
    assert_eq!(body["results"]["alpha"], true);
    assert_eq!(body["results"]["file"], false);
    assert!(body["results"].get("").is_none());
    let result = value(
        f.http
            .handle_authenticated(&request(
                "/api/list-subdirs",
                serde_json::json!({"path":format!("  {raw}  ")}),
            ))
            .await
            .unwrap(),
    );
    assert_eq!(result["subdirs"], serde_json::json!(["alpha", "zeta"]));
    let empty = value(
        f.http
            .handle_authenticated(&request(
                "/api/list-subdirs",
                serde_json::json!({"path":" "}),
            ))
            .await
            .unwrap(),
    );
    assert!(empty.get("path").is_none());
    assert_eq!(empty["subdirs"], serde_json::json!([]));
    let mut remote = request(
        "/api/list-subdirs",
        serde_json::json!({"path":f._installed.path()}),
    );
    remote.remote_addr = "192.0.2.1:49997".into();
    assert_eq!(
        f.http.handle_authenticated(&remote).await.unwrap().status,
        403
    );
}
#[tokio::test]
async fn host_calls_validate_peer_before_body_and_exact_scopes_before_dispatch() {
    let f = fixture();
    let root = f.http.paths.root();
    let document = root.join("synthetic & document.txt");
    std::fs::write(&document, b"fixture").unwrap();
    let mut remote = request(
        "/api/open-default-file",
        serde_json::json!({"path":document}),
    );
    remote.remote_addr = "192.0.2.1:4".into();
    remote.body = b"invalid".to_vec();
    assert_eq!(
        f.http.handle_authenticated(&remote).await.unwrap().status,
        403
    );
    assert!(f.dispatch.opened.lock().unwrap().is_empty());
    // Spelled as text: joining `..` onto a `\\?\` path resolves it at once.
    let sep = std::path::MAIN_SEPARATOR;
    let denied = request(
        "/api/open-default-file",
        serde_json::json!({"path":format!("{}{sep}x{sep}..", root.join("payload.Ps1").display())}),
    );
    assert_eq!(
        f.http.handle_authenticated(&denied).await.unwrap().status,
        403
    );
    assert!(f.dispatch.opened.lock().unwrap().is_empty());
    let outside = request(
        "/api/open-terminal",
        serde_json::json!({"path":f._installed.path()}),
    );
    assert_eq!(
        f.http.handle_authenticated(&outside).await.unwrap().status,
        403
    );
    assert_eq!(
        f.http
            .handle_authenticated(&request(
                "/api/open-folder",
                serde_json::json!({"path":root})
            ))
            .await
            .unwrap()
            .status,
        200
    );
    assert_eq!(f.dispatch.opened.lock().unwrap()[0].1, canonical(root));
    assert_eq!(
        f.http
            .handle_authenticated(&request(
                "/api/open-default-file",
                serde_json::json!({"path":document,"paths":false})
            ))
            .await
            .unwrap()
            .status,
        200
    );
    assert_eq!(
        f.dispatch.opened.lock().unwrap()[1],
        (OpenKind::File, canonical(&document), String::new())
    );
    let mut malformed = request(
        "/api/open-dir",
        serde_json::json!({"kind":"path","path":root}),
    );
    malformed.remote_addr = "127.0.0.1".into();
    assert_eq!(
        value(f.http.handle_authenticated(&malformed).await.unwrap())["detail"],
        "loopback remote address required"
    );
}
#[tokio::test]
async fn picker_ignores_body_terminal_setting_publishes_before_failed_save() {
    let f = fixture();
    let mut picker = request("/api/pick-file", serde_json::json!(false));
    picker.query = "filter=exe".into();
    picker.body = b"invalid".to_vec();
    assert_eq!(
        value(f.http.handle_authenticated(&picker).await.unwrap())["path"],
        "synthetic-selection"
    );
    assert_eq!(
        *f.dispatch.picked.lock().unwrap(),
        vec![PickerKind::File { executable: true }]
    );
    std::fs::create_dir(f.http.paths.resource(Resource::Config)).unwrap();
    let response = f
        .http
        .handle_authenticated(&request(
            "/api/terminal-app",
            serde_json::json!({"terminal_app":"  synthetic app.exe  "}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status, 500);
    assert_eq!(
        f.http.config.snapshot().unwrap().config.terminal_app,
        "synthetic app.exe"
    );
    let mut get = Request {
        method: "GET".into(),
        path: "/api/terminal-app".into(),
        remote_addr: "192.0.2.1:4".into(),
        ..Default::default()
    };
    assert_eq!(
        value(f.http.handle_authenticated(&get).await.unwrap())["effective_terminal_app"],
        "synthetic app.exe (working directory: <dir>)"
    );
    get.method = "DELETE".into();
    assert_eq!(f.http.handle_authenticated(&get).await.unwrap().status, 405);
}

#[tokio::test]
async fn terminal_app_failed_persist_keeps_memory_and_destination_then_recovers() {
    let f = fixture();
    let destination = f.http.paths.resource(Resource::Config);
    std::fs::create_dir(&destination).unwrap();
    let sentinel = destination.join("preserved");
    std::fs::write(&sentinel, b"synthetic existing destination").unwrap();
    let before = f.http.config.snapshot().unwrap();
    let response = f
        .http
        .handle_authenticated(&request(
            "/api/terminal-app",
            serde_json::json!({"terminal_app":"  synthetic app.exe  "}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status, 500);
    let after = f.http.config.snapshot().unwrap();
    assert_ne!(after.revision, before.revision);
    assert_eq!(after.config.terminal_app, "synthetic app.exe");
    assert!(destination.is_dir());
    assert_eq!(
        std::fs::read(&sentinel).unwrap(),
        b"synthetic existing destination"
    );
    assert_eq!(std::fs::read_dir(&destination).unwrap().count(), 1);
    assert!(f.dispatch.opened.lock().unwrap().is_empty());
    assert!(f.dispatch.picked.lock().unwrap().is_empty());

    // Only the two synthetic fixture objects are removed to let the same
    // owner's normal persistence path run after its earlier save failure.
    std::fs::remove_file(sentinel).unwrap();
    std::fs::remove_dir(&destination).unwrap();
    let response = f
        .http
        .handle_authenticated(&request(
            "/api/terminal-app",
            serde_json::json!({"terminal_app":"second synthetic app.exe"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(
        f.http.config.snapshot().unwrap().config.terminal_app,
        "second synthetic app.exe"
    );
    assert!(
        std::fs::read_to_string(destination)
            .unwrap()
            .contains("second synthetic app.exe")
    );
    assert!(f.dispatch.opened.lock().unwrap().is_empty());
    assert!(f.dispatch.picked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn logical_remote_pin_scope_and_physical_open_guards_stay_distinct() {
    use crate::application::agent_history::AgentHistory;
    async fn owned_response(router: &crate::hub::ServiceRouter, request: &Request) -> Response {
        let at = crate::proto::time::Timestamp::from_unix(1001, 0).unwrap();
        // Follow the transport's real dispatch selection. Synchronous routes
        // do not pass through the owner reserved for native/accepted work.
        if !crate::hub::router::needs_owned_request(&request.path) {
            return router.handle_async_at(request, at).await.response;
        }
        router
            .handle_owned_async_at(
                request,
                at,
                &TaskCancellation::default(),
                &HttpWaitCancellation::default(),
            )
            .await
            .response
    }
    let f = fixture();
    let paths = f.http.paths.clone();
    let config = f.http.config.clone();
    let dispatch = f.dispatch.clone();
    let mut initial = config.snapshot().unwrap();
    initial.config.token = "synthetic".into();
    initial.config.remote_pin_hash = bcrypt::hash("123456", 4).unwrap();
    initial.config.auth_cookie_secret = "synthetic-secret".into();
    initial.config.hub.allowed_hosts = vec!["synthetic.test".into()];
    config.persist(initial.revision, initial.config).unwrap();
    let before = std::fs::read(paths.resource(Resource::Config)).unwrap();
    let core = Arc::new(SessionEngine::new(
        EngineOptions::default(),
        Arc::new(SessionJournal::new(
            paths.clone(),
            None,
            JournalOptions::default(),
        )),
        Arc::new(Boundary),
        Arc::new(Boundary),
        Arc::new(Boundary),
        CoreEventBus::new(32).unwrap(),
    ));
    let transcript = paths.root().join("synthetic-rollout.jsonl");
    std::fs::write(&transcript, b"synthetic transcript").unwrap();
    let at = crate::proto::time::Timestamp::from_unix(1000, 0).unwrap();
    let binding = core
        .register(
            RegisterRequest {
                message: crate::proto::Message {
                    provider: "codex".into(),
                    pid: 6011,
                    cwd: paths.root().to_string_lossy().into_owned(),
                    home_dir: paths.root().join("actor").to_string_lossy().into_owned(),
                    cols: 120,
                    rows: 30,
                    ..Default::default()
                },
                spawn_proof: None,
            },
            WrapperConnectionId(6011),
            at,
        )
        .await
        .unwrap()
        .binding;
    core.apply_observation(
        binding,
        SessionObservation::Transcript {
            path: transcript,
            agent_session_id: "synthetic-thread".into(),
            safe_offset: 0,
            grew_at: String::new(),
        },
        at,
    )
    .unwrap();
    // Normal history path policy still uses only this explicit temporary root;
    // the OS opener is the recording fake, so no actual GUI is opened.
    let history_paths = RuntimePaths::production(paths.root()).unwrap();
    let history = AgentHistory::new(
        core,
        history_paths,
        paths.root().join("actor"),
        dispatch.clone(),
        Arc::new(|_| panic!("no artifact reads in guard matrix")),
    );
    let hints = Arc::new(crate::hub::runtime_routes::NetHints::default());
    let router = crate::hub::ServiceRouter::isolated(config, paths.clone())
        .with_host(Arc::new(f.http))
        .with_agent_history(Arc::new(
            crate::hub::agent_history_routes::AgentHistoryHttp::new(history),
        ))
        .with_runtime_observations(hints.clone(), "synthetic-shell".into());
    let mut forwarded = Request {
        method: "POST".into(),
        path: "/api/open-folder".into(),
        host: "127.0.0.1:49297".into(),
        remote_addr: "127.0.0.1:1234".into(),
        query: "token=synthetic".into(),
        headers: vec![
            ("X-Forwarded-For".into(), "203.0.113.10".into()),
            ("Origin".into(), "http://127.0.0.1:49297".into()),
        ],
        body: serde_json::to_vec(&serde_json::json!({"path":paths.root()})).unwrap(),
        ..Default::default()
    };
    assert!(crate::hub::auth::logically_remote(&forwarded));
    assert_eq!(owned_response(&router, &forwarded).await.status, 401);
    assert!(dispatch.opened.lock().unwrap().is_empty());
    let login_cookie = |peer: &str| {
        let mut login = forwarded.clone();
        login.remote_addr = peer.into();
        login.path = "/api/auth/login".into();
        login.body = br#"{"pin":"123456"}"#.to_vec();
        let response = router.handle(&login, 1000).response;
        assert_eq!(response.status, 200);
        response.cookies[0].split(';').next().unwrap().to_owned()
    };
    let local_cookie = login_cookie("127.0.0.1:1234");
    let remote_cookie = login_cookie("203.0.113.1:1234");
    // A request the reverse proxy relayed is logically remote even when the
    // browser behind it holds the local PIN proof: nothing that opens a window
    // or starts a program on this machine's desktop runs for it.
    forwarded.headers.push(("Cookie".into(), local_cookie));
    assert_eq!(owned_response(&router, &forwarded).await.status, 403);
    forwarded.body = serde_json::to_vec(&serde_json::json!({"path":f._installed.path()})).unwrap();
    assert_eq!(owned_response(&router, &forwarded).await.status, 403);
    forwarded.path = "/api/agent-log/open".into();
    forwarded.query.push_str("&session_id=bad");
    assert_eq!(owned_response(&router, &forwarded).await.status, 403);
    forwarded.query = format!("token=synthetic&session_id={}", binding.session.0);
    assert_eq!(owned_response(&router, &forwarded).await.status, 403);
    let mut remote = forwarded.clone();
    remote.remote_addr = "203.0.113.1:1234".into();
    remote.headers.last_mut().unwrap().1 = remote_cookie;
    assert_eq!(owned_response(&router, &remote).await.status, 403);
    remote.path = "/api/open-folder".into();
    remote.body = serde_json::to_vec(&serde_json::json!({"path":paths.root()})).unwrap();
    assert_eq!(owned_response(&router, &remote).await.status, 403);
    assert!(dispatch.opened.lock().unwrap().is_empty());
    forwarded.path = "/api/net-hint".into();
    forwarded.body = br#"{"ssh":true,"host_label":"synthetic","env_kind":"remote"}"#.to_vec();
    assert_eq!(owned_response(&router, &forwarded).await.status, 403);
    assert!(!hints.snapshot().ssh);
    forwarded
        .headers
        .retain(|(name, _)| name != "X-Forwarded-For");
    assert!(!crate::hub::auth::logically_remote(&forwarded));
    assert_eq!(owned_response(&router, &forwarded).await.status, 200);
    assert!(hints.snapshot().ssh);
    // A foreign Host name makes it logically remote as well.
    forwarded.host = "synthetic.test:49297".into();
    // The page is served from the name it addressed: an http origin of another
    // authority is another program's page (audit C04).
    for (name, value) in &mut forwarded.headers {
        if name == "Origin" {
            *value = "http://synthetic.test:49297".into();
        }
    }
    forwarded.body = br#"{"ssh":false}"#.to_vec();
    assert!(crate::hub::auth::logically_remote(&forwarded));
    assert_eq!(owned_response(&router, &forwarded).await.status, 403);
    assert!(hints.snapshot().ssh);
    forwarded.path = "/api/open-folder".into();
    forwarded.body = serde_json::to_vec(&serde_json::json!({"path":paths.root()})).unwrap();
    assert_eq!(owned_response(&router, &forwarded).await.status, 403);
    assert!(dispatch.opened.lock().unwrap().is_empty());
    // The user at this PC (loopback peer, local Host, no forwarding header)
    // still opens folders and the raw log.
    // A browser here sends the Origin of the page it loaded from this Host.
    forwarded.host = "127.0.0.1:49297".into();
    for (name, value) in &mut forwarded.headers {
        if name == "Origin" {
            *value = "http://127.0.0.1:49297".into();
        }
    }
    assert!(!crate::hub::auth::logically_remote(&forwarded));
    assert_eq!(owned_response(&router, &forwarded).await.status, 200);
    assert_eq!(dispatch.opened.lock().unwrap().len(), 1);
    forwarded.path = "/api/agent-log/open".into();
    forwarded.query = format!("token=synthetic&session_id={}", binding.session.0);
    assert_eq!(owned_response(&router, &forwarded).await.status, 200);
    assert_eq!(
        dispatch.opened.lock().unwrap()[1],
        (
            OpenKind::Directory,
            paths.root().to_path_buf(),
            String::new()
        )
    );
    // The pickers and the terminal setting go through the same router.
    for (path, body) in [
        ("/api/pick-directory", "{}"),
        ("/api/pick-file", "{}"),
        ("/api/terminal-app", r#"{"terminal_app":"synthetic.exe"}"#),
    ] {
        let mut proxied = forwarded.clone();
        proxied.path = path.into();
        proxied.query = "token=synthetic".into();
        proxied.body = body.as_bytes().to_vec();
        proxied
            .headers
            .push(("X-Forwarded-For".into(), "203.0.113.10".into()));
        assert_eq!(
            owned_response(&router, &proxied).await.status,
            403,
            "{path}"
        );
        assert!(dispatch.picked.lock().unwrap().is_empty(), "{path}");
    }
    assert_eq!(
        std::fs::read(paths.resource(Resource::Config)).unwrap(),
        before
    );
    assert!(dispatch.picked.lock().unwrap().is_empty());
}
#[tokio::test]
async fn open_dir_path_refuses_other_machines_and_opens_only_what_exists() {
    let f = fixture();
    let root = f.http.paths.root().to_path_buf();
    let log = root.join("synthetic.log");
    std::fs::write(&log, b"fixture").unwrap();
    // Another machine, a device or a stream is refused before the file system
    // or the OS is touched.
    for bad in [
        r"\\attacker.example\share\x.log",
        "//attacker.example/share/x.log",
        r"\\.\pipe\x",
    ] {
        let (status, _) = open_dir_path(&f, bad).await;
        // Windows names the spelling; elsewhere `\\` is not even absolute.
        assert!(matches!(status, 400 | 403), "{bad}: {status}");
    }
    // A name that does not exist is never handed to the OS, whatever it
    // contains (a quote would end the quoted argument given to explorer).
    let missing = root.join("a\"b.log");
    let (status, _) = open_dir_path(&f, &missing.to_string_lossy()).await;
    // Windows cannot even resolve such a name (403); elsewhere it is missing.
    assert!(matches!(status, 403 | 404), "{status}");
    let (status, _) = open_dir_path(&f, &root.join("missing.log").to_string_lossy()).await;
    assert_eq!(status, 404);
    assert!(f.dispatch.opened.lock().unwrap().is_empty());
    // The ordinary case: the raw log of a conversation is shown in its folder.
    let (status, body) = open_dir_path(&f, &log.to_string_lossy()).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        *f.dispatch.opened.lock().unwrap(),
        vec![(OpenKind::Reveal, canonical(&log), String::new())]
    );
    // Not for a proxied caller, even one that holds a valid session.
    let mut proxied = request(
        "/api/open-dir",
        serde_json::json!({"kind":"path","path":log}),
    );
    proxied.host = "synthetic.test".into();
    assert_eq!(
        f.http.handle_authenticated(&proxied).await.unwrap().status,
        403
    );
    assert_eq!(f.dispatch.opened.lock().unwrap().len(), 1);
}
async fn open_dir_path(f: &Fixture, path: &str) -> (u16, serde_json::Value) {
    let response = f
        .http
        .handle_authenticated(&request(
            "/api/open-dir",
            serde_json::json!({"kind":"path","path":path}),
        ))
        .await
        .unwrap();
    (response.status, value(response))
}

#[tokio::test]
async fn path_exists_and_list_subdirs_refuse_unc_and_limit_remote_callers() {
    let f = fixture();
    let root = f.http.paths.root().to_path_buf();
    // The Hub's own folder is `inside`; `other` is a sibling no session uses.
    let inside = root.join("inside");
    let other = root.join("other");
    std::fs::create_dir_all(&inside).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    let http = HostHttp::new(
        f.http.paths.clone(),
        f.http.config.clone(),
        f.http.core.clone(),
        Arc::new(FilesService::new(inside.clone(), f.http.paths.clone())),
        f.dispatch.clone(),
        None,
    );
    let inside_raw = inside.to_string_lossy().into_owned();
    let other_raw = other.to_string_lossy().into_owned();
    let unc = r"\\attacker.example\share".to_owned();
    let slashes = "//attacker.example/share".to_owned();
    let body = serde_json::json!({"paths":[inside_raw, other_raw, unc, slashes]});
    // The user at this PC: folders are reported, a UNC spelling never.
    let local = value(
        http.handle_authenticated(&request("/api/path-exists", body.clone()))
            .await
            .unwrap(),
    );
    assert_eq!(local["results"][&inside_raw], true);
    assert_eq!(local["results"][&other_raw], true);
    assert_eq!(local["results"][&unc], false);
    assert_eq!(local["results"][&slashes], false);
    // A proxied caller learns only about folders it could list anyway.
    let mut proxied = request("/api/path-exists", body);
    proxied.host = "synthetic.test".into();
    let remote = value(http.handle_authenticated(&proxied).await.unwrap());
    assert_eq!(remote["results"][&inside_raw], true);
    assert_eq!(remote["results"][&other_raw], false);
    assert_eq!(remote["results"][&unc], false);
    // list-subdirs also refuses the spelling instead of connecting.
    for bad in [&unc, &slashes] {
        let response = http
            .handle_authenticated(&request(
                "/api/list-subdirs",
                serde_json::json!({ "path": bad }),
            ))
            .await
            .unwrap();
        assert_eq!(response.status, 400, "{bad}");
    }
}

#[tokio::test]
async fn default_open_judges_the_canonical_name_and_shows_other_types_in_their_folder() {
    let f = fixture();
    let root = f.http.paths.root().to_path_buf();
    let opened = |kind, path: &Path| (kind, canonical(path), String::new());
    let last = || f.dispatch.opened.lock().unwrap().pop().unwrap();
    for name in [
        "notes.txt",
        "photo.PNG",
        "report.pdf",
        "payload.Ps1",
        "payload.sh",
        "payload.jar",
        "payload.chm",
        "payload.py",
        "payload.appref-ms",
        "payload.bat",
        "README",
    ] {
        std::fs::write(root.join(name), b"synthetic").unwrap();
    }
    for name in ["docs", "Bundle.app"] {
        std::fs::create_dir(root.join(name)).unwrap();
    }
    // Spellings the OS rewrites before opening, and paths naming another
    // machine or a device, are refused before anything touches them. They
    // are written as text: joining `..` onto a `\\?\` path resolves it.
    let sep = std::path::MAIN_SEPARATOR;
    let payload = root.join("payload.bat").display().to_string();
    #[allow(unused_mut)]
    let mut refused = vec![
        format!("{}{sep}x{sep}..", root.join("payload.Ps1").display()),
        format!("{}{sep}.", root.join("docs").display()),
    ];
    #[cfg(windows)]
    refused.extend([
        format!("{payload}."),
        format!("{payload} "),
        format!("{payload}::$DATA"),
        r"\\synthetic.invalid\share\report.pdf".to_owned(),
        "//synthetic.invalid/share/report.pdf".to_owned(),
        r"\\?\UNC\synthetic.invalid\share\report.pdf".to_owned(),
        r"\\.\C:\synthetic\report.pdf".to_owned(),
    ]);
    for raw in &refused {
        for route in ["/api/open-default-file", "/api/open-folder"] {
            assert_eq!(open(&f, route, raw).await.0, 403, "{route} {raw}");
        }
    }
    assert!(f.dispatch.opened.lock().unwrap().is_empty());
    // A file of an allowed type opens, and the OS gets its canonical path.
    for name in ["notes.txt", "photo.PNG", "report.pdf"] {
        let path = root.join(name);
        assert_eq!(
            open(&f, "/api/open-default-file", &path).await,
            (200, serde_json::json!({"ok":true}))
        );
        assert_eq!(last(), opened(OpenKind::File, &path));
    }
    // Any other file, whatever this machine runs for it, is only selected in
    // its folder.
    for name in [
        "payload.Ps1",
        "payload.sh",
        "payload.jar",
        "payload.chm",
        "payload.py",
        "payload.appref-ms",
        "payload.bat",
        "README",
    ] {
        let path = root.join(name);
        assert_eq!(
            open(&f, "/api/open-default-file", &path).await,
            (200, serde_json::json!({"ok":true,"revealed":true}))
        );
        assert_eq!(last(), opened(OpenKind::Reveal, &path));
    }
    // The canonical `\\?\C:\` spelling of a local file is the same file.
    #[cfg(windows)]
    {
        let plain = crate::config::paths::equivalent_root_prefix(Path::new(&payload));
        for spelling in [
            plain.display().to_string(),
            format!(r"\\?\{}", plain.display()),
        ] {
            assert_eq!(
                open(&f, "/api/open-default-file", &spelling).await.1["revealed"],
                true,
                "{spelling}"
            );
            assert_eq!(last(), opened(OpenKind::Reveal, Path::new(&payload)));
        }
        // A `file:///C:/` URI with the scheme cut (`/C:/`), as AI CLIs print
        // paths, names the same disk path; a missing one is "not found", not
        // a refused spelling.
        let slash_disk = format!("/{}", plain.display().to_string().replace('\\', "/"));
        assert_eq!(
            open(&f, "/api/open-default-file", &slash_disk).await.1["revealed"],
            true,
            "{slash_disk}"
        );
        assert_eq!(last(), opened(OpenKind::Reveal, Path::new(&payload)));
        assert_eq!(
            open(
                &f,
                "/api/open-default-file",
                slash_disk.replace("payload.bat", "missing.txt")
            )
            .await
            .0,
            404
        );
    }
    // The name is judged after `..` and links are resolved.
    let roundabout = format!("{}{sep}..{sep}payload.bat", root.join("docs").display());
    assert_eq!(
        open(&f, "/api/open-default-file", &roundabout).await.1["revealed"],
        true
    );
    assert_eq!(last(), opened(OpenKind::Reveal, Path::new(&payload)));
    let link = root.join("innocent.txt");
    #[cfg(windows)]
    let linked = std::os::windows::fs::symlink_file(&payload, &link).is_ok();
    #[cfg(unix)]
    let linked = std::os::unix::fs::symlink(&payload, &link).is_ok();
    if linked {
        assert_eq!(
            open(&f, "/api/open-default-file", &link).await.1["revealed"],
            true
        );
        assert_eq!(last(), opened(OpenKind::Reveal, Path::new(&payload)));
    }
    // A folder opens as a folder; the macOS dispatch only selects a bundle.
    for name in ["docs", "Bundle.app"] {
        let path = root.join(name);
        assert_eq!(open(&f, "/api/open-default-file", &path).await.0, 200);
        assert_eq!(last(), opened(OpenKind::Directory, &path));
    }
    assert_eq!(
        open(&f, "/api/open-default-file", root.join("missing.txt"))
            .await
            .0,
        404
    );
    // "Open folder" hands the OS an existing folder only: the folder of a
    // file or of a missing name, never the file itself.
    assert_eq!(open(&f, "/api/open-folder", &payload).await.0, 200);
    assert_eq!(last(), opened(OpenKind::Directory, &root));
    let missing = root.join("docs").join("missing.txt");
    assert_eq!(open(&f, "/api/open-folder", &missing).await.0, 200);
    assert_eq!(last(), opened(OpenKind::Directory, &root.join("docs")));
    let under_file = root.join("payload.bat").join("missing");
    // A name under a file is refused either way. Unix resolves it with
    // ENOTDIR rather than "not found", so the root check refuses it first.
    let refused = if cfg!(windows) { 404 } else { 403 };
    assert_eq!(open(&f, "/api/open-folder", &under_file).await.0, refused);
    assert!(f.dispatch.opened.lock().unwrap().is_empty());
}
#[tokio::test]
async fn terminal_route_hands_a_folder_name_with_semicolons_to_the_dispatch_as_is() {
    // The native dispatch escapes `;` for Windows Terminal (U12); the route
    // must not alter the folder it was asked for.
    let f = fixture();
    let folder = f.http.paths.root().join("build;new-tab");
    std::fs::create_dir(&folder).unwrap();
    assert_eq!(open(&f, "/api/open-terminal", &folder).await.0, 200);
    assert_eq!(
        f.dispatch.opened.lock().unwrap().pop().unwrap(),
        (OpenKind::Terminal, canonical(&folder), String::new())
    );
}
#[tokio::test]
async fn audit_n12_the_terminal_gets_an_existing_folder_and_never_a_file_or_a_missing_name() {
    let f = fixture();
    let root = f.http.paths.root().to_owned();
    std::fs::create_dir(root.join("tools")).unwrap();
    // A file a terminal app would run if it were handed over.
    let script = root.join("tools").join("setup");
    std::fs::write(&script, b"synthetic").unwrap();
    assert_eq!(open(&f, "/api/open-terminal", &script).await.0, 200);
    assert_eq!(
        f.dispatch.opened.lock().unwrap().pop().unwrap(),
        (
            OpenKind::Terminal,
            canonical(&root.join("tools")),
            String::new()
        )
    );
    // A name that does not exist is text someone else wrote: with `;` in it,
    // a terminal app would read the rest as a command.
    for missing in [root.join("a;calc"), root.join("tools").join("a;calc")] {
        let (status, body) = open(&f, "/api/open-terminal", &missing).await;
        assert_eq!(status, 404, "{body}");
    }
    assert!(f.dispatch.opened.lock().unwrap().is_empty());
    // What is opened is the resolved folder, not the spelling that was sent.
    let sep = std::path::MAIN_SEPARATOR;
    let roundabout = format!("{}{sep}..{sep}tools", root.join("tools").display());
    assert_eq!(open(&f, "/api/open-terminal", &roundabout).await.0, 200);
    assert_eq!(
        f.dispatch.opened.lock().unwrap().pop().unwrap().1,
        canonical(&root.join("tools"))
    );
}
#[tokio::test]
async fn audit_n13_the_terminal_route_refuses_another_machine_before_touching_the_file_system() {
    let f = fixture();
    // Resolving any of these would make Windows connect to the named host.
    // The refusal is the one made on the spelling alone, not the later
    // "outside the roots" that follows a look at the file system.
    let spellings: &[&str] = if cfg!(windows) {
        &[
            r"\\synthetic-host.invalid\share\folder",
            "//synthetic-host.invalid/share/folder",
            r"\\?\UNC\synthetic-host.invalid\share\folder",
            r"\\.\pipe\synthetic",
        ]
    } else {
        // Elsewhere two leading separators are an ordinary local path; a
        // final `..` is still not taken as spelled.
        &["/synthetic/folder/.."]
    };
    for spelling in spellings {
        let (status, body) = open(&f, "/api/open-terminal", spelling).await;
        assert_eq!(status, 403, "{spelling}: {body}");
        assert!(body.to_string().contains("spelling"), "{spelling}: {body}");
    }
    assert!(f.dispatch.opened.lock().unwrap().is_empty());
}
#[test]
fn source_path_casefold_uses_unicode_classes_and_component_boundary() {
    assert!(ancestor(
        Path::new("/synthetic/root"),
        Path::new("/synthetic/root/child")
    ));
    assert!(!ancestor(
        Path::new("/synthetic/root"),
        Path::new("/synthetic/root2")
    ));
    #[cfg(windows)]
    {
        assert!(ancestor(Path::new(r"C:\Σ"), Path::new(r"c:\ς\child")));
        assert!(!ancestor(Path::new(r"C:\İ"), Path::new(r"c:\i\child")));
    }
}
