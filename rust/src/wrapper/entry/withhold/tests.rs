//! Synthetic folders and a synthetic executable only: no CLI is started,
//! except this test binary itself for the restart's exit code.
use super::super::{ProviderEnvironment, provider_environment};
use super::*;
use crate::{
    config::{Config, RuntimePaths, SubscriptionProfile},
    process::execpath::ResolvedCommand,
    proto::core::TerminalSize,
    wrapper::{
        launch::{LaunchPlan, WrapperArgs},
        launch_payload::{PROTECTED_ENV_NAMES_ENV, PreparedLaunchPayload},
    },
};
use std::path::Path;

const PROVIDER: &str = "opencode";
const V2: &str = "opencode v2.5.1";
const DISABLE: &str = "OPENCODE_DISABLE_CLAUDE_CODE";
const CONFIG: &str = "OPENCODE_CONFIG_CONTENT";

struct Fixture {
    paths: RuntimePaths,
    config: Config,
    home: PathBuf,
    cwd: PathBuf,
    runtime: PathBuf,
    bin: PathBuf,
    // Last: the folder is removed after everything that may hold a file in it.
    _temp: tempfile::TempDir,
}

/// A trial runtime with two OpenCode profiles: `kept` as every existing
/// profile is (no value: passes them) and `closed` set to withhold them, and
/// a synthetic `opencode` executable (never started) on PATH.
fn fixture() -> Fixture {
    let temp = tempfile::tempdir().unwrap();
    let runtime = temp.path().join("runtime");
    let installed = temp.path().join("installed");
    let home = runtime.join("home");
    let cwd = runtime.join("project");
    let bin = runtime.join("bin");
    for directory in [&runtime, &installed, &home, &cwd, &bin] {
        std::fs::create_dir_all(directory).unwrap();
    }
    let executable = bin.join(if cfg!(windows) {
        "opencode.exe"
    } else {
        "opencode"
    });
    std::fs::write(&executable, b"synthetic-only-not-an-executable").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let paths = RuntimePaths::trial(&runtime, 49452, &installed).unwrap();
    let mut config = Config::defaults(&paths);
    config.subscriptions.insert(
        PROVIDER.into(),
        vec![
            SubscriptionProfile {
                id: "kept".into(),
                ..Default::default()
            },
            SubscriptionProfile {
                id: "closed".into(),
                withhold_user_context: Some(true),
                ..Default::default()
            },
        ],
    );
    Fixture {
        paths,
        config,
        home,
        cwd,
        runtime,
        bin,
        _temp: temp,
    }
}

impl Fixture {
    /// What the Hub gives a session of profile `id`, with `extra` inherited.
    fn environment(&self, id: &str, extra: &[&str]) -> Vec<String> {
        let mut environment = vec![format!("PATH={}", self.bin.display())];
        if !id.is_empty() {
            let (profile, _) = crate::profile::subscriptions::SubscriptionLauncher::new(
                self.paths.clone(),
                self.home.clone(),
                self.runtime.clone(),
            )
            .launch(&self.config, PROVIDER, id, &[])
            .unwrap();
            environment.extend(profile);
        }
        environment.extend(extra.iter().map(|e| (*e).to_owned()));
        environment
    }
    fn folder(&self, id: &str) -> PathBuf {
        crate::profile::subscriptions::profile_environment(
            &self.paths,
            &self.home,
            &self.config,
            PROVIDER,
            id,
        )
        .unwrap()
        .1
    }
    fn context<'a>(&'a self, environment: &'a [String]) -> WrapperContext<'a> {
        WrapperContext {
            config: &self.config,
            paths: &self.paths,
            cwd: &self.cwd,
            executable: Path::new("synthetic-runner"),
            environment,
            shell: "synthetic-shell",
            terminal_size: TerminalSize { cols: 80, rows: 24 },
            home_dir: &self.home,
        }
    }
    fn plan(&self, version: Option<&str>, args: &[&str], environment: &[String]) -> LaunchPlan {
        let registry = launch::provider_registry_for_config(&self.config).unwrap();
        launch::prepare_launch_with_registry_for_version(
            &self.config,
            PROVIDER,
            WrapperArgs::parse(&args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>()),
            &registry,
            version,
            environment,
        )
        .unwrap()
    }
    fn prepare(
        &self,
        version: Option<&str>,
        args: &[&str],
        environment: &[String],
    ) -> io::Result<ProviderEnvironment> {
        provider_environment(
            &self.context(environment),
            &self.plan(version, args, environment),
        )
    }
}

