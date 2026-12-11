//! Synthetic folders only: a trial runtime root, a synthetic home and profile
//! folders the test creates. No real OpenCode settings, data or service file
//! is read, and no CLI is started.
use super::*;
use crate::{
    config::SubscriptionProfile, profile::subscriptions::SubscriptionLauncher,
    proto::provider::VariantProfileDefinition,
};
use std::path::PathBuf;

const PROVIDER: &str = "opencode";

/// The temporary folder is the last field: fields drop in order, and it is
/// removed after everything that may point into it.
struct Fixture {
    paths: RuntimePaths,
    home: PathBuf,
    cfg: Config,
    _root: tempfile::TempDir,
}
fn fixture(ids: &[&str]) -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let installed = root.path().join("installed-unused");
    std::fs::create_dir(&installed).unwrap();
    let trial = root.path().join("trial");
    std::fs::create_dir(&trial).unwrap();
    let paths = RuntimePaths::trial(&trial, 49179, &installed).unwrap();
    let home = paths.root().join("vendor-home");
    std::fs::create_dir(&home).unwrap();
    let mut cfg = Config::defaults(&paths);
    cfg.subscriptions.insert(
        PROVIDER.into(),
        ids.iter()
            .map(|id| SubscriptionProfile {
                id: (*id).into(),
                ..Default::default()
            })
            .collect(),
    );
    Fixture {
        paths,
        home,
        cfg,
        _root: root,
    }
}
impl Fixture {
    /// The environment the Hub gives a session of profile `id` (this also
    /// creates the profile folder, as a launch does).
    fn session(&self, id: &str) -> Vec<String> {
        SubscriptionLauncher::new(
            self.paths.clone(),
            self.home.clone(),
            self.paths.root().into(),
        )
        .launch(&self.cfg, PROVIDER, id, &[])
        .unwrap()
        .0
    }
    fn folder(&self, id: &str) -> PathBuf {
        profile_environment(&self.paths, &self.home, &self.cfg, PROVIDER, id)
            .unwrap()
            .1
    }
    fn prepare(
        &self,
        environment: &[String],
        profile: &VariantProfileDefinition,
    ) -> io::Result<Vec<(String, String)>> {
        variant_environment(
            &self.paths,
            &self.home,
            &self.cfg,
            PROVIDER,
            environment,
            profile,
        )
    }
}
/// The shipped OpenCode v2 declaration.
fn shipped_v2() -> VariantProfileDefinition {
    let def = crate::profile::declared::builtin(PROVIDER).unwrap();
    crate::profile::version_variant::select(&def.version_variants, Some("opencode v2.5.1"))
        .and_then(|variant| variant.profile.clone())
        .expect("v2 declares its profile folders")
}
fn service_file(folder: &Path) -> PathBuf {
    folder.join("config").join("opencode").join("service.json")
}
fn read_service(folder: &Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(service_file(folder)).unwrap()).unwrap()
}
fn secret_of(folder: &Path) -> String {
    read_service(folder)["password"]
        .as_str()
        .unwrap()
        .to_owned()
}
fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn the_shipped_v2_declaration_names_its_folders_and_a_service_file() {
    let profile = shipped_v2();
    let dirs: Vec<(&str, &str, &str)> = profile
        .dirs
        .iter()
        .map(|d| (d.env.as_str(), d.dir.as_str(), d.folder.as_str()))
        .collect();
    // OpenCode 2 reads its settings (the service file too) from
    // `OPENCODE_CONFIG_DIR` instead of `<XDG_CONFIG_HOME>/opencode` when that
    // is set, so both name the same folder.
    assert_eq!(
        dirs,
        [
            ("XDG_CONFIG_HOME", "config", ""),
            ("OPENCODE_CONFIG_DIR", "config", "opencode"),
            ("XDG_STATE_HOME", "state", "")
        ]
    );
    let service = profile.service.unwrap();
    assert_eq!(
        (
            service.dir.as_str(),
            service.folder.as_str(),
            service.file.as_str()
        ),
        ("config", "opencode", "service.json")
    );
    assert_eq!(service.port_field, "port");
    // Never OpenCode's own default port (28894 on Windows, 49374 elsewhere),
    // and below the usual ephemeral port ranges.
    assert_eq!((service.port_first, service.port_last), (28895, 28994));
    assert_eq!(service.secret_field, "password");
    assert_eq!(service.secret_bytes, 32);
}

