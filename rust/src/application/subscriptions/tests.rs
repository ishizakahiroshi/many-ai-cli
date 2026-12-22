use super::*;
use crate::{
    hub::task_owner::HubTaskOwner,
    terminal::{
        events::CoreEventBus,
        journal::{JournalOptions, SessionJournal},
        session::EngineOptions,
    },
};
use std::sync::atomic::{AtomicUsize, Ordering};
struct Boundary;
impl WrapperTransport for Boundary {
    fn send<'a>(
        &'a self,
        _: SessionBinding,
        _: crate::proto::Message,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async { panic!("no provider terminal in CRUD fixture") })
    }
}
impl CoreEffectSink for Boundary {
    fn apply<'a>(&'a self, _: CoreEffects) -> CoreFuture<'a, Result<(), CoreEffectFailure>> {
        Box::pin(async { Ok(()) })
    }
}
impl WrappedSessionSpawner for Boundary {
    fn spawn_and_wait<'a>(
        &'a self,
        spec: WrappedSpawnSpec,
        _: Duration,
        _: &'a HttpWaitCancellation,
    ) -> CoreFuture<'a, SpawnWaitOutcome> {
        Box::pin(async move {
            assert!(spec.subscription_login || spec.usage_probe);
            assert!(spec.cwd.ends_with(if spec.usage_probe {
                "usage-probe"
            } else {
                "subscription-login"
            }));
            SpawnWaitOutcome::Failed("synthetic startup failure".into())
        })
    }
}
#[derive(Default)]
struct Cli {
    calls: AtomicUsize,
    usage_calls: AtomicUsize,
}
impl cli::SubscriptionCli for Cli {
    fn status<'a>(
        &'a self,
        _: &'a str,
        _: &'a Path,
        _: Duration,
        _: &'a TaskCancellation,
    ) -> CoreFuture<'a, io::Result<cli::Status>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async {
            Ok(cli::Status {
                logged_in: true,
                plan: "plus".into(),
                method: "chatgpt".into(),
                ..Default::default()
            })
        })
    }
}
impl appserver::SubscriptionUsageCli for Cli {
    fn codex_usage<'a>(
        &'a self,
        _: &'a Path,
        _: &'a TaskCancellation,
    ) -> CoreFuture<'a, io::Result<appserver::CodexUsage>> {
        self.usage_calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Err(io::Error::other("synthetic appserver unavailable")) })
    }
}
struct Hooks;
impl probe::SubscriptionProbeHooks for Hooks {
    fn dismiss<'a>(&'a self, _: SessionBinding) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async { panic!("failed fixture never registered") })
    }
    fn wrapper_pid(&self, _: SessionBinding) -> Option<u32> {
        None
    }
    fn recover_process(&self, _: u32) -> io::Result<()> {
        panic!("no recovery PID in CRUD fixture")
    }
}
use std::io;
struct Fixture {
    service: Arc<SubscriptionService>,
    cli: Arc<Cli>,
    _tasks: HubTaskOwner,
    _root: tempfile::TempDir,
    _installed: tempfile::TempDir,
}
fn fixture() -> Fixture {
    fixture_with_spawner(Arc::new(Boundary))
}
#[tokio::test]
async fn profile_add_keeps_its_directory_for_required_local_policy_and_rechecks_it_at_launch() {
    let f = fixture();
    let home = f.service.home.join(".codex");
    std::fs::create_dir(&home).unwrap();
    std::fs::write(
        home.join("config.toml"),
        "[sandbox_workspace_write]\nnetwork_access=false\n",
    )
    .unwrap();
    let list = f
        .service
        .add("codex", "test", "test")
        .unwrap_or_else(|e| panic!("{}", e.detail));
    let row = &list["providers"][1]["profiles"][0];
    assert!(!row["policy_missing"].as_array().unwrap().is_empty());
    let folder = PathBuf::from(row["profile_dir"].as_str().unwrap());
    let mut cfg = f.service.config.snapshot().unwrap().config;
    cfg.subscriptions.get_mut("codex").unwrap()[0].settings_sync = Some(false);
    std::fs::write(folder.join("config.toml"), "").unwrap();
    assert!(
        f.service
            .launcher
            .launch(&cfg, "codex", "test", &[])
            .is_err()
    );
    std::fs::write(
        folder.join("config.toml"),
        "[sandbox_workspace_write]\nnetwork_access = false\n",
    )
    .unwrap();
    f.service
        .launcher
        .launch(&cfg, "codex", "test", &[])
        .unwrap();
}
fn fixture_with_spawner(spawner: Arc<dyn WrappedSessionSpawner>) -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let installed = tempfile::tempdir().unwrap();
    let paths = RuntimePaths::trial(root.path(), 49273, installed.path()).unwrap();
    let home = root.path().join("home");
    std::fs::create_dir(&home).unwrap();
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
        spawner,
        CoreEventBus::new(16).unwrap(),
    ));
    let tasks = HubTaskOwner::new(tokio::runtime::Handle::current());
    let cli = Arc::new(Cli::default());
    let service = SubscriptionService::new(SubscriptionDependencies {
        paths: paths.clone(),
        home: home.clone(),
        config,
        launcher: Arc::new(SubscriptionLauncher::new(paths, home, root.path().into())),
        core,
        cli: cli.clone(),
        environment: vec![],
        tasks: tasks.handle(),
        warning: Arc::new(|_| {}),
        probe_hooks: Arc::new(Hooks),
    });
    Fixture {
        service,
        cli,
        _tasks: tasks,
        _root: root,
        _installed: installed,
    }
}

