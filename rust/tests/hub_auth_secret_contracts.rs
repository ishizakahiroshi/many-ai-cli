//! Audit U1-B1: a wrapper computes its CLI-local proof from config once, when
//! it starts. The Hub therefore creates the auth cookie secret when it starts,
//! so wrappers started after that still reattach once a first PIN is set and
//! the Hub restarts. Isolated trial roots; no provider processes are started.
use many_ai_cli::{
    application::{
        hub_runtime::{RuntimeLedger, local_proof_headers},
        main_program::{HubComposition, MainContext, ServeOptions, ensure_hub},
    },
    config::{Config, ConfigStore, Resource, RuntimePaths},
    hub::pin::cli_local_proof,
    process::{Cancellation, pid_alive},
    proto::core::TerminalSize,
};
use std::{sync::Arc, time::Duration};

async fn context(root: &tempfile::TempDir, config: Option<Config>) -> MainContext {
    let listener = loop {
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        if listener.local_addr().unwrap().port() != 47777 {
            break listener;
        }
    };
    let port = listener.local_addr().unwrap().port();
    let runtime = root.path().join("runtime");
    std::fs::create_dir_all(&runtime).unwrap();
    let paths =
        RuntimePaths::trial(&runtime, port, &root.path().join("installed/.many-ai-cli")).unwrap();
    let mut config = config.unwrap_or_else(|| Config {
        token: "synthetic-token".into(),
        ..Default::default()
    });
    config.hub.port = i64::from(port);
    config.hub.idle_timeout_min = 0;
    let context = MainContext {
        config: Arc::new(ConfigStore::new(paths.clone(), config).unwrap()),
        paths,
        cwd: runtime.clone(),
        executable: root.path().join("must-not-be-started"),
        application_home: root.path().join("installed"),
        vendor_home: runtime.clone(),
        environment: vec![
            format!("HOME={}", runtime.display()),
            format!("USERPROFILE={}", runtime.display()),
            "PATH=".into(),
        ],
        shell: String::new(),
        terminal_size: TerminalSize { cols: 80, rows: 24 },
    };
    drop(listener);
    context
}

fn saved(paths: &RuntimePaths) -> Config {
    Config::from_yaml(
        &std::fs::read_to_string(paths.resource(Resource::Config)).unwrap(),
        paths,
    )
    .unwrap()
}

#[tokio::test]
async fn hub_start_saves_a_missing_secret_so_later_wrappers_carry_a_local_proof() {
    let root = tempfile::tempdir().unwrap();
    let context = context(&root, None).await;
    let paths = context.paths.clone();
    let store = context.config.clone();
    assert!(cli_local_proof(&store.snapshot().unwrap().config).is_none());
    let hub = HubComposition::new(context, ServeOptions::default())
        .await
        .unwrap();
    let secret = store.snapshot().unwrap().config.auth_cookie_secret;
    assert_eq!(secret.len(), 64);
    assert!(secret.bytes().all(|b| b.is_ascii_hexdigit()));
    // A wrapper started now reads this file and gets a proof.
    let on_disk = saved(&paths);
    assert_eq!(on_disk.auth_cookie_secret, secret);
    assert!(cli_local_proof(&on_disk).is_some());
    assert_eq!(
        hub.dependencies
            .config
            .snapshot()
            .unwrap()
            .config
            .auth_cookie_secret,
        secret
    );
}

#[tokio::test]
async fn hub_start_keeps_an_existing_secret_and_does_not_rewrite_the_file() {
    let root = tempfile::tempdir().unwrap();
    let config = Config {
        token: "synthetic-token".into(),
        auth_cookie_secret: "synthetic-existing-secret".into(),
        ..Default::default()
    };
    let context = context(&root, Some(config)).await;
    let paths = context.paths.clone();
    let store = context.config.clone();
    let _hub = HubComposition::new(context, ServeOptions::default())
        .await
        .unwrap();
    assert_eq!(
        store.snapshot().unwrap().config.auth_cookie_secret,
        "synthetic-existing-secret"
    );
    assert!(!paths.resource(Resource::Config).exists());
}