fn value(entries: &[String], name: &str) -> Option<String> {
    entries
        .iter()
        .rev()
        .find_map(|e| e.strip_prefix(&format!("{name}=")).map(str::to_owned))
}
fn json(entries: &[String], name: &str) -> serde_json::Value {
    serde_json::from_str(&value(entries, name).unwrap()).unwrap()
}
fn deny_skills() -> serde_json::Value {
    serde_json::json!({"action": "skill", "resource": "*", "effect": "deny"})
}

/// A session of the withholding profile (interactive, headless and the
/// sign-in) gets the declared variable and the skill rule after everything
/// the user set, in the one object that also carries the model, and those
/// names are protected from a PowerShell profile.
#[test]
fn a_withholding_profile_gets_the_variable_and_the_rule_after_the_users_own() {
    let f = fixture();
    let user = r#"OPENCODE_CONFIG_CONTENT={"theme":"synthetic-theme","permissions":[{"action":"read","resource":"*","effect":"allow"}]}"#;
    let environment = f.environment("closed", &[user]);
    let interactive = f
        .prepare(
            Some(V2),
            &["--model=synthetic-plan/model-one", "--effort=high"],
            &environment,
        )
        .unwrap();
    assert_eq!(value(&interactive.entries, DISABLE).as_deref(), Some("1"));
    assert_eq!(
        json(&interactive.entries, CONFIG),
        serde_json::json!({
            "theme": "synthetic-theme",
            "model": "synthetic-plan/model-one#high",
            "permissions": [
                {"action": "read", "resource": "*", "effect": "allow"},
                deny_skills(),
            ],
        })
    );
    // What the provider gets in the end: the same single object.
    let child = launch::child_env(&environment, "off", &interactive.entries);
    assert_eq!(json(&child, CONFIG), json(&interactive.entries, CONFIG));
    let payload = PreparedLaunchPayload::create(
        &f.paths,
        &ResolvedCommand {
            executable: r"C:\synthetic\opencode.exe".into(),
            args: vec![],
            shell_shim: None,
        },
        &f.cwd,
        false,
        &child,
    )
    .unwrap();
    let decoded: serde_json::Value =
        serde_json::from_slice(&std::fs::read(payload.path()).unwrap()).unwrap();
    let names = decoded["protected_environment_names"].as_array().unwrap();
    for name in [
        DISABLE,
        CONFIG,
        "XDG_CONFIG_HOME",
        "XDG_STATE_HOME",
        "OPENCODE_CONFIG_DIR",
    ] {
        assert!(names.iter().any(|n| n == name), "{name}: {names:?}");
    }
    let settle = interactive.settle.as_ref().unwrap();
    assert!(settle.withhold);
    assert_eq!(settle.args, ["service", "stop"]);
    assert_eq!(settle.folder, f.folder("closed"));

    // Headless (the model goes in an argument) and the sign-in: the rule alone.
    let bare = f.environment("closed", &[]);
    for args in [
        &["--model=synthetic-plan/model-one", "--headless"][..],
        &["--subscription-login"],
    ] {
        let out = f.prepare(Some(V2), args, &bare).unwrap();
        assert_eq!(
            value(&out.entries, DISABLE).as_deref(),
            Some("1"),
            "{args:?}"
        );
        assert_eq!(
            json(&out.entries, CONFIG),
            serde_json::json!({"permissions": [deny_skills()]}),
            "{args:?}"
        );
        assert!(out.settle.is_some_and(|s| s.withhold), "{args:?}");
    }
}

