//! Session cards and ［続ける］ (see `resume`), driven through the HTTP owner in
//! the order the screen calls it, with the real engine registering the new
//! session against a real (temporary) database. No AI CLI runs: the native
//! start is captured. Synthetic only.
use super::*;
use crate::{
    config::{Config, Resource, RuntimePaths},
    hub::{http::Request, session_card_routes::SessionCardHttp},
    orchestration::child_launch::worktree::WorktreeGit,
    profile::registry::{Registry, default_adapters, embedded_definitions},
    proto::{self, provider::Layers, time::UNIX_EPOCH},
    storage::SqliteSessionStorage,
    terminal::{
        events::CoreEventBus,
        journal::{JournalOptions, SessionJournal},
        session::EngineOptions,
    },
};
use std::{sync::Mutex, time::Duration};

pub(super) const CONVERSATION: &str = "0f0f0f0f-0f0f-4f0f-8f0f-0f0f0f0f0f0f";

pub(super) fn now() -> Timestamp {
    UNIX_EPOCH + Duration::from_secs(1767323045)
}

struct Capture(Mutex<Vec<WrappedStartRequest>>);
impl WrappedSessionSpawner for Capture {
    fn start_wrapped<'a>(
        &'a self,
        request: WrappedStartRequest,
        _: &'a HttpWaitCancellation,
    ) -> CoreFuture<'a, SpawnStartOutcome> {
        Box::pin(async move {
            self.0.lock().unwrap().push(request);
            SpawnStartOutcome::Started { pid: 42 }
        })
    }
    fn spawn_and_wait<'a>(
        &'a self,
        _: WrappedSpawnSpec,
        _: Duration,
        _: &'a HttpWaitCancellation,
    ) -> CoreFuture<'a, SpawnWaitOutcome> {
        Box::pin(async { panic!("a continued session uses the native Start") })
    }
}
struct Policy;
impl SpawnLaunchPolicy for Policy {
    fn resolve(
        &self,
        spec: &WrappedSpawnSpec,
        base: &[String],
    ) -> std::io::Result<ResolvedSpawnPolicy> {
        Ok(ResolvedSpawnPolicy {
            base_environment: base.to_vec(),
            route_environment: vec![],
            subscription_environment: vec![],
            effective_route: String::new(),
            current_model: spec.model.clone(),
            resolved_model: spec.model.clone(),
            effort_args: vec![],
            ordinary_model_args: vec![],
            ordinary_permission_args: vec![],
        })
    }
    fn folder_trust(&self, _: &WrappedSpawnSpec, _: &[String]) -> std::io::Result<()> {
        Ok(())
    }
    fn registered_model(&self, _: &str, _: &str) -> std::io::Result<()> {
        Ok(())
    }
}
struct Hooks;
impl OrdinarySpawnHooks for Hooks {
    fn registered<'a>(
        &'a self,
        _: SessionBinding,
        _: SpawnRegistrationMetadata,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async { Ok(()) })
    }
    fn warning(&self, _: &'static str) {}
}
struct Boundary;
impl WrapperTransport for Boundary {
    fn send<'a>(
        &'a self,
        _: SessionBinding,
        _: proto::Message,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async { Ok(()) })
    }
}
impl CoreEffectSink for Boundary {
    fn apply<'a>(&'a self, _: CoreEffects) -> CoreFuture<'a, Result<(), CoreEffectFailure>> {
        Box::pin(async { Ok(()) })
    }
}

struct NoHostActions;
impl crate::application::host_actions::HostDispatch for NoHostActions {
    fn pick<'a>(
        &'a self,
        _: crate::application::host_actions::PickerKind,
    ) -> CoreFuture<'a, std::io::Result<String>> {
        Box::pin(async { panic!("the earlier screen opens no picker") })
    }
    fn open(
        &self,
        _: crate::application::host_actions::OpenKind,
        _: &Path,
        _: &str,
    ) -> std::io::Result<()> {
        panic!("the earlier screen opens nothing on the desktop")
    }
}