/// Stops the Hub process a test started, whatever the test's outcome.
struct StartedHub(RuntimePaths);
impl StartedHub {
    fn pid(&self) -> Option<i64> {
        RuntimeLedger::open(&self.0)
            .ok()?
            .read()
            .ok()
            .flatten()
            .map(|runtime| runtime.pid)
    }
}
impl Drop for StartedHub {
    fn drop(&mut self) {
        let Some(pid) = self.pid().filter(|pid| pid_alive(*pid)) else {
            return;
        };
        let _ = if cfg!(windows) {
            std::process::Command::new("taskkill")
                .args(["/F", "/T", "/PID", &pid.to_string()])
                .output()
        } else {
            std::process::Command::new("kill")
                .args(["-9", &pid.to_string()])
                .output()
        };
    }
}

#[tokio::test]
async fn a_wrapper_that_starts_the_hub_reads_the_secret_the_hub_saved() {
    // Audit U1-B1, the path a first-time user takes: the wrapper loads config
    // (no secret yet), finds no Hub and starts one, and that Hub saves the
    // secret. The wrapper's proof must come from what the Hub saved, not from
    // the config it loaded before the Hub existed.
    let root = tempfile::tempdir().unwrap();
    let mut context = context(&root, None).await;
    let paths = context.paths.clone();
    let port = paths.port();
    let mut on_disk = context.config.snapshot().unwrap().config;
    on_disk.hub.idle_timeout_min = 0;
    std::fs::write(
        paths.resource(Resource::Config),
        on_disk.to_private_yaml().unwrap(),
    )
    .unwrap();
    context.config = Arc::new(
        ConfigStore::load_or_create(paths.clone(), || {
            panic!("the saved config already has a token")
        })
        .unwrap(),
    );
    assert!(cli_local_proof(&context.config.snapshot().unwrap().config).is_none());
    context.executable = env!("CARGO_BIN_EXE_many-ai-cli").into();
    let scratch = root.path().join("scratch");
    std::fs::create_dir_all(&scratch).unwrap();
    context.environment = std::env::vars()
        .filter(|(key, _)| {
            let key = key.to_ascii_uppercase();
            !key.starts_with("MANY_AI_CLI")
                && !matches!(
                    key.as_str(),
                    "HOME" | "USERPROFILE" | "APPDATA" | "LOCALAPPDATA" | "XDG_CONFIG_HOME"
                )
        })
        .map(|(key, value)| format!("{key}={value}"))
        .chain(
            ["APPDATA", "LOCALAPPDATA", "XDG_CONFIG_HOME"]
                .iter()
                .map(|key| format!("{key}={}", scratch.display())),
        )
        .collect();
    let started = StartedHub(paths.clone());
    ensure_hub(&mut context, &Cancellation::default())
        .await
        .unwrap();
    assert!(started.pid().is_some_and(pid_alive));

    let saved_secret = saved(&paths).auth_cookie_secret;
    assert_eq!(saved_secret.len(), 64);
    let config = context.config.snapshot().unwrap().config;
    // Compared without printing either value.
    assert!(
        config.auth_cookie_secret == saved_secret,
        "the wrapper kept the config it loaded before the Hub saved its secret"
    );
    assert!(cli_local_proof(&config).is_some());
    assert_eq!(config.hub.port, i64::from(port));

    // Stop it the way the CLI does, then make sure it is gone.
    let mut url = url::Url::parse(&format!("http://127.0.0.1:{port}/api/shutdown")).unwrap();
    url.query_pairs_mut().append_pair("token", &config.token);
    let _ = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(2))
        .build()
        .unwrap()
        .post(url)
        .headers(local_proof_headers(cli_local_proof(&config).as_deref()))
        .send()
        .await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    while started.pid().is_some_and(pid_alive) && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    drop(started);
}
