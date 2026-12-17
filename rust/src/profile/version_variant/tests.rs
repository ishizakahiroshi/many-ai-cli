use super::*;

/// The shipped OpenCode declaration: v1 as written, v2 as a version variant.
fn shipped() -> crate::proto::provider::Definition {
    crate::profile::declared::builtin("opencode").expect("opencode is built in")
}
fn v2_mapping() -> VariantLaunch {
    let def = shipped();
    let variant = select(&def.version_variants, Some("opencode v2.5.1")).unwrap();
    launch(def.launch.as_ref(), variant)
}
fn no_env(_: &str) -> Option<String> {
    None
}

#[test]
fn the_version_line_decides_the_variant_and_anything_unknown_keeps_v1() {
    let def = shipped();
    let variants = &def.version_variants;
    assert_eq!(
        version_line(b"\r\n  opencode v2.5.1\r\nextra\n"),
        "opencode v2.5.1"
    );
    assert_eq!(
        select(variants, Some(version_line(b"opencode v2.5.1\n").as_str()))
            .map(|v| v.name.as_str()),
        Some("v2")
    );
    // A bare v2 number is v2 as well, and so is every later major version:
    // a future CLI is far more likely to keep v2's flags than to go back to v1's.
    for later in [
        "2.0.3",
        "opencode v3.0.0",
        "v9.1.0",
        "12.5.1",
        "opencode v10.0.0",
    ] {
        assert!(select(variants, Some(later)).is_some(), "{later:?}");
    }
    // v1 prints a bare version, and garbage or nothing is not a version.
    for unknown in [
        "1.19.5",
        "opencode v1.19.5",
        "0.9.0",
        "error: unknown option --version",
        "",
        "   ",
    ] {
        assert!(select(variants, Some(unknown)).is_none(), "{unknown:?}");
    }
    assert!(select(variants, None).is_none());
    assert_eq!(version_line(b""), "");
    assert_eq!(version_line(b"\n\n"), "");
}

#[test]
fn v2_login_and_model_list_come_from_the_variant() {
    let def = shipped();
    let variant = select(&def.version_variants, Some("opencode v2.5.1")).unwrap();
    assert_eq!(login_args(variant).unwrap(), ["auth", "login"]);
    let list = model_list(variant).unwrap();
    assert_eq!(list.args, ["models"]);
    assert!(list.refresh_args.is_empty());
    // v1 keeps the declaration as written.
    assert_eq!(def.login.unwrap().args, ["providers", "login"]);
    assert_eq!(
        def.models.unwrap().list.unwrap().args,
        ["models", "opencode", "--verbose"]
    );
}