pub(super) struct Fixture {
    http: SessionCardHttp,
    pub(super) service: Arc<OrdinarySpawnService>,
    pub(super) storage: Arc<SqliteSessionStorage>,
    capture: Arc<Capture>,
    pub(super) project: PathBuf,
    pub(super) home: PathBuf,
    pub(super) rows: std::cell::Cell<i64>,
    pub(super) history: Arc<crate::application::agent_history::AgentHistory>,
    _tasks: crate::hub::task_owner::HubTaskOwner,
    // Last: on Windows the folder cannot be removed while a field above still
    // holds a file inside it.
    root: tempfile::TempDir,
}
impl Fixture {
    pub(super) fn new() -> Self {
        Self::with_added(vec![])
    }
    /// With AI CLIs a person added.
    pub(super) fn with_added(added: Vec<crate::proto::provider::Definition>) -> Self {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("project");
        let trial = root.path().join("trial");
        // Inside the trial root: a trial Hub reads no file outside it.
        let home = trial.join("actor");
        let installed = root.path().join("installed");
        for dir in [&project, &trial, &home, &installed] {
            std::fs::create_dir(dir).unwrap();
        }
        let paths = RuntimePaths::trial(&trial, 49183, &installed).unwrap();
        let storage = Arc::new(
            SqliteSessionStorage::open(
                &paths,
                StorageOptions::baseline(paths.resource(Resource::Logs)),
            )
            .unwrap(),
        );
        let config = Arc::new(ConfigStore::new(paths.clone(), Config::defaults(&paths)).unwrap());
        let capture = Arc::new(Capture(Mutex::new(vec![])));
        let core = Arc::new(SessionEngine::new(
            EngineOptions::default(),
            Arc::new(SessionJournal::new(
                paths.clone(),
                Some(storage.clone() as Arc<dyn SessionStorage>),
                JournalOptions {
                    session_enabled: false,
                    max_bytes: 0,
                },
            )),
            Arc::new(Boundary),
            Arc::new(Boundary),
            capture.clone(),
            CoreEventBus::new(32).unwrap(),
        ));
        let registry = Registry::build(
            Layers {
                embedded: Some(embedded_definitions().unwrap()),
                user: Some(added),
                ..Default::default()
            },
            &default_adapters(),
        );
        let tasks = crate::hub::task_owner::HubTaskOwner::new(tokio::runtime::Handle::current());
        let history = crate::application::agent_history::AgentHistory::new(
            core.clone(),
            paths.clone(),
            home.clone(),
            Arc::new(NoHostActions),
            Arc::new(|_| panic!("unexpected read warning")),
        );
        let service = Arc::new(
            OrdinarySpawnService::new(OrdinarySpawnDependencies {
                core,
                config: config.clone(),
                policy: Arc::new(Policy),
                registry: Arc::new(move || Ok(registry.clone())),
                // Never used: a continued session starts in its own folder.
                worktrees: NormalWorktreeLifecycle::new(
                    project.clone(),
                    WorktreeGit::new(root.path().join("no-git"), Default::default()),
                ),
                retained: None,
                hooks: Arc::new(Hooks),
                hub_cwd: project.clone(),
                home: home.clone(),
                environment: vec![],
                tasks: tasks.handle(),
                orchestration: None,
            })
            .unwrap(),
        );
        let http = SessionCardHttp::new(
            service.clone(),
            Some(storage.clone() as Arc<dyn SessionStorage>),
            config,
        )
        .with_history(history.clone());
        Self {
            http,
            service,
            storage,
            capture,
            project,
            home,
            rows: std::cell::Cell::new(0),
            history,
            _tasks: tasks,
            root,
        }
    }
    /// A row the Hub recorded for an ordinary start, then closed (a Hub
    /// restart unless `reason` says otherwise).
    pub(super) fn stopped(
        &self,
        provider: &str,
        conversation: &str,
        settings: &LaunchSpec,
    ) -> DbSessionId {
        self.row(
            provider,
            conversation,
            settings,
            |_| {},
            Some("hub_restart"),
        )
    }
    pub(super) fn row(
        &self,
        provider: &str,
        conversation: &str,
        settings: &LaunchSpec,
        edit: impl FnOnce(&mut SessionStart),
        end: Option<&str>,
    ) -> DbSessionId {
        let n = self.rows.get() + 1;
        self.rows.set(n);
        let live = LiveSessionId(900 + n);
        let mut start = SessionStart {
            live_session_id: live,
            provider: provider.into(),
            display: "Synthetic".into(),
            cwd: self.project.to_string_lossy().into_owned(),
            label: format!("synthetic-card-{n}"),
            state: "standby".into(),
            started_at: format!("2026-01-02T03:04:{n:02}+09:00"),
            jsonl_path: self
                .root
                .path()
                .join(format!("synthetic-{n}.jsonl"))
                .to_string_lossy()
                .into_owned(),
            agent_session_id: conversation.into(),
            launch_spec: settings.to_json(),
            ..Default::default()
        };
        edit(&mut start);
        let id = self.storage.start_session(start).unwrap();
        if let Some(reason) = end {
            self.storage.end_session(
                live,
                "disconnected",
                reason,
                now() + Duration::from_secs(n as u64),
            );
        }
        id
    }
    fn verified(&self, from_ui: bool) -> VerifiedConfirmationRequest {
        let epoch = self.service.core.auth_epoch();
        VerifiedConfirmationRequest::after_server_authentication(epoch)
            .with_ui_origin(from_ui.then(|| VerifiedUiOrigin::after_server_verification(epoch)))
    }
    pub(super) async fn call(
        &self,
        method: &str,
        path: &str,
        body: serde_json::Value,
        from_ui: bool,
    ) -> (u16, serde_json::Value) {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let request = Request {
            method: method.into(),
            path: path.into(),
            query: query.into(),
            body: if body.is_null() {
                vec![]
            } else {
                body.to_string().into_bytes()
            },
            ..Default::default()
        };
        let response = self
            .http
            .handle_authenticated(
                &request,
                &self.verified(from_ui),
                &HttpWaitCancellation::default(),
                now(),
                0,
            )
            .await;
        (
            response.status,
            serde_json::from_slice(&response.body).unwrap(),
        )
    }
    pub(super) async fn cards(&self) -> Vec<serde_json::Value> {
        let (status, body) = self
            .call("GET", "/api/session-cards", serde_json::Value::Null, true)
            .await;
        assert_eq!(status, 200, "{body}");
        body["cards"].as_array().unwrap().clone()
    }
    async fn resume(&self, row: DbSessionId, risk_confirmed: bool) -> (u16, serde_json::Value) {
        self.call(
            "POST",
            "/api/session-cards/resume",
            serde_json::json!({"db_session_id": row.0, "risk_confirmed": risk_confirmed}),
            true,
        )
        .await
    }
    pub(super) fn started(&self) -> Vec<WrappedStartRequest> {
        std::mem::take(&mut *self.capture.0.lock().unwrap())
    }
    /// The wrapper the captured start launched registers, as it would.
    async fn register(&self, request: &WrappedStartRequest) -> SessionBinding {
        let registration = self
            .service
            .core
            .register(
                RegisterRequest {
                    message: proto::Message {
                        provider: request.spec.provider.clone(),
                        display_name: "Synthetic".into(),
                        cwd: request.spec.cwd.to_string_lossy().into_owned(),
                        label: request.spec.label.clone(),
                        pid: 42,
                        cols: 120,
                        rows: 30,
                        ..Default::default()
                    },
                    spawn_proof: request
                        .spec
                        .registration_proof
                        .as_ref()
                        .map(|p| p.as_header_value().to_owned()),
                },
                WrapperConnectionId(7),
                now(),
            )
            .await
            .unwrap();
        registration.binding
    }
}
pub(super) fn ids(cards: &[serde_json::Value]) -> Vec<i64> {
    cards
        .iter()
        .map(|c| c["session_db_id"].as_i64().unwrap())
        .collect()
}
pub(super) fn settings() -> LaunchSpec {
    LaunchSpec {
        model: "synthetic-model".into(),
        permission_mode: "acceptEdits".into(),
        execution_mode: "interactive".into(),
        label: "synthetic".into(),
        delegation: true,
        ..Default::default()
    }
}