struct StalledSpawn;
impl WrappedSessionSpawner for StalledSpawn {
    fn spawn_and_wait<'a>(
        &'a self,
        spec: WrappedSpawnSpec,
        wait: Duration,
        _: &'a HttpWaitCancellation,
    ) -> CoreFuture<'a, SpawnWaitOutcome> {
        Box::pin(async move {
            assert!(spec.usage_probe);
            assert_eq!(wait, Duration::from_secs(20));
            // Deliberately violate the spawner's own 20-second wait to exercise
            // the actual probe service's independent work deadline.
            tokio::time::sleep(Duration::from_secs(70)).await;
            panic!("probe work deadline did not cancel the stalled synthetic spawn")
        })
    }
}

#[tokio::test(start_paused = true)]
async fn probe_work_deadline_releases_claim_when_spawn_never_registers() {
    let f = fixture_with_spawner(Arc::new(StalledSpawn));
    f.service
        .add("claude", "p1", "synthetic")
        .unwrap_or_else(|_| panic!("add profile"));
    let started = tokio::time::Instant::now();
    let error = f
        .service
        .probe(
            "claude",
            "p1",
            false,
            Timestamp::now(),
            &TaskCancellation::default(),
        )
        .await
        .err()
        .unwrap();
    assert_eq!(error.status, 504);
    assert_eq!(error.code, "probe_timeout");
    assert_eq!(started.elapsed(), Duration::from_secs(60));
    assert!(!f.service.probes.running("claude", "p1"));
    assert!(
        !f.service
            .paths
            .root()
            .join("usage-probe/active/claude-p1.json")
            .exists()
    );
    assert_eq!(f._tasks.snapshot().effects.running, 0);
    eprintln!(
        "synthetic stalled probe: work_elapsed_ms={}",
        started.elapsed().as_millis()
    );
}
#[tokio::test]
async fn crud_uses_single_config_registry_and_never_reads_credentials() {
    let f = fixture();
    let base = f
        .service
        .paths
        .resource(Resource::Subscriptions)
        .join("codex");
    std::fs::create_dir_all(base.join("p1")).unwrap();
    let list = f
        .service
        .add("codex", "", " Main profile ")
        .unwrap_or_else(|e| panic!("{}", e.detail));
    let row = &list["providers"][1]["profiles"][0];
    assert_eq!(row["id"], "main-profile");
    assert!(row["profile_dir"].as_str().unwrap().ends_with("p2"));
    let profile = PathBuf::from(row["profile_dir"].as_str().unwrap());
    std::fs::write(
        profile.join("auth.json"),
        b"synthetic credential never returned",
    )
    .unwrap();
    let list = f
        .service
        .update(
            "codex",
            "MAIN-PROFILE",
            Some(" New name "),
            Some(false),
            None,
            None,
        )
        .unwrap_or_else(|e| panic!("{}", e.detail));
    assert_eq!(list["providers"][1]["profiles"][0]["enabled"], false);
    assert!(!list.to_string().contains("synthetic credential"));
    // ブラウザ操作の申告: 未設定の間は一覧に出ない。yes / no は往復し、unknown は未設定へ戻す。
    assert!(list["providers"][1]["profiles"][0]["browser_use"].is_null());
    for (sent, shown) in [("yes", "yes"), ("no", "no")] {
        let list = f
            .service
            .update("codex", "main-profile", None, None, Some(sent), None)
            .unwrap_or_else(|e| panic!("{}", e.detail));
        assert_eq!(list["providers"][1]["profiles"][0]["browser_use"], shown);
        assert_eq!(list["providers"][1]["profiles"][0]["enabled"], false);
    }
    assert_eq!(
        f.service.config.snapshot().unwrap().config.subscriptions["codex"][0].browser_use,
        Some(false)
    );
    let list = f
        .service
        .update("codex", "main-profile", None, None, Some("unknown"), None)
        .unwrap_or_else(|e| panic!("{}", e.detail));
    assert!(list["providers"][1]["profiles"][0]["browser_use"].is_null());
    assert!(
        f.service
            .update("codex", "main-profile", None, None, Some("maybe"), None)
            .is_err()
    );
    let removed = f
        .service
        .remove("codex", "main-profile", true)
        .unwrap_or_else(|e| panic!("{}", e.detail));
    assert_eq!(removed["credentials_deleted"], true);
    assert!(!profile.exists());
    assert_eq!(f.cli.calls.load(Ordering::SeqCst), 0);
    assert!(f.service.core.snapshots().is_empty());
}
/// 本人の skill と全体の指示を渡さない設定: 渡さないやり方を宣言している provider の
/// 新しい契約は、指定が無ければ渡さないで作り、指定があればそのとおり。宣言の無い
/// provider の契約は未設定（渡す）のままで、渡さないにはできない。今ある契約（値が
/// 無い）は渡すのままで、ほかの変更でも書き換わらない。
#[tokio::test]
async fn new_profiles_of_a_provider_that_can_withhold_are_created_withholding() {
    let f = fixture();
    let section = |list: &Value, provider: &str| {
        list["providers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["provider"] == provider)
            .cloned()
            .unwrap()
    };
    let row = |list: &Value, provider: &str, id: &str| {
        section(list, provider)["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == id)
            .cloned()
            .unwrap()
    };
    let stored = |provider: &str, id: &str| {
        config::find_subscription(
            &f.service.config.snapshot().unwrap().config.subscriptions,
            provider,
            id,
        )
        .unwrap()
        .withhold_user_context
    };
    let list = f
        .service
        .add("opencode", "first", "first")
        .unwrap_or_else(|e| panic!("{}", e.detail));
    assert_eq!(section(&list, "opencode")["withhold_supported"], true);
    assert_eq!(
        row(&list, "opencode", "first")["withhold_user_context"],
        true
    );
    assert_eq!(stored("opencode", "first"), Some(true));
    let list = f
        .service
        .add_with("opencode", "second", "second", Some(false))
        .unwrap_or_else(|e| panic!("{}", e.detail));
    assert_eq!(
        row(&list, "opencode", "second")["withhold_user_context"],
        false
    );
    assert_eq!(stored("opencode", "second"), Some(false));

    // A provider that declares no way: left unset, and it cannot be set.
    let list = f
        .service
        .add("claude", "plain", "plain")
        .unwrap_or_else(|e| panic!("{}", e.detail));
    assert!(section(&list, "claude")["withhold_supported"].is_null());
    assert!(row(&list, "claude", "plain")["withhold_user_context"].is_null());
    assert_eq!(stored("claude", "plain"), None);
    assert_eq!(
        f.service
            .add_with("claude", "closed", "closed", Some(true))
            .err()
            .unwrap()
            .status,
        400
    );
    assert_eq!(
        f.service
            .update("claude", "plain", None, None, None, Some(true))
            .err()
            .unwrap()
            .status,
        400
    );
    f.service
        .update("claude", "plain", None, None, None, Some(false))
        .unwrap_or_else(|e| panic!("{}", e.detail));
    assert_eq!(stored("claude", "plain"), None);

    // Switching it on the screen.
    let list = f
        .service
        .update("opencode", "first", None, None, None, Some(false))
        .unwrap_or_else(|e| panic!("{}", e.detail));
    assert_eq!(
        row(&list, "opencode", "first")["withhold_user_context"],
        false
    );
    assert_eq!(stored("opencode", "first"), Some(false));
    f.service
        .update("opencode", "first", None, None, None, Some(true))
        .unwrap_or_else(|e| panic!("{}", e.detail));
    assert_eq!(stored("opencode", "first"), Some(true));

    // A profile that existed before (no value) passes them, and a rename
    // keeps it so.
    let snapshot = f.service.config.snapshot().unwrap();
    let mut changed = snapshot.config.clone();
    changed
        .subscriptions
        .get_mut("opencode")
        .unwrap()
        .push(SubscriptionProfile {
            id: "older".into(),
            dir: "p9".into(),
            ..Default::default()
        });
    f.service
        .config
        .publish_legacy_without_persist(snapshot.revision, changed)
        .unwrap();
    let list = f
        .service
        .update("opencode", "older", Some("renamed"), None, None, None)
        .unwrap_or_else(|e| panic!("{}", e.detail));
    assert_eq!(
        row(&list, "opencode", "older")["withhold_user_context"],
        false
    );
    assert_eq!(stored("opencode", "older"), None);
}
#[tokio::test]
async fn signed_in_status_updates_plan_and_probe_failure_releases_marker() {
    let f = fixture();
    f.service
        .add("codex", "p1", "codex")
        .unwrap_or_else(|e| panic!("{}", e.detail));
    let status = f
        .service
        .test("codex", "p1", &TaskCancellation::default())
        .await
        .unwrap_or_else(|e| panic!("{}", e.detail));
    assert_eq!(status["logged_in"], true);
    assert_eq!(
        f.service.config.snapshot().unwrap().config.subscriptions["codex"][0].plan,
        "plus"
    );
    f.service
        .add("claude", "p1", "claude")
        .unwrap_or_else(|e| panic!("{}", e.detail));
    let failed = f
        .service
        .probe(
            "claude",
            "p1",
            false,
            Timestamp::now(),
            &TaskCancellation::default(),
        )
        .await
        .err()
        .unwrap();
    assert_eq!(failed.status, 502);
    assert!(!f.service.probes.running("claude", "p1"));
    assert!(
        !f.service
            .paths
            .root()
            .join("usage-probe/active/claude-p1.json")
            .exists()
    );
    let cancelled = f
        .service
        .probe(
            "claude",
            "p1",
            true,
            Timestamp::now(),
            &TaskCancellation::default(),
        )
        .await
        .err()
        .unwrap();
    assert_eq!(cancelled.status, 404);
}
#[tokio::test]
async fn add_save_failure_rolls_back_reserved_profile_but_update_keeps_memory() {
    let f = fixture();
    let config_path = f.service.paths.resource(Resource::Config);
    std::fs::create_dir(&config_path).unwrap();
    let failed = f.service.add("codex", "p1", "test").err().unwrap();
    assert_eq!(failed.status, 500);
    assert!(
        !f.service
            .config
            .snapshot()
            .unwrap()
            .config
            .subscriptions
            .contains_key("codex")
    );
    std::fs::remove_dir(&config_path).unwrap();
    f.service
        .add("codex", "p1", "first")
        .unwrap_or_else(|e| panic!("{}", e.detail));
    std::fs::remove_file(&config_path).unwrap();
    std::fs::create_dir(&config_path).unwrap();
    assert!(
        f.service
            .update("codex", "p1", Some("retained"), None, None, None)
            .is_err()
    );
    assert_eq!(
        f.service.config.snapshot().unwrap().config.subscriptions["codex"][0].name,
        "retained"
    );
}
#[tokio::test]
async fn audit_u7_b2_removing_a_profile_keeps_a_folder_another_profile_shares() {
    let f = fixture();
    f.service
        .add("codex", "first", "first")
        .unwrap_or_else(|e| panic!("{}", e.detail));
    let snapshot = f.service.config.snapshot().unwrap();
    let mut changed = snapshot.config.clone();
    let dir = changed.subscriptions["codex"][0].dir.clone();
    changed
        .subscriptions
        .get_mut("codex")
        .unwrap()
        .push(SubscriptionProfile {
            id: "second".into(),
            dir: dir.clone(),
            ..Default::default()
        });
    f.service
        .config
        .publish_then_persist_legacy(snapshot.revision, changed)
        .unwrap();
    let folder = f
        .service
        .resolve("codex", "second")
        .unwrap_or_else(|e| panic!("{}", e.detail))
        .unwrap()
        .path;
    std::fs::write(folder.join("auth.json"), b"synthetic second login").unwrap();
    let removed = f
        .service
        .remove("codex", "first", true)
        .unwrap_or_else(|e| panic!("{}", e.detail));
    assert_eq!(removed["credentials_deleted"], false);
    assert_eq!(
        std::fs::read(folder.join("auth.json")).unwrap(),
        b"synthetic second login"
    );
    // The last profile on the folder still deletes it.
    let removed = f
        .service
        .remove("codex", "second", true)
        .unwrap_or_else(|e| panic!("{}", e.detail));
    assert_eq!(removed["credentials_deleted"], true);
    assert!(!folder.exists());
}
#[tokio::test]
async fn audit_u7_b3_a_second_profile_from_a_long_name_still_gets_a_valid_id() {
    let f = fixture();
    for length in [63, 64] {
        let name = "a".repeat(length);
        for _ in 0..2 {
            f.service
                .add("claude", "", &name)
                .unwrap_or_else(|e| panic!("{length}: {}", e.detail));
        }
    }
    let ids: Vec<String> = f.service.config.snapshot().unwrap().config.subscriptions["claude"]
        .iter()
        .map(|p| p.id.clone())
        .collect();
    assert_eq!(
        ids,
        [
            "a".repeat(63),
            format!("{}-2", "a".repeat(62)),
            "a".repeat(64),
            format!("{}-3", "a".repeat(62)),
        ]
    );
    let existing = BTreeSet::from(["x-y".to_owned(), format!("{}-y", "x".repeat(61))]);
    let base = format!("{}-y", "x".repeat(61));
    // A cut that ends on a separator drops it before the suffix.
    assert_eq!(unique_id(&base, &existing), format!("{}-2", "x".repeat(61)));
}
#[test]
fn subscription_ids_use_pinned_go_simple_lower_without_expansion() {
    assert_eq!(config::normalize_subscription_id(" İ "), "i");
    assert!(config::validate_subscription_id(&config::normalize_subscription_id("İ")).is_ok());
    assert_eq!(slug(" Main profile "), "main-profile");
    assert_eq!(display_name(" x\u{0007}y "), "xy");
}

#[tokio::test]
async fn refresh_wrong_session_profile_or_home_never_launches_usage_cli() {
    let f = fixture();
    for id in ["p1", "p2"] {
        f.service
            .add("codex", id, id)
            .unwrap_or_else(|e| panic!("{}", e.detail));
    }
    let home = f
        .service
        .resolve("codex", "p1")
        .unwrap_or_else(|e| panic!("{}", e.detail))
        .unwrap()
        .path;
    let binding = f
        .service
        .core
        .register(
            RegisterRequest {
                message: crate::proto::Message {
                    provider: "codex".into(),
                    cwd: f._root.path().to_string_lossy().into_owned(),
                    pid: 3002,
                    subscription_id: "p1".into(),
                    codex_home: home.to_string_lossy().into_owned(),
                    ..Default::default()
                },
                spawn_proof: None,
            },
            WrapperConnectionId(1),
            Timestamp::now(),
        )
        .await
        .unwrap()
        .binding;
    let before = f.service.config.snapshot().unwrap();
    let bytes = std::fs::read(f.service.paths.resource(Resource::Config)).unwrap();
    for session in [binding.session.0, i64::MAX] {
        let error = f
            .service
            .refresh_codex("codex", "p2", session, &TaskCancellation::default())
            .await
            .err()
            .unwrap();
        assert_eq!((error.status, error.code), (409, "session_profile_changed"));
    }
    assert_eq!(f.cli.usage_calls.load(Ordering::SeqCst), 0);
    assert_eq!(f.cli.calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        f.service.config.snapshot().unwrap().revision,
        before.revision
    );
    assert_eq!(
        std::fs::read(f.service.paths.resource(Resource::Config)).unwrap(),
        bytes
    );

    // A valid binding reaches the fake CLI. A later rejected binding must not
    // inherit that successful admission, or leave a refresh claim behind.
    let error = f
        .service
        .refresh_codex(
            "codex",
            "p1",
            binding.session.0,
            &TaskCancellation::default(),
        )
        .await
        .err()
        .unwrap();
    assert_ne!(error.code, "session_profile_changed");
    assert_eq!(f.cli.usage_calls.load(Ordering::SeqCst), 1);
    let error = f
        .service
        .refresh_codex(
            "codex",
            "p1",
            binding.session.0,
            &TaskCancellation::default(),
        )
        .await
        .err()
        .unwrap();
    assert_eq!(error.code, "usage_refresh_failed");
    assert_eq!(f.cli.usage_calls.load(Ordering::SeqCst), 2);
    let mut changed = f.service.config.snapshot().unwrap().config;
    let changed_home = f
        .service
        .paths
        .resource(Resource::Subscriptions)
        .join("codex/other-owned-home");
    std::fs::create_dir_all(&changed_home).unwrap();
    changed.subscriptions.get_mut("codex").unwrap()[0].profile_dir =
        changed_home.to_string_lossy().into_owned();
    let revision = f.service.config.snapshot().unwrap().revision;
    f.service
        .config
        .publish_then_persist_legacy(revision, changed)
        .unwrap();
    let error = f
        .service
        .refresh_codex(
            "codex",
            "p1",
            binding.session.0,
            &TaskCancellation::default(),
        )
        .await
        .err()
        .unwrap();
    assert_eq!((error.status, error.code), (409, "session_profile_changed"));
    assert_eq!(f.cli.usage_calls.load(Ordering::SeqCst), 2);
}

struct NoProbeSpawn;
impl WrappedSessionSpawner for NoProbeSpawn {
    fn spawn_and_wait<'a>(
        &'a self,
        _: WrappedSpawnSpec,
        _: Duration,
        _: &'a HttpWaitCancellation,
    ) -> CoreFuture<'a, SpawnWaitOutcome> {
        panic!("deleting an absent probe must not invoke any spawn")
    }
}
#[tokio::test]
async fn delete_absent_probe_does_not_create_marker_or_start_any_work() {
    let f = fixture_with_spawner(Arc::new(NoProbeSpawn));
    f.service
        .add("claude", "p1", "synthetic")
        .unwrap_or_else(|e| panic!("{}", e.detail));
    let config_path = f.service.paths.resource(Resource::Config);
    let before = std::fs::read(&config_path).unwrap();
    let revision = f.service.config.snapshot().unwrap().revision;
    for id in ["p1", "unregistered"] {
        let error = f
            .service
            .probe(
                "claude",
                id,
                true,
                Timestamp::now(),
                &TaskCancellation::default(),
            )
            .await
            .err()
            .unwrap();
        assert_eq!((error.status, error.code), (404, "not_found"));
    }
    assert_eq!(f.cli.calls.load(Ordering::SeqCst), 0);
    assert_eq!(f.cli.usage_calls.load(Ordering::SeqCst), 0);
    assert!(f.service.core.snapshots().is_empty());
    assert!(!f.service.paths.root().join("usage-probe").exists());
    assert_eq!(f._tasks.snapshot().effects.running, 0);
    assert_eq!(f.service.config.snapshot().unwrap().revision, revision);
    assert_eq!(std::fs::read(config_path).unwrap(), before);
}

