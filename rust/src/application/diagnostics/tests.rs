use super::*;
use crate::{
    application::subscriptions::cli::Status,
    config::{Config, SubscriptionProfile},
    proto::core::*,
    terminal::{
        events::CoreEventBus,
        journal::{JournalOptions, SessionJournal},
        session::{EngineOptions, SessionEngine},
    },
};
use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering},
};
struct Transport;
impl WrapperTransport for Transport {
    fn send<'a>(
        &'a self,
        _: SessionBinding,
        _: crate::proto::Message,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async { Ok(()) })
    }
}
struct Effects;
impl CoreEffectSink for Effects {
    fn apply<'a>(&'a self, _: CoreEffects) -> CoreFuture<'a, Result<(), CoreEffectFailure>> {
        Box::pin(async { Ok(()) })
    }
}
struct Spawn;
impl WrappedSessionSpawner for Spawn {
    fn spawn_and_wait<'a>(
        &'a self,
        _: WrappedSpawnSpec,
        _: Duration,
        _: &'a HttpWaitCancellation,
    ) -> CoreFuture<'a, SpawnWaitOutcome> {
        Box::pin(async { panic!("diagnostic fixture must never spawn a provider") })
    }
}
pub(super) struct FakeIo {
    pub calls: Mutex<Vec<(String, Vec<String>, Duration)>>,
    pub statuses: AtomicUsize,
}
impl DiagnosticIo for FakeIo {
    fn look_path(&self, name: &str) -> io::Result<String> {
        if name == "codex" {
            Ok("synthetic-codex".into())
        } else if let Some(rest) = name.strip_prefix("synthetic-") {
            // A registered provider of a test (never executed: `command` only records).
            Ok(format!("resolved-{rest}"))
        } else {
            Err(io::Error::new(io::ErrorKind::NotFound, "synthetic absent"))
        }
    }
    fn command<'a>(
        &'a self,
        exe: &'a str,
        args: Vec<String>,
        _: &'a Path,
        timeout: Duration,
        cancel: &'a Cancellation,
    ) -> CoreFuture<'a, io::Result<ProbeOutput>> {
        Box::pin(async move {
            self.calls.lock().unwrap().push((exe.into(), args, timeout));
            if cancel.is_cancelled() {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
            }
            Ok(ProbeOutput {
                bytes: b"synthetic v1\nsecret-not-first-line".to_vec(),
                success: true,
            })
        })
    }
    // As before the Git entry: the fixture has no Git on its PATH.
    fn git<'a>(
        &'a self,
        _: &'a Path,
        _: Vec<String>,
        _: Duration,
        _: &'a Cancellation,
    ) -> CoreFuture<'a, io::Result<ProbeOutput>> {
        Box::pin(async { Err(io::Error::new(io::ErrorKind::NotFound, "synthetic absent")) })
    }
    fn http_status<'a>(
        &'a self,
        _: &'a str,
        timeout: Duration,
        _: &'a Cancellation,
    ) -> CoreFuture<'a, io::Result<u16>> {
        Box::pin(async move {
            assert_eq!(timeout, Duration::from_secs(2));
            Ok(200)
        })
    }
    // Only this test process counts as a live Hub.
    fn pid_alive(&self, pid: u32) -> bool {
        pid == std::process::id()
    }
}
impl SubscriptionCli for FakeIo {
    fn status<'a>(
        &'a self,
        _: &'a str,
        _: &'a Path,
        timeout: Duration,
        _: &'a TaskCancellation,
    ) -> CoreFuture<'a, io::Result<Status>> {
        Box::pin(async move {
            assert_eq!(timeout, Duration::from_secs(5));
            self.statuses.fetch_add(1, Ordering::SeqCst);
            Ok(Status {
                logged_in: true,
                ..Default::default()
            })
        })
    }
}
pub(super) struct Fixture {
    pub paths: RuntimePaths,
    pub config: Arc<ConfigStore>,
    pub core: Arc<SessionEngine>,
    pub doctor: Arc<Diagnostics>,
    pub io: Arc<FakeIo>,
    // Last: fields drop in this order, and on Windows the folder cannot be
    // removed while a field above still holds a file inside it.
    pub _temp: tempfile::TempDir,
}
pub(super) fn fixture() -> Fixture {
    let t = tempfile::tempdir().unwrap();
    let run = t.path().join("runtime");
    let old = t.path().join("installed");
    std::fs::create_dir_all(&run).unwrap();
    std::fs::create_dir_all(&old).unwrap();
    let paths = RuntimePaths::trial(&run, 49614, &old).unwrap();
    let home = run.join("home");
    std::fs::create_dir(&home).unwrap();
    let mut cfg = Config::defaults(&paths);
    cfg.token = "synthetic-private-token".into();
    cfg.ollama.base_url = "http://192.0.2.42:11434".into();
    cfg.subscriptions.insert(
        "codex".into(),
        vec![SubscriptionProfile {
            id: "disabled".into(),
            enabled: Some(false),
            ..Default::default()
        }],
    );
    let config = Arc::new(ConfigStore::new(paths.clone(), cfg).unwrap());
    let io = Arc::new(FakeIo {
        calls: Mutex::new(vec![]),
        statuses: AtomicUsize::new(0),
    });
    let doctor = Diagnostics::new(DiagnosticsDependencies {
        config: config.clone(),
        paths: paths.clone(),
        cwd: run,
        home,
        environment: vec![],
        platform: "windows".into(),
        io: io.clone(),
        subscription_cli: io.clone(),
    });
    let core = Arc::new(SessionEngine::new(
        EngineOptions::default(),
        Arc::new(SessionJournal::new(
            paths.clone(),
            None,
            JournalOptions::default(),
        )),
        Arc::new(Transport),
        Arc::new(Effects),
        Arc::new(Spawn),
        CoreEventBus::new(32).unwrap(),
    ));
    Fixture {
        _temp: t,
        paths,
        config,
        core,
        doctor,
        io,
    }
}
#[tokio::test]
async fn real_checks_have_source_order_bounded_probes_and_disabled_profile_never_auth_probes() {
    let f = fixture();
    let result = f.doctor.run(&Cancellation::default()).await.unwrap();
    let names = result
        .checks
        .iter()
        .map(|c| c.name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        &names[..9],
        &[
            "provider",
            "port",
            "token",
            "ACL",
            "Ollama",
            "Tailscale",
            "log",
            "session log",
            "handoff"
        ]
    );
    let wire = serde_json::to_value(&result).unwrap();
    assert!(wire.get("Checks").is_some());
    assert!(wire.get("checks").is_none());
    assert!(result.checks[0].message.contains("codex (synthetic v1)"));
    assert!(!result.checks[0].message.contains("secret-not-first-line"));
    assert_eq!(f.io.calls.lock().unwrap()[0].2, Duration::from_secs(3));
    assert_eq!(f.io.statuses.load(Ordering::SeqCst), 0);
    assert_eq!(result.checks.last().unwrap().level, "OK");
    assert!(result.checks.last().unwrap().message.contains("無効化"));
    assert!(
        !serde_json::to_string(&result)
            .unwrap()
            .contains("synthetic-private-token")
    );
}
#[test]
fn approval_rules_check_names_live_targets_without_the_rules_only_while_the_hub_runs() {
    let f = fixture();
    let root = f.paths.root().to_path_buf();
    let mut cfg = f.config.snapshot().unwrap().config;
    cfg.approval.enabled = true;
    let delivered = root.join("delivered").join("AGENTS.md");
    let claude = root.join("profile").join("CLAUDE.md");
    let missed = root.join("missed").join("AGENTS.md");
    let import =
        crate::wrapper::approval_injection::inject_rules_content("claude", b"custom\n", b"")
            .unwrap();
    for (path, body) in [
        (
            &delivered,
            &b"custom\n<!-- many-ai-cli:approval-rules -->\nrules\n<!-- /many-ai-cli:approval-rules -->\n"[..],
        ),
        (&claude, &import[..]),
        (&missed, &b"custom\n"[..]),
    ] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }
    let target =
        |path: &Path, mode: &str| serde_json::json!({"path": path, "providers": [], "mode": mode});
    std::fs::write(
        root.join("approval-rule-targets.json"),
        serde_json::to_vec(&serde_json::json!({"version": 1, "targets": [
            target(&delivered, "shared_block"),
            target(&claude, "claude_import"),
            target(&missed, "shared_block"),
        ]}))
        .unwrap(),
    )
    .unwrap();
    // No Hub runtime record: leftovers wait for the next start's recovery.
    assert!(supplemental::approval_instructions(&f.doctor, &cfg).is_empty());
    std::fs::write(
        root.join("hub-runtime.json"),
        serde_json::to_vec(
            &serde_json::json!({"version": 1, "pid": std::process::id(), "port": 49614}),
        )
        .unwrap(),
    )
    .unwrap();
    let checks = supplemental::approval_instructions(&f.doctor, &cfg);
    assert_eq!(checks.len(), 1);
    assert_eq!(checks[0].level, "WARN");
    assert!(checks[0].message.contains("3 件中 1 件"));
    assert!(
        checks[0]
            .message
            .contains(&missed.to_string_lossy().into_owned())
    );
    assert!(
        !checks[0]
            .message
            .contains(&delivered.to_string_lossy().into_owned())
    );
    assert!(
        !checks[0]
            .message
            .contains(&claude.to_string_lossy().into_owned())
    );
    std::fs::write(
        &missed,
        "custom\n<!-- any-ai-cli:approval-rules -->\nold\n<!-- /any-ai-cli:approval-rules -->\n",
    )
    .unwrap();
    let checks = supplemental::approval_instructions(&f.doctor, &cfg);
    assert_eq!(checks[0].level, "OK");
    cfg.approval.enabled = false;
    assert!(supplemental::approval_instructions(&f.doctor, &cfg).is_empty());
}
/// Only a person starts a provider that only a person drives: the doctor
/// reports a `human_only` terminal provider and an ACP one as found on PATH,
/// without running either for its version. An ordinary registered provider is
/// still run with `--version`.
#[tokio::test]
async fn a_person_only_provider_is_found_on_path_but_never_run() {
    use crate::proto::provider::{Definition, LaunchDefinition, Layers};
    let definition = |id: &str| Definition {
        schema_version: 1,
        id: id.into(),
        display_name: id.into(),
        launch: Some(LaunchDefinition {
            executable: format!("{id}-bin"),
            ..Default::default()
        }),
        ..Default::default()
    };
    let person = Definition {
        human_only: true,
        ..definition("synthetic-person")
    };
    let acp = Definition {
        connection: "acp".into(),
        ..definition("synthetic-acp")
    };
    let _guard =
        crate::profile::declared::install_test_registry(crate::profile::registry::Registry::build(
            Layers {
                embedded: Some(crate::profile::registry::embedded_definitions().unwrap()),
                user: Some(vec![person, acp, definition("synthetic-plain")]),
                ..Default::default()
            },
            &crate::profile::registry::default_adapters(),
        ));
    let f = fixture();
    let check = f.doctor.providers(&Cancellation::default()).await;
    assert_eq!(check.level, "OK");
    for found in [
        "synthetic-person",
        "synthetic-acp",
        "synthetic-plain (synthetic v1)",
    ] {
        assert!(check.message.contains(found), "{found}: {}", check.message);
    }
    let run: Vec<String> =
        f.io.calls
            .lock()
            .unwrap()
            .iter()
            .map(|(exe, _, _)| exe.clone())
            .collect();
    assert!(run.contains(&"resolved-plain-bin".to_owned()), "{run:?}");
    assert!(
        !run.iter()
            .any(|exe| exe == "resolved-person-bin" || exe == "resolved-acp-bin"),
        "{run:?}"
    );
}
#[tokio::test]
async fn cancellation_propagates_without_launching_new_work() {
    let f = fixture();
    let cancel = Cancellation::default();
    cancel.cancel();
    assert_eq!(
        f.doctor.run(&cancel).await.unwrap_err(),
        SessionError::Cancelled
    );
    assert_eq!(f.io.statuses.load(Ordering::SeqCst), 0);
}
#[test]
fn privacy_scrubs_named_secrets_private_paths_ips_but_keeps_loopback_and_public_contact() {
    let private_ip = std::net::Ipv4Addr::new(10, 2, 3, 4).to_string();
    let private_path = ["D:", "dev", "github", "private", "repo"].join("\\");
    let public_email = ["ishizakahiroshi.dev", "gmail.com"].join("@");
    let input = format!(
        "auth_cookie_secret=hidden remote_pin_hash=hashval vapid_private_key=keyval Bearer bearerval https://user:pass@example.com ?token=queryval {private_path} {private_ip} 127.0.0.1 ishiz.private.example private@example.com {public_email}"
    );
    let output = report::redact(&input);
    for secret in [
        "hidden",
        "hashval",
        "keyval",
        "bearerval",
        "pass@",
        "queryval",
        "D:\\dev",
        private_ip.as_str(),
        "ishiz.private.example",
        "private@example.com",
    ] {
        assert!(!output.contains(secret), "escaped {secret}");
    }
    assert!(output.contains("127.0.0.1"));
    assert!(output.contains(&public_email));
    assert_eq!(report::redact(&output), output);
}
#[test]
fn report_collect_is_allowlisted_and_urls_have_fixed_destination_and_byte_limit() {
    let t = tempfile::tempdir().unwrap();
    let cfg = Config::default();
    let env = report::collect(
        &cfg,
        report::EnvironmentInput {
            version: "v1",
            platform: "windows",
            arch: "amd64",
            runtime_version: "rustc 1.90.0",
            provider: "custom-secret-provider",
            model: "",
            user_agent: "agent",
        },
    );
    assert!(env.provider.is_empty());
    assert_eq!(env.allowed.len(), 1);
    let body = report::render_markdown(
        "ja",
        "token=secret",
        "",
        &report::render_environment(&env, "ja"),
    );
    assert!(!body.contains("token=secret"));
    assert!(body.contains("再現手順"));
    let url = report::issue_url("token=secret", &body).unwrap();
    assert!(url.starts_with("https://github.com/ishizakahiroshi/many-ai-cli/issues/new?body="));
    assert!(report::issue_url("test", &"long".repeat(3000)).is_none());
    assert!(!t.path().join("unused").exists());
}
#[tokio::test]
async fn native_trial_refuses_actual_host_command_and_network_before_effect() {
    let f = fixture();
    let native = NativeDiagnosticIo {
        paths: f.paths.clone(),
        cwd: f.paths.root().into(),
        environment: vec![],
    };
    let command = native
        .command(
            "C:/outside-installed/provider.exe",
            vec!["--version".into()],
            f.paths.root(),
            Duration::from_secs(3),
            &Cancellation::default(),
        )
        .await;
    assert_eq!(command.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(
        native
            .http_status(
                "http://127.0.0.1:11434/api/tags",
                Duration::from_secs(2),
                &Cancellation::default()
            )
            .await
            .unwrap_err()
            .kind(),
        io::ErrorKind::PermissionDenied
    );
}

struct NoGist;
impl bug_report::BugReportIo for NoGist {
    fn look_path(&self, _: &str) -> io::Result<String> {
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            "synthetic gh absent",
        ))
    }
    fn create_secret_gist<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: &'a Cancellation,
    ) -> CoreFuture<'a, io::Result<String>> {
        Box::pin(async { panic!("default HTTP preview must not publish") })
    }
}
#[tokio::test]
async fn authenticated_diagnostic_routes_keep_method_and_json_guards_before_actor_work() {
    use crate::hub::{diagnostic_routes::DiagnosticHttp, http::Request};
    let f = fixture();
    let reports = bug_report::BugReport::new(bug_report::BugReportDependencies {
        config: f.config.clone(),
        paths: f.paths.clone(),
        core: f.core.clone(),
        version: "fixture".into(),
        platform: "windows".into(),
        arch: "amd64".into(),
        runtime_version: "rustc 1.90.0".into(),
        io: Arc::new(NoGist),
    });
    let routes = DiagnosticHttp::new(f.doctor.clone(), reports);
    let cancellation = Cancellation::default();
    let rejected = routes
        .handle_authenticated(
            &Request {
                method: "POST".into(),
                path: "/api/doctor".into(),
                body: b"invalid JSON".to_vec(),
                ..Default::default()
            },
            &cancellation,
        )
        .await
        .unwrap();
    assert_eq!(rejected.status, 405);
    assert!(f.io.calls.lock().unwrap().is_empty());
    let malformed = routes
        .handle_authenticated(
            &Request {
                method: "POST".into(),
                path: "/api/bug-report/preview".into(),
                body: br#"{"include_recent_log_lines":"200"}"#.to_vec(),
                ..Default::default()
            },
            &cancellation,
        )
        .await
        .unwrap();
    assert_eq!(malformed.status, 400);
    let preview = routes
        .handle_authenticated(
            &Request {
                method: "POST".into(),
                path: "/api/bug-report/preview".into(),
                body: b"{} trailing ignored".to_vec(),
                ..Default::default()
            },
            &cancellation,
        )
        .await
        .unwrap();
    assert_eq!(preview.status, 200);
    assert!(!f.paths.root().join("reports").exists());
    assert!(f.io.calls.lock().unwrap().is_empty());
    let unknown = routes
        .handle_authenticated(
            &Request {
                method: "GET".into(),
                path: "/api/not-doctor".into(),
                ..Default::default()
            },
            &cancellation,
        )
        .await;
    assert!(unknown.is_none());
}
#[test]
fn audit_u52_log_size_counts_files_in_subdirectories_without_following_links() {
    let f = fixture();
    let cfg = f.config.snapshot().unwrap().config;
    let logs = f
        .paths
        .clone()
        .with_log_dir(Path::new(&cfg.hub.log_dir))
        .unwrap()
        .resource(crate::config::Resource::Logs);
    for (dir, file) in [("", "hub.log"), ("sessions", "a.log"), ("spawn", "b.log")] {
        // Not `logs.join(".")`: on Linux create_dir_all of `missing/.` fails,
        // because the `.` is dropped when it looks for the parent.
        let dir = if dir.is_empty() {
            logs.clone()
        } else {
            logs.join(dir)
        };
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(file), b"0123456789").unwrap();
    }
    #[cfg(unix)]
    {
        // A link to a directory outside the logs is neither followed nor counted.
        let outside = f._temp.path().join("outside");
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("big.log"), vec![b'x'; 4096]).unwrap();
        std::os::unix::fs::symlink(&outside, logs.join("linked")).unwrap();
        std::os::unix::fs::symlink(outside.join("big.log"), logs.join("linked.log")).unwrap();
    }
    let check = local::logs(&f.doctor, &cfg);
    assert_eq!(check.level, "OK", "{}", check.message);
    assert!(check.message.contains("3 files"), "{}", check.message);
}
#[tokio::test]
async fn retired_whisper_folder_is_reported_with_size_and_absent_folder_reports_nothing() {
    let f = fixture();
    assert!(local::whisper_leftover(&f.doctor).is_empty());
    let whisper = f.paths.root().join("whisper");
    for (dir, file) in [("bin", "whisper-server"), ("models", "ggml-base.bin")] {
        std::fs::create_dir_all(whisper.join(dir)).unwrap();
        std::fs::write(whisper.join(dir).join(file), b"0123456789").unwrap();
    }
    #[cfg(unix)]
    {
        // A link out of the folder is neither followed nor counted.
        let outside = f._temp.path().join("outside");
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("big.bin"), vec![b'x'; 4096]).unwrap();
        std::os::unix::fs::symlink(&outside, whisper.join("linked")).unwrap();
    }
    let checks = local::whisper_leftover(&f.doctor);
    assert_eq!(checks.len(), 1, "{checks:?}");
    assert_eq!(checks[0].name, "residue");
    assert_eq!(checks[0].level, "WARN");
    assert!(
        checks[0].message.contains("廃止した Whisper の残り"),
        "{}",
        checks[0].message
    );
    assert!(
        checks[0].message.contains("2 files"),
        "{}",
        checks[0].message
    );
    assert!(checks[0].fix.contains("削除"), "{}", checks[0].fix);
    // The full doctor run includes it, and deletes nothing.
    let report = f.doctor.run(&Cancellation::default()).await.unwrap();
    assert!(
        report
            .checks
            .iter()
            .any(|c| c.message.contains("廃止した Whisper の残り"))
    );
    assert!(whisper.join("bin/whisper-server").exists());
}
#[tokio::test]
async fn retired_nvidia_key_file_is_reported_without_reading_or_deleting_it() {
    let f = fixture();
    assert!(local::nvidia_key_leftover(&f.doctor).is_empty());
    let secrets = f.paths.root().join("secrets");
    std::fs::create_dir_all(&secrets).unwrap();
    let key = secrets.join("nvidia_api_key");
    std::fs::write(&key, b"SYNTHETIC_PLACEHOLDER").unwrap();
    let checks = local::nvidia_key_leftover(&f.doctor);
    assert_eq!(checks.len(), 1, "{checks:?}");
    assert_eq!(checks[0].name, "residue");
    assert_eq!(checks[0].level, "WARN");
    assert!(
        checks[0].message.contains("NVIDIA NIM の API キー"),
        "{}",
        checks[0].message
    );
    assert!(checks[0].fix.contains("削除"), "{}", checks[0].fix);
    // The report never carries the key, and the full run deletes nothing.
    let text = format!("{checks:?}");
    assert!(!text.contains("SYNTHETIC_PLACEHOLDER"), "{text}");
    let report = f.doctor.run(&Cancellation::default()).await.unwrap();
    assert!(
        report
            .checks
            .iter()
            .any(|c| c.message.contains("NVIDIA NIM の API キー"))
    );
    assert!(key.exists());
}

#[cfg(windows)]
#[test]
fn audit_u53_windows_doctor_reads_the_configuration_dacl() {
    let f = fixture();
    let cfg = f.config.snapshot().unwrap().config;
    let file = f.paths.resource(crate::config::Resource::Config);
    if !file.exists() {
        let snapshot = f.config.snapshot().unwrap();
        f.config
            .persist(snapshot.revision, snapshot.config)
            .unwrap();
    }
    assert!(file.exists());
    let check = local::token(&f.doctor, &cfg);
    assert_eq!(check.level, "OK", "{}", check.message);
    // An explicit read grant for the Users group, as icacls /grant leaves it.
    let granted = std::process::Command::new("icacls")
        .arg(&file)
        .arg("/grant")
        .arg("*S-1-5-32-545:(R)")
        .output()
        .unwrap();
    assert!(granted.status.success());
    let check = local::token(&f.doctor, &cfg);
    assert_eq!(check.level, "WARN", "{}", check.message);
    assert!(
        check.message.contains("権限が広すぎます"),
        "{}",
        check.message
    );
}