/// The whole round: a stopped row is a card, ［続ける］ starts its conversation
/// with the same settings and no prompt, the new row names the stopped one,
/// the card is one card, a second press starts nothing, and × takes the card
/// off for good while the history keeps both rows.
#[tokio::test]
async fn a_stopped_session_is_a_card_continues_once_and_leaves_the_cards_with_x() {
    let f = Fixture::new();
    let stopped = f.stopped("claude", CONVERSATION, &settings());

    let cards = f.cards().await;
    assert_eq!(ids(&cards), [stopped.0]);
    let card = &cards[0];
    assert_eq!(card["provider"], "claude");
    assert_eq!(card["name"], "synthetic-card-1");
    assert_eq!(card["end_reason"], "hub_restart");
    assert_eq!(card["state"], "disconnected");
    assert_eq!(card["resumable"], true);
    assert_eq!(card["resume_blocker"], "");
    assert_eq!(card["cwd_exists"], true);
    assert_eq!(card["skips_confirmation"], false);
    assert!(card["live_session_id"].is_null());

    // Only the signed-in dashboard starts it.
    let (status, body) = f
        .call(
            "POST",
            "/api/session-cards/resume",
            serde_json::json!({"db_session_id": stopped.0}),
            false,
        )
        .await;
    assert_eq!(
        (status, body["error"].as_str()),
        (403, Some("dashboard_required"))
    );
    assert!(f.started().is_empty());

    let (status, body) = f.resume(stopped, false).await;
    assert_eq!(
        (status, &body["status"]),
        (200, &serde_json::json!("started"))
    );
    let started = f.started();
    assert_eq!(started.len(), 1);
    let start = &started[0];
    assert_eq!(
        start.kind,
        WrappedStartKind::Resume {
            conversation: crate::proto::core::ConversationArg::new(CONVERSATION).unwrap(),
            delegation: true,
        }
    );
    assert_eq!(start.spec.provider, "claude");
    assert_eq!(start.spec.cwd, f.project);
    assert_eq!(start.spec.permission_mode, "acceptEdits");
    assert_eq!(start.spec.model, "synthetic-model");
    assert_eq!(start.spec.label, "synthetic-card-1");
    assert!(start.spec.initial_prompt.is_empty());
    let metadata = &start.spec.registration_metadata;
    assert!(metadata.initial_prompt.is_empty() && !metadata.prompt_at_launch);
    assert_eq!(metadata.resumed_from, Some(stopped));
    assert_eq!(metadata.resumed_conversation, CONVERSATION);

    // While the wrapper starts, another press starts nothing.
    let (status, body) = f.resume(stopped, false).await;
    assert_eq!(
        (status, &body["status"]),
        (200, &serde_json::json!("starting"))
    );
    assert!(f.started().is_empty());

    // It registers: the new row names the stopped one and keeps the
    // conversation (the wrapper named none, as with `--resume`).
    let binding = f.register(start).await;
    let new_row = f
        .storage
        .session_overview_by_live_session(binding.session)
        .unwrap()
        .id;
    let meta = f.storage.session_resume_meta(new_row).unwrap();
    assert_eq!(meta.resumed_from, Some(stopped));
    assert_eq!(meta.agent_session_id, CONVERSATION);
    // The stopped card gives way to the running session (the live list).
    assert!(f.cards().await.is_empty());
    let (status, body) = f.resume(stopped, false).await;
    assert_eq!(
        (status, &body["status"], body["session_id"].as_i64()),
        (
            200,
            &serde_json::json!("already_running"),
            Some(binding.session.0)
        )
    );
    assert!(f.started().is_empty());
    // The running row itself is refused, with the session to move to.
    let (status, body) = f.resume(new_row, false).await;
    assert_eq!(
        (status, body["error"].as_str(), body["session_id"].as_i64()),
        (409, Some("session_running"), Some(binding.session.0))
    );

    // It stops: one card again, the new row, naming the old one.
    let _ = f
        .service
        .core
        .disconnected(binding, now() + Duration::from_secs(60))
        .unwrap();
    f.storage.end_session(
        binding.session,
        "disconnected",
        "",
        now() + Duration::from_secs(60),
    );
    let cards = f.cards().await;
    assert_eq!(ids(&cards), [new_row.0]);
    assert_eq!(cards[0]["resumed_from"].as_i64(), Some(stopped.0));
    assert_eq!(
        cards[0]["live_session_id"].as_i64(),
        Some(binding.session.0)
    );

    // ×: off the cards, still in the history.
    for from_ui in [false, true] {
        let (status, _) = f
            .call(
                "POST",
                "/api/session-cards/dismiss",
                serde_json::json!({"db_session_id": new_row.0}),
                from_ui,
            )
            .await;
        assert_eq!(status, if from_ui { 200 } else { 403 });
    }
    assert!(f.cards().await.is_empty());
    let history: Vec<_> = f
        .storage
        .list_sessions(100, true)
        .unwrap()
        .unwrap_or_default()
        .iter()
        .map(|s| s.id)
        .collect();
    assert!(history.contains(&stopped) && history.contains(&new_row));
    let (status, _) = f
        .call(
            "POST",
            "/api/session-cards/dismiss",
            serde_json::json!({"db_session_id": 999_999}),
            true,
        )
        .await;
    assert_eq!(status, 404);
}