#[test]
fn a_v2_profile_session_gets_empty_folders_of_its_own_and_a_service_file() {
    let f = fixture(&["work"]);
    // The person's own settings, with a provider key: never carried over.
    let own = f.home.join(".config").join("opencode");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(
        own.join("opencode.json"),
        r#"{"provider":{"synthetic":{"options":{"apiKey":"synthetic-not-a-key"}}}}"#,
    )
    .unwrap();
    std::fs::write(own.join("service.json"), r#"{"port":28894}"#).unwrap();
    let env = f.session("work");
    let folder = f.folder("work");
    let out = f.prepare(&env, &shipped_v2()).unwrap();
    assert_eq!(
        out,
        [
            (
                "XDG_CONFIG_HOME".to_owned(),
                folder.join("config").to_string_lossy().into_owned()
            ),
            (
                "OPENCODE_CONFIG_DIR".to_owned(),
                folder
                    .join("config")
                    .join("opencode")
                    .to_string_lossy()
                    .into_owned()
            ),
            (
                "XDG_STATE_HOME".to_owned(),
                folder.join("state").to_string_lossy().into_owned()
            ),
        ]
    );
    // The data folder (XDG_DATA_HOME) is the profile folder itself, as before.
    assert!(env.contains(&format!("XDG_DATA_HOME={}", folder.to_string_lossy())));
    // The settings folder holds the service file only; the state folder nothing.
    assert_eq!(entries(&folder), ["config", "state"]);
    assert_eq!(entries(&folder.join("config")), ["opencode"]);
    assert_eq!(
        entries(&folder.join("config").join("opencode")),
        ["service.json"]
    );
    assert!(entries(&folder.join("state")).is_empty());
    let text = std::fs::read_to_string(service_file(&folder)).unwrap();
    assert!(!text.contains("synthetic-not-a-key"));
    let service = read_service(&folder);
    let keys: Vec<&String> = service.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["password", "port"]);
    assert_eq!(service["port"], 28895);
    let secret = secret_of(&folder);
    assert_eq!(secret.len(), 43);
    assert!(
        secret
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    );
    assert_eq!(URL_SAFE_NO_PAD.decode(&secret).unwrap().len(), 32);
    // The secret is in the file only, never in what goes back to the launch.
    assert!(!format!("{out:?}").contains(&secret));
    // A second launch leaves the file exactly as it was.
    let before = std::fs::read(service_file(&folder)).unwrap();
    assert_eq!(f.prepare(&env, &shipped_v2()).unwrap(), out);
    assert_eq!(std::fs::read(service_file(&folder)).unwrap(), before);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&service_file(&folder)), 0o600);
        for dir in ["config", "state"] {
            assert_eq!(mode(&folder.join(dir)), 0o700, "{dir}");
        }
    }
}

#[test]
fn each_profile_gets_a_port_no_other_profile_uses_and_an_existing_file_is_kept() {
    let f = fixture(&["work", "play", "third"]);
    // `play` already has a service file (OpenCode or the person wrote it): it
    // is never touched, and its port is taken.
    let play = f.session("play");
    let play_folder = f.folder("play");
    std::fs::create_dir_all(service_file(&play_folder).parent().unwrap()).unwrap();
    let written =
        br#"{"port":28895,"password":"synthetic-existing-secret","hostname":"127.0.0.1"}"#;
    std::fs::write(service_file(&play_folder), written).unwrap();

    f.prepare(&f.session("work"), &shipped_v2()).unwrap();
    assert_eq!(read_service(&f.folder("work"))["port"], 28896);
    f.prepare(&f.session("third"), &shipped_v2()).unwrap();
    assert_eq!(read_service(&f.folder("third"))["port"], 28897);
    f.prepare(&play, &shipped_v2()).unwrap();
    assert_eq!(std::fs::read(service_file(&play_folder)).unwrap(), written);
    assert_ne!(secret_of(&f.folder("work")), secret_of(&f.folder("third")));
}