/// An interactive or headless session of a withholding profile runs a server
/// of its own (OpenCode 2: `--standalone`), so it never joins a background
/// service that a session opened before the setting changed started again with
/// what it passes. Not for the sign-in, not twice when the launch already runs
/// that way (a chosen model), not when the user chose how the CLI runs, and
/// never for a profile that passes them or a launch without a profile.
#[test]
fn a_withholding_session_runs_a_server_of_its_own() {
    let f = fixture();
    let closed = f.environment("closed", &[]);
    let standalone = ["--standalone".to_owned()];
    for args in [&[][..], &["--headless"], &["--", "--print-logs"]] {
        let out = f.prepare(Some(V2), args, &closed).unwrap();
        assert_eq!(out.args, standalone, "{args:?}");
    }
    for args in [
        &["--subscription-login"][..],
        // The chosen model already made the launch run a server of its own.
        &["--model=synthetic-plan/model-one"],
        // The user chose how the CLI runs.
        &["--", "--standalone"],
        &["--", "--server", "http://127.0.0.1:1"],
        &["--", "--server=http://127.0.0.1:1"],
    ] {
        let out = f.prepare(Some(V2), args, &closed).unwrap();
        assert!(out.args.is_empty(), "{args:?}: {:?}", out.args);
    }
    let with_model = f
        .plan(Some(V2), &["--model=synthetic-plan/model-one"], &closed)
        .provider_args;
    assert_eq!(
        with_model
            .iter()
            .filter(|arg| *arg == "--standalone")
            .count(),
        1
    );
    for environment in [f.environment("kept", &[]), f.environment("", &[])] {
        for args in [&[][..], &["--headless"]] {
            let out = f.prepare(Some(V2), args, &environment).unwrap();
            assert!(out.args.is_empty(), "{args:?}");
        }
    }
}

/// A withholding profile whose launch cannot withhold does not start, and the
/// reason never carries the value the user set.
#[test]
fn a_withholding_profile_does_not_start_when_it_cannot_withhold() {
    let f = fixture();
    for user in [
        "OPENCODE_CONFIG_CONTENT=synthetic-secret-not-json",
        r#"OPENCODE_CONFIG_CONTENT=["synthetic-secret-list"]"#,
        r#"OPENCODE_CONFIG_CONTENT={"permissions":{"synthetic-secret":"allow"}}"#,
    ] {
        let environment = f.environment("closed", &[user]);
        for args in [
            &["--model=synthetic-plan/model-one"][..],
            &["--headless"],
            &["--subscription-login"],
        ] {
            let error = f
                .prepare(Some(V2), args, &environment)
                .err()
                .unwrap_or_else(|| panic!("{user} {args:?} launched"));
            let message = error.to_string();
            assert!(message.contains(CONFIG), "{message}");
            assert!(!message.contains("synthetic-secret"), "{message}");
        }
    }
    // A version that declares no way to withhold (v1, or a version that could
    // not be read): the session does not start; its sign-in does, as before.
    let environment = f.environment("closed", &[]);
    for version in [Some("1.19.5"), None] {
        for args in [&["--model=synthetic-plan/model-one"][..], &["--headless"]] {
            assert!(
                f.prepare(version, args, &environment).is_err(),
                "{version:?} {args:?}"
            );
        }
        let login = f
            .prepare(version, &["--subscription-login"], &environment)
            .unwrap();
        assert!(value(&login.entries, DISABLE).is_none());
        assert!(login.settle.is_none());
    }
}