#[tokio::test]
async fn usage_get_runs_only_the_recorded_auth_status_effect_and_reuses_its_cache() {
    let f = fixture_with_spawner(Arc::new(NoProbeSpawn));
    f.service
        .add("codex", "p1", "synthetic")
        .unwrap_or_else(|e| panic!("{}", e.detail));
    let path = f.service.paths.resource(Resource::Config);
    let before = std::fs::read(&path).unwrap();
    let revision = f.service.config.snapshot().unwrap().revision;
    let http = crate::hub::subscription_routes::SubscriptionHttp::new(f.service.clone());
    let mut request = crate::hub::http::Request {
        method: "GET".into(),
        path: "/api/subscription-usage".into(),
        ..Default::default()
    };
    for (force, expected) in [(false, 1), (false, 1), (true, 2)] {
        request.query = if force {
            "refresh_auth=1".into()
        } else {
            String::new()
        };
        assert_eq!(
            http.handle_authenticated(&request, Timestamp::now())
                .await
                .unwrap()
                .status,
            200
        );
        f._tasks.drain_effects().await;
        assert_eq!(f.cli.calls.load(Ordering::SeqCst), expected);
        assert_eq!(f.cli.usage_calls.load(Ordering::SeqCst), 0);
    }
    assert_eq!(f.service.config.snapshot().unwrap().revision, revision);
    assert_eq!(std::fs::read(path).unwrap(), before);
    assert!(f.service.core.snapshots().is_empty());
}