/// What cannot be continued says why and starts nothing; what is not a
/// person's own session is never a card.
#[tokio::test]
async fn rows_that_cannot_continue_name_the_reason_and_start_nothing() {
    let f = Fixture::new();
    let no_id = f.stopped("claude", "", &settings());
    let undeclared = f.stopped("command-code", CONVERSATION, &settings());
    let gone = f.row(
        "codex",
        CONVERSATION,
        &settings(),
        |s| s.cwd = f.root.path().join("removed").to_string_lossy().into_owned(),
        Some("user_exit_all"),
    );
    let child = f.row(
        "claude",
        CONVERSATION,
        &settings(),
        |s| s.parent_session_id = LiveSessionId(1),
        Some(""),
    );
    let conductor = f.row(
        "claude",
        CONVERSATION,
        &settings(),
        |s| s.orchestration_id = OrchestrationId("synthetic-relay".into()),
        Some(""),
    );
    let headless = f.stopped(
        "claude",
        CONVERSATION,
        &LaunchSpec {
            execution_mode: "headless".into(),
            ..settings()
        },
    );
    let running = f.row("claude", CONVERSATION, &settings(), |_| {}, None);

    let cards = f.cards().await;
    assert_eq!(ids(&cards), [gone.0, undeclared.0, no_id.0], "newest first");
    let blocker = |id: DbSessionId| {
        let card = cards.iter().find(|c| c["session_db_id"] == id.0).unwrap();
        assert_eq!(card["resumable"], false);
        card["resume_blocker"].as_str().unwrap().to_owned()
    };
    assert_eq!(blocker(no_id), resume::NO_CONVERSATION);
    assert_eq!(blocker(undeclared), resume::PROVIDER_CANNOT_RESUME);
    assert_eq!(blocker(gone), resume::CWD_MISSING);

    for (row, status, error, reason) in [
        (no_id, 409, "resume_unavailable", "no_conversation_id"),
        (
            undeclared,
            409,
            "resume_unavailable",
            "provider_cannot_resume",
        ),
        (gone, 400, "cwd_missing", "cwd_missing"),
        (child, 400, "session_not_resumable", "child"),
        (conductor, 400, "session_not_resumable", "orchestration"),
        (headless, 400, "session_not_resumable", "headless"),
        (running, 409, "session_running", "running"),
        (DbSessionId(999_999), 404, "session_not_found", "not_found"),
    ] {
        let (got, body) = f.resume(row, true).await;
        assert_eq!(
            (got, body["error"].as_str(), body["reason"].as_str()),
            (status, Some(error), Some(reason)),
            "{row:?}"
        );
    }
    assert!(f.started().is_empty());
}

