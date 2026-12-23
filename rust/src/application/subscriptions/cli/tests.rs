use super::*;
#[test]
fn pinned_go_status_corpus_preserves_secret_free_shapes_and_typed_json_failures() {
    let cases: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/subscription-status/cases.json"
    ))
    .unwrap();
    let oracle: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/subscription-status/go-observations.json"
    ))
    .unwrap();
    assert_eq!(cases.as_array().unwrap().len(), 30);
    for (case, expected) in cases
        .as_array()
        .unwrap()
        .iter()
        .zip(oracle.as_array().unwrap())
    {
        let result = parse_status(
            case["provider"].as_str().unwrap(),
            case["output"].as_str().unwrap(),
            case["code"].as_i64().unwrap() as i32,
        );
        let observed = match result {
            Ok(status) => serde_json::json!({"status":status,"error":""}),
            Err(error) => serde_json::json!({"status":Status::default(),"error":error.to_string()}),
        };
        assert_eq!(&observed, expected, "provider {}", case["provider"]);
        let encoded = observed.to_string();
        for private in [
            "synthetic@example.com",
            "synthetic-secret-value",
            "synthetic-only",
        ] {
            assert!(!encoded.contains(private));
        }
    }
}
#[test]
fn claude_account_fingerprint_tells_same_account_apart_without_exposing_it() {
    let output = |email: &str, org: &str| {
        format!(
            r#"{{"loggedIn":true,"authMethod":"claude.ai","subscriptionType":"max","email":"{email}","orgId":"{org}"}}"#
        )
    };
    let a = parse_status("claude", &output("Synthetic@Example.com", "org-1"), 0).unwrap();
    let b = parse_status("claude", &output("synthetic@example.com", "org-1"), 0).unwrap();
    let c = parse_status("claude", &output("synthetic@example.com", "org-2"), 0).unwrap();
    assert!(a.account.is_some());
    assert_eq!(a.account, b.account, "case differences are one account");
    assert_ne!(
        a.account, c.account,
        "another organization is another account"
    );
    let encoded = serde_json::to_string(&a).unwrap();
    assert!(!encoded.contains("synthetic") && !encoded.contains("account"));
}
#[test]
fn claude_status_without_identity_fields_has_no_fingerprint() {
    let status =
        parse_status("claude", r#"{"loggedIn":true,"authMethod":"claude.ai"}"#, 0).unwrap();
    assert!(status.logged_in);
    assert!(status.account.is_none());
}
#[test]
fn vendor_status_command_has_fixed_read_args_and_profile_environment() {
    let root = tempfile::tempdir().unwrap();
    let installed = tempfile::tempdir().unwrap();
    let paths = RuntimePaths::trial(root.path(), 49299, installed.path()).unwrap();
    let executable = root
        .path()
        .join(if cfg!(windows) { "codex.exe" } else { "codex" });
    std::fs::write(&executable, b"synthetic-only-not-an-executable").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let native = NativeSubscriptionCli::new(
        paths,
        root.path().into(),
        vec![
            format!("PATH={}", root.path().display()),
            "CODEX_HOME=must-be-replaced".into(),
        ],
    );
    let profile = root.path().join("profile");
    std::fs::create_dir(&profile).unwrap();
    let plan = native
        .command("codex", &profile, Duration::from_secs(20))
        .unwrap();
    assert_eq!(
        plan.args,
        vec![OsString::from("login"), OsString::from("status")]
    );
    assert_eq!(
        plan.env[&OsString::from("CODEX_HOME")],
        Some(profile.as_os_str().to_owned())
    );
    assert_eq!(plan.timeout, Duration::from_secs(20));
    assert!(
        !plan
            .env
            .values()
            .any(|v| v.as_ref().is_some_and(|v| v == "must-be-replaced"))
    );
}

/// The shipped OpenCode v2 variant (the declaration this check follows).
fn opencode_v2() -> VersionVariantDefinition {
    let def = crate::profile::declared::builtin("opencode").unwrap();
    crate::profile::version_variant::select(&def.version_variants, Some("opencode v2.5.1"))
        .unwrap()
        .clone()
}

#[test]
fn opencode_v2_declares_a_standalone_sign_in_list() {
    let status = opencode_v2().status.unwrap();
    assert_eq!(status.args, ["auth", "list", "--standalone"]);
    assert_eq!(status.logged_out_phrases, ["No authenticated integrations"]);
    assert_eq!(status.error_phrases, ["ERROR", "Unexpected"]);
    // v1 (and any version the Hub cannot read) keeps the fixed check.
    let def = crate::profile::declared::builtin("opencode").unwrap();
    for v1 in [Some("1.19.5"), None] {
        assert!(crate::profile::version_variant::select(&def.version_variants, v1).is_none());
    }
}

/// Synthetic output in the two shapes OpenCode 2.5.1 prints, and the usage
/// error an argument it does not take prints (still exiting 0). The account
/// never reaches the result or an error.
#[test]
fn a_declared_status_reads_both_shapes_and_never_keeps_the_account() {
    let declared = opencode_v2().status.unwrap();
    const ACCOUNT: &str = "synthetic-account@example.com";
    let signed_in = format!(
        "Synthetic AI plan  {ACCOUNT}  stored\nSynthetic other plan  synthetic-second@example.com  stored\n"
    );
    let status = declared_status(&declared, &signed_in, "", 0).unwrap();
    assert!(status.logged_in);
    assert!(status.plan.is_empty() && status.method.is_empty() && status.account.is_none());
    let encoded = serde_json::to_string(&status).unwrap();
    assert!(!encoded.contains("synthetic"), "{encoded}");

    let signed_out = declared_status(&declared, "No authenticated integrations\n", "", 0).unwrap();
    assert!(!signed_out.logged_in);
    // Letter case of the signed-out phrase does not matter.
    assert!(
        !declared_status(&declared, "no authenticated integrations", "", 0)
            .unwrap()
            .logged_in
    );

    // A usage error is unknown, not signed in, on either stream.
    let usage = "ERROR 2026-12-11T00:00:00 Unexpected positional argument: \"list\"\nUsage: synthetic [options]\n";
    for (stdout, stderr) in [
        (usage, ""),
        ("Usage: synthetic [options]\n", usage),
        (signed_in.as_str(), "ERROR synthetic failure\n"),
    ] {
        let error = declared_status(&declared, stdout, stderr, 0).err().unwrap();
        assert!(!error.to_string().contains(ACCOUNT));
    }
    // A failed command, or one that printed nothing, is unknown as well.
    for (stdout, code) in [(signed_in.as_str(), 1), ("", 0), ("  \n", 0)] {
        let error = declared_status(&declared, stdout, "", code).err().unwrap();
        assert!(!format!("{error} {error:?}").contains(ACCOUNT));
    }
}

#[test]
fn the_v1_status_output_is_read_as_before() {
    let signed_in = parse_status("opencode", "Credentials\n1 credential\n", 0).unwrap();
    assert!(signed_in.logged_in);
    let go = parse_status("opencode", "OpenCode Go\n2 credentials\n", 0).unwrap();
    assert_eq!(go.plan, "go");
    assert!(
        !parse_status("opencode", "0 credentials\n", 0)
            .unwrap()
            .logged_in
    );
}

struct StatusFixture {
    native: NativeSubscriptionCli,
    paths: RuntimePaths,
    home: PathBuf,
    cfg: crate::config::Config,
    _installed: tempfile::TempDir,
    _root: tempfile::TempDir,
}
/// A trial runtime with a synthetic `opencode` on PATH (never started), two
/// OpenCode profiles, and the person's own settings folder in the inherited
/// environment.
fn status_fixture(with_profiles: bool) -> StatusFixture {
    let root = tempfile::tempdir().unwrap();
    let installed = tempfile::tempdir().unwrap();
    let paths = RuntimePaths::trial(root.path(), 49298, installed.path()).unwrap();
    let executable = root.path().join(if cfg!(windows) {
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
    let home = root.path().join("home");
    std::fs::create_dir(&home).unwrap();
    let mut cfg = crate::config::Config::defaults(&paths);
    cfg.subscriptions.insert(
        "opencode".into(),
        ["work", "play"]
            .into_iter()
            .map(|id| crate::config::SubscriptionProfile {
                id: id.into(),
                ..Default::default()
            })
            .collect(),
    );
    let mut native = NativeSubscriptionCli::new(
        paths.clone(),
        root.path().into(),
        vec![
            format!("PATH={}", root.path().display()),
            "XDG_CONFIG_HOME=synthetic-person-settings".into(),
            "XDG_STATE_HOME=synthetic-person-state".into(),
            "OPENCODE_CONFIG_DIR=synthetic-person-opencode-settings".into(),
        ],
    );
    if with_profiles {
        native = native.with_profiles(
            Arc::new(ConfigStore::new(paths.clone(), cfg.clone()).unwrap()),
            home.clone(),
        );
    }
    StatusFixture {
        native,
        paths,
        home,
        cfg,
        _installed: installed,
        _root: root,
    }
}
impl StatusFixture {
    fn folder(&self, id: &str) -> PathBuf {
        crate::profile::subscriptions::profile_environment(
            &self.paths,
            &self.home,
            &self.cfg,
            "opencode",
            id,
        )
        .unwrap()
        .1
    }
    /// Records the synthetic executable's version line, as a launch would
    /// have, so reading the variant starts nothing.
    fn installed_version(&self, line: &str) {
        let executable = self.native.lookup("opencode").unwrap();
        let stamp = crate::profile::version_variant::stamp(Path::new(&executable)).unwrap();
        crate::profile::version_variant::VersionCache::new(&self.paths).store(&stamp, line);
    }
}
fn env_text(plan: &ProcessPlan, name: &str) -> Option<String> {
    plan.env
        .iter()
        .find(|(key, _)| key.to_string_lossy().eq_ignore_ascii_case(name))
        .and_then(|(_, value)| value.as_ref())
        .map(|value| value.to_string_lossy().into_owned())
}

#[tokio::test]
async fn the_installed_version_picks_the_status_check_and_v1_is_unchanged() {
    let f = status_fixture(true);
    let cancel = TaskCancellation::default();
    let folder = f.folder("work");
    std::fs::create_dir_all(&folder).unwrap();

    f.installed_version("1.19.5");
    assert!(
        f.native
            .variant("opencode", &cancel)
            .await
            .unwrap()
            .is_none()
    );
    // v1: the fixed arguments, the data folder only, the inherited settings
    // and state folders as before, and nothing created in the profile.
    let v1 = f
        .native
        .command("opencode", &folder, Duration::from_secs(20))
        .unwrap();
    assert_eq!(
        v1.args,
        [OsString::from("providers"), OsString::from("list")]
    );
    assert_eq!(
        env_text(&v1, "XDG_DATA_HOME").as_deref(),
        Some(folder.to_string_lossy().as_ref())
    );
    assert_eq!(
        env_text(&v1, "XDG_CONFIG_HOME").as_deref(),
        Some("synthetic-person-settings")
    );
    assert!(
        f.native
            .variant_folders("opencode", &folder, None)
            .unwrap()
            .is_empty()
    );
    assert!(std::fs::read_dir(&folder).unwrap().next().is_none());

    f.installed_version("opencode v2.5.1");
    let variant = f
        .native
        .variant("opencode", &cancel)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(variant.name, "v2");
    let folders = f
        .native
        .variant_folders("opencode", &folder, Some(&variant))
        .unwrap();
    let declared = variant.status.unwrap();
    let v2 = f
        .native
        .command_for(
            "opencode",
            &folder,
            Duration::from_secs(20),
            Some(&declared.args),
            &folders,
        )
        .unwrap();
    assert_eq!(
        v2.args,
        ["auth", "list", "--standalone"].map(OsString::from)
    );
    // The profile's own settings and state, never the person's.
    for (name, value) in [
        ("XDG_DATA_HOME", folder.clone()),
        ("XDG_CONFIG_HOME", folder.join("config")),
        (
            "OPENCODE_CONFIG_DIR",
            folder.join("config").join("opencode"),
        ),
        ("XDG_STATE_HOME", folder.join("state")),
    ] {
        assert_eq!(
            env_text(&v2, name).as_deref(),
            Some(value.to_string_lossy().as_ref()),
            "{name}"
        );
    }
    assert!(!v2.env.values().any(|v| {
        v.as_ref()
            .is_some_and(|v| v.to_string_lossy().starts_with("synthetic-person"))
    }));
    // The service file is in place before the CLI first runs in the profile,
    // with the port a launch would give it.
    let service: serde_json::Value = serde_json::from_slice(
        &std::fs::read(folder.join("config").join("opencode").join("service.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(service["port"], 28895);
}

/// Audit C22: a version that cannot be read is an error, not "no variant",
/// which would run the check without the profile's own folders.
#[tokio::test]
async fn an_unreadable_version_is_an_error_not_the_older_check() {
    let f = status_fixture(true);
    // Nothing recorded for the synthetic executable, and it prints no version.
    let result = f
        .native
        .variant("opencode", &TaskCancellation::default())
        .await;
    assert!(result.is_err());
    // Read, but a line no variant describes and no old version either.
    f.installed_version("nightly-build");
    assert!(
        f.native
            .variant("opencode", &TaskCancellation::default())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn without_the_hubs_profiles_the_status_check_gets_the_folders_only() {
    let f = status_fixture(false);
    let folder = f.folder("play");
    std::fs::create_dir_all(&folder).unwrap();
    f.installed_version("opencode v2.5.1");
    let variant = f
        .native
        .variant("opencode", &TaskCancellation::default())
        .await
        .unwrap()
        .unwrap();
    let folders = f
        .native
        .variant_folders("opencode", &folder, Some(&variant))
        .unwrap();
    assert_eq!(folders.len(), 3);
    assert!(folder.join("config").is_dir() && folder.join("state").is_dir());
    // The settings folder `OPENCODE_CONFIG_DIR` names is there, empty: no
    // service file is written without the Hub's profiles to pick a port from.
    let settings = folder.join("config").join("opencode");
    assert!(settings.is_dir());
    assert!(std::fs::read_dir(&settings).unwrap().next().is_none());
}
