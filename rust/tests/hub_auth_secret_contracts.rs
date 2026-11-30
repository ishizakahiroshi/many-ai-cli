//! Audit U1-B1: a wrapper computes its CLI-local proof from config once, when
//! it starts. The Hub therefore creates the auth cookie secret when it starts,
//! so wrappers started after that still reattach once a first PIN is set and
//! the Hub restarts. Isolated trial roots; no provider processes are started.
use many_ai_cli::{
    application::main_program::{HubComposition, MainContext, ServeOptions},
    config::{Config, ConfigStore, Resource, RuntimePaths},
    hub::pin::cli_local_proof,
    proto::core::TerminalSize,
};
use std::sync::Arc;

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