/// A session started with approvals skipped is marked on its card and asks for
/// the same confirmation as `/api/spawn` before it is continued.
#[tokio::test]
async fn a_session_that_skipped_approvals_asks_again_before_it_continues() {
    let f = Fixture::new();
    let bypass = f.stopped(
        "claude",
        CONVERSATION,
        &LaunchSpec {
            permission_mode: "bypassPermissions".into(),
            ..settings()
        },
    );
    assert_eq!(f.cards().await[0]["skips_confirmation"], true);
    let (status, body) = f.resume(bypass, false).await;
    assert_eq!(
        (status, body["error"].as_str()),
        (400, Some("risk_confirmation_required"))
    );
    assert!(f.started().is_empty());
    let (status, body) = f.resume(bypass, true).await;
    assert_eq!(
        (status, &body["status"]),
        (200, &serde_json::json!("started"))
    );
    let started = f.started();
    assert_eq!(started[0].spec.permission_mode, "bypassPermissions");
    assert!(started[0].spec.risk_confirmed);
}

/// A row with no saved settings (a session started outside the Hub's start)
/// continues with the default settings, in the profile it ran with.
#[tokio::test]
async fn a_row_without_saved_settings_continues_with_the_defaults_and_its_profile() {
    let f = Fixture::new();
    let row = f.row(
        "codex",
        CONVERSATION,
        &LaunchSpec::default(),
        |s| {
            s.launch_spec = String::new();
            s.subscription_id = String::new();
        },
        Some("hub_restart"),
    );
    let (status, body) = f.resume(row, false).await;
    assert_eq!(
        (status, &body["status"]),
        (200, &serde_json::json!("started")),
        "{body}"
    );
    let started = f.started();
    let spec = &started[0].spec;
    assert!(spec.model.is_empty() && spec.permission_mode.is_empty() && spec.sandbox.is_empty());
    assert!(spec.subscription_profile_id.is_empty());
    assert!(matches!(
        started[0].kind,
        WrappedStartKind::Resume { conversation, .. } if conversation.as_str() == CONVERSATION
    ));
}