/// A profile left as it was, and a launch without a profile, start as before:
/// nothing withheld, and for the profile only the check of what the CLI keeps
/// running (which restarts nothing while the setting never changed).
#[test]
fn a_profile_left_as_it_was_and_a_plain_launch_are_unchanged() {
    let f = fixture();
    let environment = f.environment("kept", &[]);
    let v2 = f
        .prepare(
            Some(V2),
            &["--model=synthetic-plan/model-one"],
            &environment,
        )
        .unwrap();
    assert!(value(&v2.entries, DISABLE).is_none());
    assert_eq!(
        json(&v2.entries, CONFIG),
        serde_json::json!({"model": "synthetic-plan/model-one"})
    );
    let settle = v2.settle.unwrap();
    assert!(!settle.withhold);
    assert_eq!(settle.folder, f.folder("kept"));
    let protected = value(&v2.entries, PROTECTED_ENV_NAMES_ENV).unwrap();
    assert!(!protected.contains(DISABLE) && !protected.contains(CONFIG));

    let v1 = f.prepare(Some("1.19.5"), &[], &environment).unwrap();
    assert!(v1.entries.is_empty());
    assert!(v1.settle.is_none());

    // No profile: not even the check.
    let plain = f.environment("", &[]);
    for version in [Some(V2), Some("1.19.5"), None] {
        let out = f.prepare(version, &[], &plain).unwrap();
        assert!(out.entries.is_empty(), "{version:?}");
        assert!(out.settle.is_none(), "{version:?}");
    }
    // A profile id inherited from somewhere else (the data folder is not the
    // one the Hub set) is not a profile session either.
    let inherited = f.environment("", &["MANY_AI_CLI_SUBSCRIPTION_ID=closed"]);
    let out = f.prepare(Some(V2), &[], &inherited).unwrap();
    assert!(out.entries.is_empty());
    assert!(out.settle.is_none());
}

/// The restart is the provider's executable with the declared arguments, in
/// the profile folder, with the profile's three folders.
#[test]
fn the_restart_runs_the_declared_command_with_the_profiles_folders() {
    let f = fixture();
    let environment = f.environment("closed", &[]);
    let plan = f.plan(Some(V2), &[], &environment);
    let context = f.context(&environment);
    let prepared = provider_environment(&context, &plan).unwrap();
    let settle = prepared.settle.as_ref().unwrap();
    let restart = restart_plan(&context, &plan, settle, &prepared.entries).unwrap();
    let executable = std::fs::canonicalize(f.bin.join(if cfg!(windows) {
        "opencode.exe"
    } else {
        "opencode"
    }))
    .unwrap();
    assert_eq!(restart.executable, executable);
    assert_eq!(
        restart.args,
        ["service", "stop"].map(std::ffi::OsString::from)
    );
    assert_eq!(restart.cwd, f.folder("closed"));
    assert_eq!(restart.timeout, RESTART_TIMEOUT);
    let env = |name: &str| {
        restart
            .env
            .iter()
            .find(|(key, _)| key.to_string_lossy().eq_ignore_ascii_case(name))
            .and_then(|(_, value)| value.as_ref())
            .map(PathBuf::from)
    };
    let folder = f.folder("closed");
    assert_eq!(env("XDG_DATA_HOME"), Some(folder.clone()));
    assert_eq!(env("XDG_CONFIG_HOME"), Some(folder.join("config")));
    assert_eq!(
        env("OPENCODE_CONFIG_DIR"),
        Some(folder.join("config").join("opencode"))
    );
    assert_eq!(env("XDG_STATE_HOME"), Some(folder.join("state")));
}

/// Only an exit code of 0 counts as stopped; the output is not read. The
/// synthetic command is this test binary, asked to run no test (exit 0) or
/// given an option it does not know (another exit code).
#[tokio::test]
async fn only_a_clean_exit_counts_as_restarted() {
    let plan = |args: &[&str]| ProcessPlan {
        executable: std::env::current_exe().unwrap(),
        args: args.iter().map(Into::into).collect(),
        cwd: std::env::temp_dir(),
        env: Default::default(),
        stdin: vec![],
        timeout: RESTART_TIMEOUT,
        output_cap: 4096,
        pipe_drain_timeout: Duration::from_secs(1),
    };
    let cancel = Cancellation::default();
    run_restart(
        &plan(&["--exact", "synthetic_no_such_test_for_the_restart"]),
        &cancel,
    )
    .await
    .unwrap();
    let error = run_restart(&plan(&["--synthetic-unknown-option"]), &cancel)
        .await
        .unwrap_err();
    assert_eq!(error.to_string(), RESTART_FAILED);
}