#[test]
fn v2_interactive_passes_the_model_and_effort_in_the_config_environment() {
    let mapping = v2_mapping();
    // The model goes in the variable, and the session runs its own server
    // (`--standalone`) so the variable reaches it.
    let with_effort = deliver(
        &mapping,
        "synthetic-plan/model-one",
        "high",
        false,
        &[],
        no_env,
    );
    assert_eq!(with_effort.args, ["--standalone"]);
    let (name, value) = with_effort.env.clone().unwrap();
    assert_eq!(name, "OPENCODE_CONFIG_CONTENT");
    assert_eq!(value, r#"{"model":"synthetic-plan/model-one#high"}"#);
    assert!(with_effort.effort_applied);
    assert!(with_effort.diagnostics.is_empty());

    let without_effort = deliver(&mapping, "synthetic-plan/model-one", "", false, &[], no_env);
    assert_eq!(without_effort.args, ["--standalone"]);
    assert_eq!(
        without_effort.env.unwrap().1,
        r#"{"model":"synthetic-plan/model-one"}"#
    );
    assert!(!without_effort.effort_applied);

    // No model: nothing is passed (the background server stays in use), and
    // an effort alone says why it was dropped.
    let effort_only = deliver(&mapping, "", "high", false, &[], no_env);
    assert!(effort_only.args.is_empty() && effort_only.env.is_none());
    assert!(!effort_only.effort_applied);
    assert_eq!(effort_only.diagnostics.len(), 1);
    assert_eq!(
        deliver(&mapping, "", "", false, &[], no_env),
        ModelDelivery::default()
    );
}

/// The user's own `--server` (in either spelling) or `--standalone` already
/// says how OpenCode 2 runs: nothing is added, and the model still goes in the
/// variable. Anything that only looks like one adds it as usual.
#[test]
fn v2_does_not_add_standalone_when_the_user_already_chose_the_server() {
    let mapping = v2_mapping();
    let run = |user: &[&str]| {
        let user: Vec<String> = user.iter().map(|a| (*a).to_owned()).collect();
        deliver(
            &mapping,
            "synthetic-plan/model-one",
            "high",
            false,
            &user,
            no_env,
        )
    };
    for user in [
        &["--server", "http://127.0.0.1:28999"][..],
        &["--server=http://127.0.0.1:28999"],
        &["--standalone"],
        &["--standalone=true"],
        &["tail", "--server"],
    ] {
        let out = run(user);
        assert!(out.args.is_empty(), "{user:?}: {:?}", out.args);
        assert_eq!(
            out.env.unwrap().1,
            r#"{"model":"synthetic-plan/model-one#high"}"#,
            "{user:?}"
        );
        assert!(out.effort_applied, "{user:?}");
    }
    for user in [
        &["--servers"][..],
        &["--server-url=x"],
        &["--standalones"],
        &["-server"],
        &["tail"],
    ] {
        assert_eq!(run(user).args, ["--standalone"], "{user:?}");
    }
}

#[test]
fn a_config_environment_the_user_already_set_is_never_clobbered() {
    let mapping = v2_mapping();
    let existing = |value: &'static str| {
        move |name: &str| (name == "OPENCODE_CONFIG_CONTENT").then(|| value.to_owned())
    };
    // A JSON object keeps every other key; only the model is replaced.
    let merged = deliver(
        &mapping,
        "synthetic-plan/model-one",
        "high",
        false,
        &[],
        existing(r#"{"theme":"synthetic-theme","model":"synthetic-old/model"}"#),
    );
    assert_eq!(merged.args, ["--standalone"]);
    let value: serde_json::Value = serde_json::from_str(&merged.env.unwrap().1).unwrap();
    assert_eq!(
        value,
        serde_json::json!({"theme":"synthetic-theme","model":"synthetic-plan/model-one#high"})
    );
    assert!(merged.effort_applied);
    // Anything else is left as it is: no value, and the reason without it.
    // The model is not passed, so the session is not moved off the background
    // server either (no `--standalone`).
    for other in ["not json", "[1,2]", "\"text\"", "{broken"] {
        let kept = deliver(
            &mapping,
            "synthetic-plan/model-one",
            "high",
            false,
            &[],
            move |_: &str| Some(other.to_owned()),
        );
        assert!(kept.env.is_none(), "{other}");
        assert!(kept.args.is_empty(), "{other}");
        assert!(!kept.effort_applied, "{other}");
        assert!(!kept.diagnostics.is_empty(), "{other}");
        assert!(
            kept.diagnostics.iter().all(|d| !d.contains(other)),
            "{:?}",
            kept.diagnostics
        );
    }
    // Empty or blank counts as not set.
    let blank = deliver(
        &mapping,
        "synthetic-plan/model-one",
        "",
        false,
        &[],
        existing("  "),
    );
    assert_eq!(
        blank.env.unwrap().1,
        r#"{"model":"synthetic-plan/model-one"}"#
    );
}

#[test]
fn v2_headless_passes_one_model_argument_with_the_effort_after_a_hash() {
    let mapping = v2_mapping();
    let run = deliver(
        &mapping,
        "synthetic-plan/model-one",
        "high",
        true,
        &[],
        no_env,
    );
    assert_eq!(run.args, ["--model", "synthetic-plan/model-one#high"]);
    assert!(run.env.is_none());
    assert!(run.effort_applied);
    let run = deliver(&mapping, "synthetic-plan/model-one", "", true, &[], no_env);
    assert_eq!(run.args, ["--model", "synthetic-plan/model-one"]);
    assert!(!run.args.iter().any(|a| a == "--variant"));
    // The model is an argument here, so `--standalone` is not added.
    assert!(!run.args.iter().any(|a| a == "--standalone"));
}

#[test]
fn a_variant_without_its_own_values_keeps_the_definition_launch() {
    let base = crate::proto::provider::LaunchDefinition {
        model_args: vec!["--engine".into(), "{model}".into()],
        effort_args: vec!["--budget={effort}".into()],
        effort_levels: vec!["deep".into()],
        ..Default::default()
    };
    let variant = crate::proto::provider::VersionVariantDefinition {
        name: "synthetic".into(),
        version_pattern: "^synthetic 9".into(),
        ..Default::default()
    };
    let mapping = launch(Some(&base), &variant);
    let run = deliver(&mapping, "m", "deep", false, &[], no_env);
    assert_eq!(run.args, ["--engine", "m", "--budget=deep"]);
    assert!(run.effort_applied);
    let refused = deliver(&mapping, "m", "shallow", false, &[], no_env);
    assert_eq!(refused.args, ["--engine", "m"]);
    assert!(!refused.effort_applied);
    assert_eq!(refused.diagnostics.len(), 1);
}

#[test]
fn the_version_cache_is_keyed_by_the_executable_file_and_refreshed_when_it_changes() {
    let root = tempfile::tempdir().unwrap();
    let cli = root.path().join("synthetic-cli");
    std::fs::write(&cli, b"synthetic v1").unwrap();
    let cache = VersionCache::at(root.path().join("tmp"));
    let first = stamp(&cli).unwrap();
    assert_eq!(cache.lookup(&first), None);
    cache.store(&first, "synthetic v2.0.0");
    assert_eq!(cache.lookup(&first).as_deref(), Some("synthetic v2.0.0"));
    // Another size (an upgrade rewrote the file) is a miss.
    std::fs::write(&cli, b"synthetic v1, now longer").unwrap();
    let second = stamp(&cli).unwrap();
    assert_ne!(first, second);
    assert_eq!(cache.lookup(&second), None);
    // A store for the same path replaces the old entry.
    cache.store(&second, "synthetic v3.0.0");
    assert_eq!(cache.lookup(&first), None);
    assert_eq!(cache.lookup(&second).as_deref(), Some("synthetic v3.0.0"));
    assert!(stamp(&root.path().join("missing")).is_none());
}

#[test]
fn version_variants_are_decoded_and_bad_ones_are_refused_for_new_input() {
    use crate::profile::{registry::default_adapters, validation::validate_definition};
    let check = |variants: &str| {
        let raw = format!(
            r#"{{"schema_version":1,"id":"synthetic-tool","display_name":"Synthetic","launch":{{"executable":"synthetic"}},"version_variants":{variants}}}"#
        );
        let (def, diagnostics) = validate_definition(raw.as_bytes(), &default_adapters()).unwrap();
        let errors: Vec<String> = diagnostics
            .iter()
            .filter(|d| d.severity.as_str() == "error")
            .map(|d| d.field.clone())
            .collect();
        (def, errors)
    };
    let good = r#"[{"name":"v2","version_pattern":"^synthetic v2\\.","launch":{"model_args":["--model","{model}"],"model_effort":"{model}#{effort}","model_env":{"name":"SYNTHETIC_CONFIG","json_key":"model","args":["--own-server"],"args_unless":["--attach","--own-server"]}},"models":{"list":{"args":["models"],"timeout_seconds":5}},"login":{"args":["auth","login"]}}]"#;
    let (def, errors) = check(good);
    assert!(errors.is_empty(), "{errors:?}");
    let variant = &def.version_variants[0];
    assert_eq!(variant.name, "v2");
    let launch = variant.launch.as_ref().unwrap();
    assert_eq!(launch.model_effort, "{model}#{effort}");
    let env = launch.model_env.as_ref().unwrap();
    assert_eq!(env.name, "SYNTHETIC_CONFIG");
    assert_eq!(env.args, ["--own-server"]);
    assert_eq!(env.args_unless, ["--attach", "--own-server"]);
    assert_eq!(model_list(variant).unwrap().args, ["models"]);
    assert_eq!(login_args(variant).unwrap(), ["auth", "login"]);
    assert!(select(&def.version_variants, Some("synthetic v2.1")).is_some());
    // Both lists are optional, and so is the condition alone with the args.
    let env_only = r#"[{"name":"v2","version_pattern":"^x","launch":{"model_env":{"name":"SYNTHETIC_CONFIG","json_key":"model"}}}]"#;
    assert!(check(env_only).1.is_empty());
    let args_only = r#"[{"name":"v2","version_pattern":"^x","launch":{"model_env":{"name":"SYNTHETIC_CONFIG","json_key":"model","args":["--own-server"]}}}]"#;
    assert!(check(args_only).1.is_empty());
    // The definition's own args are what the launch adds.
    let mapping = super::launch(None, variant);
    let added = deliver(&mapping, "m", "", false, &[], no_env);
    assert_eq!(added.args, ["--own-server"]);
    assert_eq!(added.env.unwrap().0, "SYNTHETIC_CONFIG");
    let user = ["--attach=x".to_owned()];
    assert!(
        deliver(&mapping, "m", "", false, &user, no_env)
            .args
            .is_empty()
    );

    let model_env = |extra: &str| {
        format!(
            r#"[{{"name":"v2","version_pattern":"^x","launch":{{"model_env":{{"name":"SYNTHETIC_CONFIG","json_key":"model",{extra}}}}}}}]"#
        )
    };
    let nine = format!(
        "[{}]",
        (0..9)
            .map(|i| format!(r#""--a{i}""#))
            .collect::<Vec<_>>()
            .join(",")
    );
    for bad in [
        model_env(r#""args":[""]"#),
        model_env(r#""args":["--own-server;x"]"#),
        model_env(r#""args":["--a\u0007b"]"#),
        model_env(r#""args":["--server={model}"]"#),
        model_env(r#""args":["{x}"]"#),
        model_env(r#""args":["$(whoami)"]"#),
        model_env(&format!(r#""args":{nine}"#)),
        model_env(r#""args":["--own-server"],"args_unless":[""]"#),
        model_env(r#""args":["--own-server"],"args_unless":["--a\u0007b"]"#),
        model_env(r#""args":["--own-server"],"args_unless":["{model}"]"#),
        model_env(&format!(r#""args":["--own-server"],"args_unless":{nine}"#)),
        // A condition without anything to add means nothing.
        model_env(r#""args_unless":["--attach"]"#),
    ] {
        let (_, errors) = check(&bad);
        assert!(
            errors
                .iter()
                .any(|f| f.starts_with("version_variants[0].launch.model_env")),
            "{bad}: {errors:?}"
        );
    }

    for bad in [
        r#"[{"name":"","version_pattern":"^x"}]"#,
        r#"[{"name":"a b","version_pattern":"^x"}]"#,
        r#"[{"name":"v2","version_pattern":"("}]"#,
        r#"[{"name":"v2","version_pattern":""}]"#,
        r#"[{"name":"v2","version_pattern":"^x"},{"name":"v2","version_pattern":"^y"}]"#,
        r#"[{"name":"v2","version_pattern":"^x","launch":{"model_effort":"{model}"}}]"#,
        r#"[{"name":"v2","version_pattern":"^x","launch":{"model_effort":"{model}#{effort};x"}}]"#,
        r#"[{"name":"v2","version_pattern":"^x","launch":{"model_effort":"{model}#{other}{effort}"}}]"#,
        r#"[{"name":"v2","version_pattern":"^x","launch":{"model_args":["--m={unknown}"]}}]"#,
        r#"[{"name":"v2","version_pattern":"^x","launch":{"model_env":{"name":"PATH","json_key":"model"}}}]"#,
        r#"[{"name":"v2","version_pattern":"^x","launch":{"model_env":{"name":"MANY_AI_CLI_HUB_TOKEN","json_key":"model"}}}]"#,
        r#"[{"name":"v2","version_pattern":"^x","launch":{"model_env":{"name":"lower_case","json_key":"model"}}}]"#,
        r#"[{"name":"v2","version_pattern":"^x","launch":{"model_env":{"name":"SYNTHETIC_CONFIG","json_key":"a b"}}}]"#,
        r#"[{"name":"v2","version_pattern":"^x","models":{"list":{"args":["a;b"]}}}]"#,
        r#"[{"name":"v2","version_pattern":"^x","models":{"list":{"args":["models"],"timeout_seconds":601}}}]"#,
        r#"[{"name":"v2","version_pattern":"^x","login":{"args":["$(x)"]}}]"#,
    ] {
        let (_, errors) = check(bad);
        assert!(
            errors.iter().any(|f| f.starts_with("version_variants")),
            "{bad}: {errors:?}"
        );
    }
    let too_many = format!(
        "[{}]",
        (0..9)
            .map(|i| format!(r#"{{"name":"v{i}","version_pattern":"^x"}}"#))
            .collect::<Vec<_>>()
            .join(",")
    );
    assert!(!check(&too_many).1.is_empty());
}

#[test]
fn profile_folders_of_a_variant_are_decoded_and_bad_ones_are_refused() {
    use crate::profile::{registry::default_adapters, validation::validate_definition};
    let check = |profile: &str| {
        let raw = format!(
            r#"{{"schema_version":1,"id":"synthetic-tool","display_name":"Synthetic","launch":{{"executable":"synthetic","config_dir_env":"SYNTHETIC_DATA"}},"version_variants":[{{"name":"v2","version_pattern":"^synthetic v2","profile":{profile}}}]}}"#
        );
        let (def, diagnostics) = validate_definition(raw.as_bytes(), &default_adapters()).unwrap();
        let errors: Vec<String> = diagnostics
            .iter()
            .filter(|d| d.severity.as_str() == "error")
            .map(|d| d.field.clone())
            .collect();
        (def, errors)
    };
    let good = r#"{"dirs":[{"env":"SYNTHETIC_CONFIG","dir":"config"},{"env":"SYNTHETIC_STATE","dir":"state"}],"service":{"dir":"config","folder":"synthetic","file":"service.json","port_field":"port","port_first":30000,"port_last":30009,"secret_field":"password","secret_bytes":32}}"#;
    let (def, errors) = check(good);
    assert!(errors.is_empty(), "{errors:?}");
    let profile = def.version_variants[0].profile.as_ref().unwrap();
    assert_eq!(profile.dirs.len(), 2);
    assert_eq!(profile.dirs[1].env, "SYNTHETIC_STATE");
    let service = profile.service.as_ref().unwrap();
    assert_eq!((service.port_first, service.port_last), (30000, 30009));
    assert_eq!(service.secret_bytes, 32);
    // No secret and no middle folder is fine too.
    let plain = r#"{"dirs":[{"env":"SYNTHETIC_CONFIG","dir":"config"}],"service":{"dir":"config","file":"service.json","port_field":"port","port_first":30000,"port_last":30000}}"#;
    assert!(check(plain).1.is_empty());
    // A second variable may name a folder inside one already named.
    let inner = r#"{"dirs":[{"env":"SYNTHETIC_CONFIG","dir":"config"},{"env":"SYNTHETIC_OWN","dir":"config","folder":"synthetic"}],"service":{"dir":"config","folder":"synthetic","file":"service.json","port_field":"port","port_first":30000,"port_last":30000}}"#;
    let (def, errors) = check(inner);
    assert!(errors.is_empty(), "{errors:?}");
    let own = &def.version_variants[0].profile.as_ref().unwrap().dirs[1];
    assert_eq!(
        (own.dir.as_str(), own.folder.as_str()),
        ("config", "synthetic")
    );

    let dirs = |dirs: &str| format!(r#"{{"dirs":{dirs}}}"#);
    let service = |service: &str| {
        format!(r#"{{"dirs":[{{"env":"SYNTHETIC_CONFIG","dir":"config"}}],"service":{service}}}"#)
    };
    let ok_service = |change: &str| {
        service(&format!(
            r#"{{"dir":"config","file":"service.json","port_field":"port","port_first":30000,"port_last":30009,{change}}}"#
        ))
    };
    for bad in [
        dirs(r#"[{"env":"lower","dir":"config"}]"#),
        dirs(r#"[{"env":"PATH","dir":"config"}]"#),
        dirs(r#"[{"env":"MANY_AI_CLI_SYNTHETIC","dir":"config"}]"#),
        // The profile folder variable itself cannot be moved again.
        dirs(r#"[{"env":"SYNTHETIC_DATA","dir":"config"}]"#),
        dirs(r#"[{"env":"SYNTHETIC_A","dir":"x"},{"env":"SYNTHETIC_A","dir":"y"}]"#),
        dirs(r#"[{"env":"SYNTHETIC_A","dir":"x"},{"env":"SYNTHETIC_B","dir":"x"}]"#),
        dirs(r#"[{"env":"SYNTHETIC_A","dir":"../escape"}]"#),
        dirs(r#"[{"env":"SYNTHETIC_A","dir":"a/b"}]"#),
        dirs(r#"[{"env":"SYNTHETIC_A","dir":"a\\b"}]"#),
        dirs(r#"[{"env":"SYNTHETIC_A","dir":"Config"}]"#),
        dirs(r#"[{"env":"SYNTHETIC_A","dir":"con"}]"#),
        dirs(r#"[{"env":"SYNTHETIC_A","dir":"lpt1.txt"}]"#),
        dirs(r#"[{"env":"SYNTHETIC_A","dir":"trailing."}]"#),
        dirs(r#"[{"env":"SYNTHETIC_A","dir":""}]"#),
        // The same folder with the same inner folder twice.
        dirs(
            r#"[{"env":"SYNTHETIC_A","dir":"x","folder":"y"},{"env":"SYNTHETIC_B","dir":"x","folder":"y"}]"#,
        ),
        dirs(r#"[{"env":"SYNTHETIC_A","dir":"x","folder":"../up"}]"#),
        dirs(r#"[{"env":"SYNTHETIC_A","dir":"x","folder":"a/b"}]"#),
        dirs(r#"[{"env":"SYNTHETIC_A","dir":"x","folder":"Upper"}]"#),
        dirs(r#"[{"env":"SYNTHETIC_A","dir":"x","folder":"aux"}]"#),
        service(
            r#"{"dir":"elsewhere","file":"service.json","port_field":"port","port_first":30000,"port_last":30009}"#,
        ),
        ok_service(r#""folder":"../up""#),
        service(
            r#"{"dir":"config","file":"x/service.json","port_field":"port","port_first":30000,"port_last":30009}"#,
        ),
        service(
            r#"{"dir":"config","file":"service.json","port_field":"","port_first":30000,"port_last":30009}"#,
        ),
        service(
            r#"{"dir":"config","file":"service.json","port_field":"port","port_first":80,"port_last":90}"#,
        ),
        service(
            r#"{"dir":"config","file":"service.json","port_field":"port","port_first":30009,"port_last":30000}"#,
        ),
        service(
            r#"{"dir":"config","file":"service.json","port_field":"port","port_first":30000,"port_last":70000}"#,
        ),
        ok_service(r#""secret_field":"port","secret_bytes":32"#),
        ok_service(r#""secret_field":"password","secret_bytes":8"#),
        ok_service(r#""secret_field":"password""#),
        ok_service(r#""secret_field":"a b","secret_bytes":32"#),
    ] {
        let (_, errors) = check(&bad);
        assert!(
            errors
                .iter()
                .any(|f| f.starts_with("version_variants[0].profile")),
            "{bad}: {errors:?}"
        );
    }
    let nine = format!(
        r#"{{"dirs":[{}]}}"#,
        (0..9)
            .map(|i| format!(r#"{{"env":"SYNTHETIC_{i}","dir":"d{i}"}}"#))
            .collect::<Vec<_>>()
            .join(",")
    );
    assert!(!check(&nine).1.is_empty());
}

#[test]
fn a_variant_status_check_is_decoded_and_bad_ones_are_refused() {
    use crate::profile::{registry::default_adapters, validation::validate_definition};
    let check = |status: &str| {
        let raw = format!(
            r#"{{"schema_version":1,"id":"synthetic-tool","display_name":"Synthetic","launch":{{"executable":"synthetic"}},"version_variants":[{{"name":"v2","version_pattern":"^synthetic v2","status":{status}}}]}}"#
        );
        let (def, diagnostics) = validate_definition(raw.as_bytes(), &default_adapters()).unwrap();
        let errors: Vec<String> = diagnostics
            .iter()
            .filter(|d| d.severity.as_str() == "error")
            .map(|d| d.field.clone())
            .collect();
        (def, errors)
    };
    let good = r#"{"args":["auth","list","--standalone"],"logged_out_phrases":["Not signed in"],"error_phrases":["ERROR","Unexpected"]}"#;
    let (def, errors) = check(good);
    assert!(errors.is_empty(), "{errors:?}");
    let status = def.version_variants[0].status.as_ref().unwrap();
    assert_eq!(status.args, ["auth", "list", "--standalone"]);
    assert_eq!(status.logged_out_phrases, ["Not signed in"]);
    assert_eq!(status.error_phrases, ["ERROR", "Unexpected"]);
    // Error phrases are optional.
    assert!(
        check(r#"{"args":["whoami"],"logged_out_phrases":["Not signed in"]}"#)
            .1
            .is_empty()
    );
    let nine = format!(
        r#"{{"args":["whoami"],"logged_out_phrases":["x"],"error_phrases":[{}]}}"#,
        (0..9)
            .map(|i| format!(r#""e{i}""#))
            .collect::<Vec<_>>()
            .join(",")
    );
    for bad in [
        r#"{"logged_out_phrases":["Not signed in"]}"#.to_owned(),
        r#"{"args":["whoami"]}"#.to_owned(),
        r#"{"args":["whoami"],"logged_out_phrases":[" "]}"#.to_owned(),
        r#"{"args":["whoami"],"logged_out_phrases":["a\u0007b"]}"#.to_owned(),
        r#"{"args":["$(whoami)"],"logged_out_phrases":["Not signed in"]}"#.to_owned(),
        r#"{"args":["whoami"],"logged_out_phrases":["Not signed in"],"error_phrases":[""]}"#
            .to_owned(),
        nine,
    ] {
        let (_, errors) = check(&bad);
        assert!(
            errors
                .iter()
                .any(|f| f.starts_with("version_variants[0].status")),
            "{bad}: {errors:?}"
        );
    }
}

/// OpenCode v2 withholds the person's own skills and global instructions with
/// one variable and one skill rule in the config environment, and stops its
/// background service to apply a changed setting; v1 declares nothing.
#[test]
fn opencode_v2_declares_how_a_profile_withholds() {
    let shipped = shipped();
    let v2 = select(&shipped.version_variants, Some("opencode v2.5.1")).unwrap();
    let withhold = v2.withhold.as_ref().unwrap();
    assert_eq!(
        withhold.env.iter().collect::<Vec<_>>(),
        [(&"OPENCODE_DISABLE_CLAUDE_CODE".to_owned(), &"1".to_owned())]
    );
    let config = withhold.config_env.as_ref().unwrap();
    assert_eq!(config.name, "OPENCODE_CONFIG_CONTENT");
    assert_eq!(config.json_key, "permissions");
    assert_eq!(
        serde_json::to_value(&config.append).unwrap(),
        serde_json::json!([{"action": "skill", "resource": "*", "effect": "deny"}])
    );
    assert_eq!(withhold.restart_args, ["service", "stop"]);
    // A session of its own server: never one another session started.
    assert_eq!(withhold.args, ["--standalone"]);
    assert_eq!(withhold.args_unless, ["--server", "--standalone"]);
    // It shares the variable the interactive model goes in.
    assert_eq!(
        v2.launch.as_ref().unwrap().model_env.as_ref().unwrap().name,
        config.name
    );
    assert!(select(&shipped.version_variants, Some("1.19.5")).is_none());
    assert!(crate::profile::declared::builtin_withholds("opencode"));
    for provider in ["claude", "codex", "grok", "copilot"] {
        assert!(
            !crate::profile::declared::builtin_withholds(provider),
            "{provider}"
        );
    }
}

/// The skill rule goes after everything the user set (the last matching rule
/// wins in OpenCode 2), with the rest of the user's object and the model kept;
/// a value that is not an object, or a key that is not a list, is refused
/// without echoing the value.
#[test]
fn withheld_entries_are_appended_to_the_users_own_object_or_refused() {
    let shipped = shipped();
    let v2 = select(&shipped.version_variants, Some("opencode v2.5.1")).unwrap();
    let withhold = v2.withhold.as_ref().unwrap();
    let rule = serde_json::json!({"action": "skill", "resource": "*", "effect": "deny"});
    let run = |existing: Option<&str>| {
        withhold_environment(withhold, |name| {
            (name == "OPENCODE_CONFIG_CONTENT")
                .then(|| existing.map(str::to_owned))
                .flatten()
        })
    };
    let config = |out: &[(String, String)]| -> serde_json::Value {
        let (_, value) = out
            .iter()
            .find(|(name, _)| name == "OPENCODE_CONFIG_CONTENT")
            .unwrap();
        serde_json::from_str(value).unwrap()
    };

    for empty in [None, Some(""), Some("  ")] {
        let out = run(empty).unwrap();
        assert!(
            out.iter()
                .any(|(n, v)| n == "OPENCODE_DISABLE_CLAUDE_CODE" && v == "1")
        );
        assert_eq!(config(&out), serde_json::json!({"permissions": [rule]}));
    }
    let out = run(Some(
        r#"{"model":"synthetic-plan/model-one#high","theme":"synthetic-theme","permissions":[{"action":"skill","resource":"synthetic-one","effect":"allow"}]}"#,
    ))
    .unwrap();
    assert_eq!(
        config(&out),
        serde_json::json!({
            "model": "synthetic-plan/model-one#high",
            "theme": "synthetic-theme",
            "permissions": [
                {"action": "skill", "resource": "synthetic-one", "effect": "allow"},
                rule,
            ],
        })
    );
    assert_eq!(
        config(&run(Some(r#"{"permissions":null}"#)).unwrap()),
        serde_json::json!({"permissions": [rule]})
    );
    for bad in [
        "synthetic-secret",
        r#"["synthetic-secret"]"#,
        r#""synthetic-secret""#,
        r#"{"permissions":{"synthetic-secret":"allow"}}"#,
        r#"{"permissions":"synthetic-secret"}"#,
    ] {
        let reason = run(Some(bad)).unwrap_err();
        assert!(reason.contains("OPENCODE_CONFIG_CONTENT"), "{reason}");
        assert!(!reason.contains("synthetic-secret"), "{reason}");
    }
}

#[test]
fn a_variant_withhold_is_decoded_and_bad_ones_are_refused() {
    use crate::profile::{registry::default_adapters, validation::validate_definition};
    let check = |withhold: &str| {
        let raw = format!(
            r#"{{"schema_version":1,"id":"synthetic-tool","display_name":"Synthetic","launch":{{"executable":"synthetic","config_dir_env":"SYNTHETIC_DATA"}},"version_variants":[{{"name":"v2","version_pattern":"^synthetic v2","profile":{{"dirs":[{{"env":"SYNTHETIC_CONFIG","dir":"config"}}]}},"withhold":{withhold}}}]}}"#
        );
        let (def, diagnostics) = validate_definition(raw.as_bytes(), &default_adapters()).unwrap();
        let errors: Vec<String> = diagnostics
            .iter()
            .filter(|d| d.severity.as_str() == "error")
            .map(|d| d.field.clone())
            .collect();
        (def, errors)
    };
    let good = r#"{"env":{"SYNTHETIC_NO_GLOBAL":"1"},"config_env":{"name":"SYNTHETIC_CONFIG_JSON","json_key":"rules","append":[{"kind":"skill","effect":"deny"}]},"restart_args":["service","stop"]}"#;
    let (def, errors) = check(good);
    assert!(errors.is_empty(), "{errors:?}");
    let withhold = def.version_variants[0].withhold.as_ref().unwrap();
    assert_eq!(withhold.env["SYNTHETIC_NO_GLOBAL"], "1");
    let config = withhold.config_env.as_ref().unwrap();
    assert_eq!(
        (config.name.as_str(), config.json_key.as_str()),
        ("SYNTHETIC_CONFIG_JSON", "rules")
    );
    assert_eq!(config.append[0]["effect"], "deny");
    assert_eq!(withhold.restart_args, ["service", "stop"]);
    assert!(withhold.args.is_empty() && withhold.args_unless.is_empty());
    let with_args = r#"{"env":{"SYNTHETIC_NO_GLOBAL":"1"},"args":["--own-server"],"args_unless":["--server","--own-server"]}"#;
    let (def, errors) = check(with_args);
    assert!(errors.is_empty(), "{errors:?}");
    let withhold = def.version_variants[0].withhold.as_ref().unwrap();
    assert_eq!(withhold.args, ["--own-server"]);
    assert_eq!(withhold.args_unless, ["--server", "--own-server"]);
    // Either part alone is enough, and the restart is optional.
    assert!(check(r#"{"env":{"SYNTHETIC_NO_GLOBAL":"1"}}"#).1.is_empty());
    assert!(
        check(r#"{"config_env":{"name":"SYNTHETIC_CONFIG_JSON","json_key":"rules","append":[{"kind":"skill"}]}}"#)
            .1
            .is_empty()
    );
    let config_env = |body: &str| format!(r#"{{"config_env":{body}}}"#);
    for bad in [
        // Nothing withheld.
        "{}".to_owned(),
        r#"{"restart_args":["service","stop"]}"#.to_owned(),
        // Variables that are not names, that the Hub uses, or that move a
        // profile folder.
        r#"{"env":{"lower":"1"}}"#.to_owned(),
        r#"{"env":{"PATH":"1"}}"#.to_owned(),
        r#"{"env":{"MANY_AI_CLI_SYNTHETIC":"1"}}"#.to_owned(),
        r#"{"env":{"SYNTHETIC_DATA":"1"}}"#.to_owned(),
        r#"{"env":{"SYNTHETIC_CONFIG":"1"}}"#.to_owned(),
        r#"{"env":{"SYNTHETIC_NO_GLOBAL":"a\u0007b"}}"#.to_owned(),
        config_env(r#"{"name":"SYNTHETIC_DATA","json_key":"rules","append":[{"kind":"skill"}]}"#),
        config_env(r#"{"name":"SYNTHETIC_JSON","json_key":"","append":[{"kind":"skill"}]}"#),
        config_env(r#"{"name":"SYNTHETIC_JSON","json_key":"a b","append":[{"kind":"skill"}]}"#),
        config_env(r#"{"name":"SYNTHETIC_JSON","json_key":"rules","append":[]}"#),
        config_env(r#"{"name":"SYNTHETIC_JSON","json_key":"rules","append":[{}]}"#),
        config_env(r#"{"name":"SYNTHETIC_JSON","json_key":"rules","append":[{"a b":"x"}]}"#),
        r#"{"env":{"SYNTHETIC_JSON":"1"},"config_env":{"name":"SYNTHETIC_JSON","json_key":"rules","append":[{"kind":"skill"}]}}"#.to_owned(),
        r#"{"env":{"SYNTHETIC_NO_GLOBAL":"1"},"restart_args":["$(whoami)"]}"#.to_owned(),
        r#"{"env":{"SYNTHETIC_NO_GLOBAL":"1"},"args":["$(whoami)"]}"#.to_owned(),
        r#"{"env":{"SYNTHETIC_NO_GLOBAL":"1"},"args":["--own"],"args_unless":["$(whoami)"]}"#.to_owned(),
        // `args_unless` alone changes nothing.
        r#"{"env":{"SYNTHETIC_NO_GLOBAL":"1"},"args_unless":["--server"]}"#.to_owned(),
        format!(
            r#"{{"env":{{"SYNTHETIC_NO_GLOBAL":"1"}},"args":[{}]}}"#,
            (0..9).map(|i| format!(r#""--a{i}""#)).collect::<Vec<_>>().join(",")
        ),
    ] {
        let (_, errors) = check(&bad);
        assert!(
            errors
                .iter()
                .any(|f| f.starts_with("version_variants[0].withhold")),
            "{bad}: {errors:?}"
        );
    }
}

#[tokio::test]
async fn detection_runs_the_version_command_once_per_unchanged_executable() {
    let root = tempfile::tempdir().unwrap();
    let cli = root.path().join("synthetic-cli");
    std::fs::write(&cli, b"synthetic").unwrap();
    let cache = VersionCache::at(root.path().join("tmp"));
    let runs = std::sync::atomic::AtomicUsize::new(0);
    let run = || async {
        runs.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Some(b"opencode v2.5.1\n".to_vec())
    };
    let first = detect(Some(&cache), stamp(&cli), run).await;
    assert_eq!(first.as_deref(), Some("opencode v2.5.1"));
    let second = detect(Some(&cache), stamp(&cli), || async {
        runs.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Some(b"never read".to_vec())
    })
    .await;
    assert_eq!(second.as_deref(), Some("opencode v2.5.1"));
    assert_eq!(runs.load(std::sync::atomic::Ordering::SeqCst), 1);
    // A failed or empty answer is unknown and is not cached.
    let other = root.path().join("other-cli");
    std::fs::write(&other, b"other").unwrap();
    assert_eq!(
        detect(Some(&cache), stamp(&other), || async { None }).await,
        None
    );
    assert_eq!(
        detect(Some(&cache), stamp(&other), || async {
            Some(b"\n".to_vec())
        })
        .await,
        None
    );
    assert_eq!(cache.lookup(&stamp(&other).unwrap()), None);
}

#[test]
fn only_a_line_naming_an_old_major_version_is_old() {
    for line in ["1.19.5", "opencode v1.19.5", "v0.9.2", "  opencode 1.2.3  "] {
        assert!(names_an_old_version(line), "{line}");
    }
    for line in [
        "",
        "opencode",
        "nightly-build",
        "2.0.1",
        "opencode v2.5.1",
        "v10.1.0",
        "1",
        "1.x",
    ] {
        assert!(!names_an_old_version(line), "{line}");
    }
}