/// The number of cards follows the setting (10, 20 or 30; 20 by default).
#[tokio::test]
async fn the_cards_keep_as_many_as_the_setting() {
    let f = Fixture::new();
    for _ in 0..25 {
        f.stopped("claude", CONVERSATION, &settings());
    }
    let (_, body) = f
        .call("GET", "/api/session-cards", serde_json::Value::Null, true)
        .await;
    assert_eq!(body["limit"], 20);
    assert_eq!(body["cards"].as_array().unwrap().len(), 20);
}

/// The earlier screen of a stopped card: the AI CLI's own conversation
/// record, read and masked without starting anything, after the Hub that ran
/// the session is gone.
#[tokio::test]
async fn a_stopped_card_shows_its_earlier_conversation_without_starting_anything() {
    let f = Fixture::new();
    let row = f.stopped("claude", CONVERSATION, &settings());
    let dir = crate::application::agent_history::claude_project_dir(
        f.service.config.runtime_paths(),
        &f.home.join(".claude"),
        &f.project.to_string_lossy(),
    )
    .unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(format!("{CONVERSATION}.jsonl")),
        concat!(
            "{\"type\":\"user\",\"message\":{\"content\":\"synthetic question\"}}\n",
            "{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"text\",",
            "\"text\":\"synthetic answer ANTHROPIC_API_KEY=synthetic_secret\"}]}}\n",
        ),
    )
    .unwrap();
    let path = |id: &str| format!("/api/session-cards/transcript?session_db_id={id}&limit=10");
    let (status, body) = f
        .call(
            "GET",
            &path(&row.0.to_string()),
            serde_json::Value::Null,
            true,
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["messages"].as_array().unwrap().len(), 2, "{body}");
    let text = body.to_string();
    assert!(text.contains("synthetic question") && text.contains("synthetic answer"));
    assert!(!text.contains("synthetic_secret"));
    assert!(f.started().is_empty());
    for (id, status) in [("999999", 404), ("0", 400), ("x", 400)] {
        let (got, _) = f
            .call("GET", &path(id), serde_json::Value::Null, true)
            .await;
        assert_eq!(got, status, "{id}");
    }
}