#[tokio::test]
async fn usage_get_reads_synthetic_profile_logs_into_memory_without_provider_calls() {
    use std::io::Write;
    let f = fixture_with_spawner(Arc::new(NoProbeSpawn));
    for provider in ["codex", "grok"] {
        f.service
            .add(provider, "p1", "synthetic")
            .unwrap_or_else(|e| panic!("{}", e.detail));
    }
    let at = Timestamp::now();
    for provider in ["codex", "grok"] {
        f.service
            .usage
            .set_auth(provider, "p1", "authenticated", at);
    }
    let config = f.service.config.snapshot().unwrap();
    let config_path = f.service.paths.resource(Resource::Config);
    let config_bytes = std::fs::read(&config_path).unwrap();
    let profile_path = |provider: &str| {
        config::resolve_subscription_profile_dir(
            &f.service.paths,
            provider,
            &config.config.subscriptions[provider][0],
            Some(&f.service.home),
        )
        .unwrap()
    };
    let codex_log = profile_path("codex")
        .join("sessions")
        .join("rollout-synthetic.jsonl");
    let grok_log = profile_path("grok").join("logs").join("unified.jsonl");
    let http = crate::hub::subscription_routes::SubscriptionHttp::new(f.service.clone());
    let request = crate::hub::http::Request {
        method: "GET".into(),
        path: "/api/subscription-usage".into(),
        ..Default::default()
    };
    let row = |value: &Value, provider: &str| {
        value["providers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|section| section["provider"] == provider)
            .unwrap()["profiles"][0]
            .clone()
    };
    let first = http.handle_authenticated(&request, at).await.unwrap();
    assert_eq!(first.status, 200);
    let first: Value = serde_json::from_slice(&first.body).unwrap();
    assert!(row(&first, "codex").get("codex").is_none());
    assert!(row(&first, "grok").get("grok").is_none());
    std::fs::create_dir_all(codex_log.parent().unwrap()).unwrap();
    std::fs::create_dir_all(grok_log.parent().unwrap()).unwrap();
    let codex_event = |timestamp: &str, used: u8| {
        serde_json::json!({
            "timestamp":timestamp,"payload":{"type":"token_count","rate_limits":{
                "primary":{"used_percent":used,"window_minutes":300},"plan_type":"synthetic"
            }}
        })
        .to_string()
            + "\n"
    };
    let grok_event = |timestamp: &str, used: u8| {
        serde_json::json!({
            "ts":timestamp,"msg":"billing: fetched credits config","ctx":{"config":{
                "creditUsagePercent":used,"currentPeriod":{"type":"weekly"}
            }}
        })
        .to_string()
            + "\n"
    };
    std::fs::write(&codex_log, codex_event("2026-10-01T00:00:00Z", 80)).unwrap();
    std::fs::write(&grok_log, grok_event("2026-10-01T00:00:00Z", 35)).unwrap();
    for (codex_used, grok_used) in [(80, 35), (20, 65)] {
        let expected_codex = std::fs::read(&codex_log).unwrap();
        let expected_grok = std::fs::read(&grok_log).unwrap();
        let response = http.handle_authenticated(&request, at).await.unwrap();
        assert_eq!(response.status, 200);
        let value: Value = serde_json::from_slice(&response.body).unwrap();
        assert_eq!(
            row(&value, "codex")["codex"]["primary"]["used_percent"].as_f64(),
            Some(f64::from(codex_used))
        );
        assert_eq!(
            row(&value, "codex")["codex"]["primary"]["remaining_percent"].as_f64(),
            Some(f64::from(100 - codex_used))
        );
        assert_eq!(
            row(&value, "grok")["grok"]["used_percent"].as_f64(),
            Some(f64::from(grok_used))
        );
        assert_eq!(
            row(&value, "grok")["grok"]["remaining_percent"].as_f64(),
            Some(f64::from(100 - grok_used))
        );
        assert_eq!(row(&value, "grok")["grok"]["period_type"], "weekly");
        assert_eq!(std::fs::read(&codex_log).unwrap(), expected_codex);
        assert_eq!(std::fs::read(&grok_log).unwrap(), expected_grok);
        if codex_used == 80 {
            std::fs::OpenOptions::new()
                .append(true)
                .open(&codex_log)
                .unwrap()
                .write_all(codex_event("2026-10-01T00:00:01Z", 20).as_bytes())
                .unwrap();
            std::fs::OpenOptions::new()
                .append(true)
                .open(&grok_log)
                .unwrap()
                .write_all(grok_event("2026-10-01T00:00:01Z", 65).as_bytes())
                .unwrap();
        }
    }
    // Remove only these synthetic log files, then observe the owner's retained
    // memory values through GET; no provider refresh can refill them.
    std::fs::remove_file(&codex_log).unwrap();
    std::fs::remove_file(&grok_log).unwrap();
    let cached = http.handle_authenticated(&request, at).await.unwrap();
    let cached: Value = serde_json::from_slice(&cached.body).unwrap();
    assert_eq!(
        row(&cached, "codex")["codex"]["primary"]["used_percent"].as_f64(),
        Some(20.0)
    );
    assert_eq!(
        row(&cached, "grok")["grok"]["used_percent"].as_f64(),
        Some(65.0)
    );
    assert_eq!(f.cli.calls.load(Ordering::SeqCst), 0);
    assert_eq!(f.cli.usage_calls.load(Ordering::SeqCst), 0);
    assert_eq!(f._tasks.snapshot().effects.running, 0);
    assert_eq!(f._tasks.snapshot().effects.completed, 0);
    assert_eq!(
        f.service.config.snapshot().unwrap().revision,
        config.revision
    );
    assert_eq!(std::fs::read(config_path).unwrap(), config_bytes);
    assert!(f.service.core.snapshots().is_empty());
}

type MakeOutcome = fn() -> SpawnWaitOutcome;
struct LoginOutcome(MakeOutcome);
impl WrappedSessionSpawner for LoginOutcome {
    fn spawn_and_wait<'a>(
        &'a self,
        spec: WrappedSpawnSpec,
        wait: Duration,
        _: &'a HttpWaitCancellation,
    ) -> CoreFuture<'a, SpawnWaitOutcome> {
        let outcome = (self.0)();
        Box::pin(async move {
            assert!(spec.subscription_login);
            assert_eq!(wait, Duration::from_secs(20));
            outcome
        })
    }
}