#[test]
fn first_launches_at_the_same_time_never_pick_the_same_port() {
    let ids: Vec<String> = (0..6).map(|i| format!("profile-{i}")).collect();
    let f = fixture(&ids.iter().map(String::as_str).collect::<Vec<_>>());
    let sessions: Vec<Vec<String>> = ids.iter().map(|id| f.session(id)).collect();
    let profile = shipped_v2();
    std::thread::scope(|scope| {
        for env in &sessions {
            let (f, profile) = (&f, &profile);
            scope.spawn(move || f.prepare(env, profile).unwrap());
        }
    });
    let mut ports: Vec<i64> = ids
        .iter()
        .map(|id| read_service(&f.folder(id))["port"].as_i64().unwrap())
        .collect();
    ports.sort();
    assert_eq!(ports, (28895..28901).collect::<Vec<_>>());
}

#[test]
fn a_launch_without_a_profile_of_this_provider_is_not_changed() {
    let f = fixture(&["work"]);
    let folder = f.folder("work");
    let profile = shipped_v2();
    let lock = f.paths.resource(Resource::Temporary).join(SERVICE_LOCK);
    let foreign = format!("XDG_DATA_HOME={}", folder.to_string_lossy());
    for environment in [
        // No profile.
        vec![],
        vec!["XDG_DATA_HOME=synthetic-elsewhere".to_owned()],
        // A profile id inherited from another provider's session, or one
        // this provider does not have.
        vec![format!("{SUBSCRIPTION_ID_ENV}=absent"), foreign.clone()],
        vec![format!("{SUBSCRIPTION_ID_ENV}= "), foreign.clone()],
        // The profile's id with a data folder that is not the profile's.
        vec![
            format!("{SUBSCRIPTION_ID_ENV}=work"),
            "XDG_DATA_HOME=synthetic-elsewhere".to_owned(),
        ],
        vec![format!("{SUBSCRIPTION_ID_ENV}=work")],
    ] {
        assert!(
            f.prepare(&environment, &profile).unwrap().is_empty(),
            "{environment:?}"
        );
    }
    assert!(!folder.exists());
    assert!(!lock.exists());
    // A provider without subscription profiles, and a variant without folders.
    let env = f.session("work");
    assert!(
        variant_environment(&f.paths, &f.home, &f.cfg, "copilot", &env, &profile)
            .unwrap()
            .is_empty()
    );
    assert!(
        f.prepare(&env, &VariantProfileDefinition::default())
            .unwrap()
            .is_empty()
    );
    assert!(entries(&folder).is_empty());
    assert!(!lock.exists());
}

#[test]
fn a_full_port_range_stops_the_launch_without_writing_or_naming_a_secret() {
    let f = fixture(&["a", "b", "c"]);
    let mut profile = shipped_v2();
    let service = profile.service.as_mut().unwrap();
    service.port_last = service.port_first + 1;
    for id in ["a", "b"] {
        f.prepare(&f.session(id), &profile).unwrap();
    }
    let secrets = [secret_of(&f.folder("a")), secret_of(&f.folder("b"))];
    let error = f.prepare(&f.session("c"), &profile).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AddrInUse);
    let text = format!("{error} {error:?}");
    assert!(secrets.iter().all(|secret| !text.contains(secret.as_str())));
    assert!(!service_file(&f.folder("c")).exists());
}

#[test]
fn unsafe_folder_names_are_refused_before_anything_is_created() {
    let f = fixture(&["work"]);
    let env = f.session("work");
    let folder = f.folder("work");
    let mut cases = Vec::new();
    for dir in ["../escape", "a/b", "a\\b", "..", ".", "Config", "con", ""] {
        let mut bad = shipped_v2();
        bad.dirs[0].dir = dir.into();
        cases.push(bad);
    }
    for inner in ["../escape", "a/b", "a\\b", "..", ".", "Opencode", "nul"] {
        let mut bad = shipped_v2();
        bad.dirs[1].folder = inner.into();
        cases.push(bad);
    }
    for file in ["..", "x/service.json", "nul"] {
        let mut bad = shipped_v2();
        bad.service.as_mut().unwrap().file = file.into();
        cases.push(bad);
    }
    let mut bad = shipped_v2();
    bad.service.as_mut().unwrap().dir = "elsewhere".into();
    cases.push(bad);
    let mut bad = shipped_v2();
    bad.service.as_mut().unwrap().secret_bytes = 4;
    cases.push(bad);
    for bad in &cases {
        assert!(f.prepare(&env, bad).is_err());
    }
    assert!(entries(&folder).is_empty());
}