#[tokio::test]
async fn login_spawn_error_names_the_way_the_launch_failed() {
    let cases: [(MakeOutcome, &str); 5] = [
        (
            || SpawnWaitOutcome::Failed("  synthetic startup failure \n".into()),
            "launch failed: synthetic startup failure",
        ),
        (
            || SpawnWaitOutcome::Failed(" ".into()),
            "launch failed (no reason reported)",
        ),
        (
            || SpawnWaitOutcome::TimedOut,
            "wrapper did not register within 20 seconds",
        ),
        (
            || SpawnWaitOutcome::WaiterCancelled,
            "request was cancelled",
        ),
        (|| SpawnWaitOutcome::HubStopped, "Hub is shutting down"),
    ];
    for (outcome, reason) in cases {
        let f = fixture_with_spawner(Arc::new(LoginOutcome(outcome)));
        f.service
            .add("claude", "p1", "synthetic")
            .unwrap_or_else(|e| panic!("{}", e.detail));
        let error = f
            .service
            .login("claude", "p1", &TaskCancellation::default())
            .await
            .err()
            .unwrap();
        assert_eq!(error.status, 500);
        assert_eq!(error.code, "spawn_error");
        assert_eq!(error.detail, format!("login session spawn error: {reason}"));
    }
}

/// Records where each sign-in started and how many entries that folder held
/// at that moment, then reports a failed start.
#[derive(Default)]
struct RecordCwd(std::sync::Mutex<Vec<(PathBuf, usize)>>);
impl WrappedSessionSpawner for RecordCwd {
    fn spawn_and_wait<'a>(
        &'a self,
        spec: WrappedSpawnSpec,
        _: Duration,
        _: &'a HttpWaitCancellation,
    ) -> CoreFuture<'a, SpawnWaitOutcome> {
        Box::pin(async move {
            assert!(spec.subscription_login);
            let entries = std::fs::read_dir(&spec.cwd)
                .map(|entries| entries.count())
                .unwrap_or(usize::MAX);
            self.0.lock().unwrap().push((spec.cwd.clone(), entries));
            SpawnWaitOutcome::Failed("synthetic startup failure".into())
        })
    }
}
/// A registry with one AI CLI the person added, whose definition names the
/// variable for its config folder (so it has subscription profiles).
fn added_cli_registry(id: &str, human_only: bool) -> crate::profile::declared::TestRegistryGuard {
    use crate::proto::provider::{Definition, LaunchDefinition, Layers};
    crate::profile::declared::install_test_registry(crate::profile::registry::Registry::build(
        Layers {
            embedded: Some(crate::profile::registry::embedded_definitions().unwrap()),
            user: Some(vec![Definition {
                schema_version: 1,
                id: id.into(),
                display_name: "Synthetic".into(),
                human_only,
                launch: Some(LaunchDefinition {
                    executable: format!("{id}-bin"),
                    config_dir_env: "SYNTHETIC_ADDED_HOME".into(),
                    ..Default::default()
                }),
                ..Default::default()
            }]),
            ..Default::default()
        },
        &crate::profile::registry::default_adapters(),
    ))
}

/// Audit 2026-12-18 M7: an AI CLI the person added starts as is for its
/// sign-in, so it works in a fresh, empty folder outside the Hub's own, which
/// goes when the sign-in is over. A built-in keeps the Hub's private login
/// folder for its own login command.
#[tokio::test]
async fn audit_m7_an_added_ai_clis_sign_in_runs_in_a_fresh_folder_outside_the_hub() {
    let _registry = added_cli_registry("synthetic-added", false);
    let record = Arc::new(RecordCwd::default());
    let f = fixture_with_spawner(record.clone());
    for provider in ["synthetic-added", "claude"] {
        f.service
            .add(provider, "p1", "synthetic")
            .unwrap_or_else(|e| panic!("{provider}: {}", e.detail));
        let error = f
            .service
            .login(provider, "p1", &TaskCancellation::default())
            .await
            .err()
            .unwrap();
        assert_eq!(error.code, "spawn_error", "{provider}: {}", error.detail);
    }
    let seen = record.0.lock().unwrap().clone();
    assert_eq!(seen.len(), 2);
    let (added, entries) = &seen[0];
    assert!(added.is_absolute());
    assert!(!added.starts_with(f.service.paths.root()), "{added:?}");
    assert_eq!(*entries, 0);
    // The sign-in did not start: its folder is gone already.
    assert!(!added.exists());
    let (builtin, _) = &seen[1];
    assert_eq!(*builtin, f.service.paths.root().join("subscription-login"));
}

/// Audit 2026-12-18 M2 (not reproduced): a terminal AI CLI declared
/// `human_only` that names a config folder variable has subscription
/// profiles, but its sign-in is refused before anything starts, whoever asks:
/// the Hub's start that waits for registration serves automated paths only
/// and refuses every provider only a person drives (`automation_refusal`).
#[tokio::test]
async fn audit_m2_a_human_only_ai_cli_is_not_started_for_a_sign_in() {
    let _registry = added_cli_registry("synthetic-person", true);
    let record = Arc::new(RecordCwd::default());
    let f = fixture_with_spawner(record.clone());
    f.service
        .add("synthetic-person", "p1", "synthetic")
        .unwrap_or_else(|e| panic!("{}", e.detail));
    let error = f
        .service
        .login("synthetic-person", "p1", &TaskCancellation::default())
        .await
        .err()
        .unwrap();
    assert_eq!(error.code, "spawn_error");
    assert!(
        error.detail.contains(crate::profile::declared::HUMAN_ONLY),
        "{}",
        error.detail
    );
    assert!(record.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn capabilities_reports_profile_matrix_without_leaking_secrets() {
    let f = fixture();
    let home = f.service.home.join(".claude");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("settings.json"), r#"{"theme":"dark"}"#).unwrap();
    let list = f
        .service
        .add("claude", "work", "Work")
        .unwrap_or_else(|e| panic!("{}", e.detail));
    let folder = PathBuf::from(
        list["providers"][0]["profiles"][0]["profile_dir"]
            .as_str()
            .unwrap(),
    );
    let claude_state = folder.join(".claude.json"); // doxguard: allow claude.json
    std::fs::write(
        &claude_state,
        r#"{"claudeInChromeDefaultEnabled":true,"oauthAccount":"SYNTHETIC_SECRET","mcpServers":{"s1":{"env":{"K":"SYNTHETIC_ENV"}}}}"#,
    )
    .unwrap();
    let payload = f
        .service
        .capabilities()
        .unwrap_or_else(|e| panic!("{}", e.detail));
    let providers = payload["providers"].as_array().unwrap();
    let claude = providers
        .iter()
        .find(|p| p["provider"] == "claude")
        .unwrap();
    let row = &claude["profiles"][0];
    assert_eq!(row["id"], "work");
    assert_eq!(row["exists"], true);
    assert_eq!(row["browser"]["status"], "partial");
    assert_eq!(row["mcp"]["supported"], true);
    assert_eq!(row["mcp"]["count"], 1);
    let raw = payload.to_string();
    assert!(!raw.contains("SYNTHETIC_SECRET"));
    assert!(!raw.contains("SYNTHETIC_ENV"));
}
