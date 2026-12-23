use super::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
#[test]
fn body_limit_is_json_prefix_eof_instead_of_oversize_rejection() {
    let cap = 256 * 1024;
    let mut complete = br#"{"anthropic":[{"id":"synthetic"}]}"#.to_vec();
    complete.resize(cap, b' ');
    complete.extend_from_slice(b"ignored invalid tail");
    let mut prefix = Vec::new();
    assert!(append_prefix(&mut prefix, &complete, cap));
    assert_eq!(prefix.len(), cap);
    assert_eq!(
        parsers::defaults(&prefix).unwrap()["anthropic"][0].id,
        "synthetic"
    );
    let mut incomplete = br#"{"anthropic":[{"id":""#.to_vec();
    incomplete.resize(cap + 16, b'x');
    incomplete.extend_from_slice(br#""}]}"#);
    let mut prefix = Vec::new();
    for chunk in incomplete.chunks(97) {
        if append_prefix(&mut prefix, chunk, cap) {
            break;
        }
    }
    assert_eq!(prefix.len(), cap);
    assert!(parsers::defaults(&prefix).is_err());
}
struct Fake {
    defaults: AtomicUsize,
    native: AtomicUsize,
    failed: AtomicBool,
}
struct GatedIo {
    delegate: Arc<Fake>,
    pause: AtomicBool,
    entered: tokio::sync::Notify,
    release: tokio::sync::Semaphore,
    requests: AtomicUsize,
}
impl GatedIo {
    fn new(delegate: Arc<Fake>) -> Arc<Self> {
        Arc::new(Self {
            delegate,
            pause: AtomicBool::new(true),
            entered: tokio::sync::Notify::new(),
            release: tokio::sync::Semaphore::new(0),
            requests: AtomicUsize::new(0),
        })
    }
    async fn models(&self) -> io::Result<Vec<Model>> {
        let sequence = self.requests.fetch_add(1, Ordering::SeqCst) + 1;
        if self.pause.load(Ordering::SeqCst) {
            self.entered.notify_one();
            self.release.acquire().await.unwrap().forget();
        }
        Ok(vec![model(&format!("observed-{sequence}"))])
    }
}
impl CatalogIo for GatedIo {
    fn invalidate_local(&self) -> CoreFuture<'_, io::Result<()>> {
        self.delegate.invalidate_local()
    }
    fn defaults<'a>(
        &'a self,
        source: &'a str,
    ) -> CoreFuture<'a, io::Result<BTreeMap<String, Vec<Model>>>> {
        self.delegate.defaults(source)
    }
    fn native<'a>(
        &'a self,
        provider: &'a str,
        force: bool,
    ) -> CoreFuture<'a, io::Result<Vec<Model>>> {
        if provider == "cursor-agent" {
            Box::pin(self.models())
        } else {
            self.delegate.native(provider, force)
        }
    }
    fn local<'a>(
        &'a self,
        config: &'a Config,
        kind: super::super::model_cache::LocalCatalog,
        force: bool,
        cancel: &'a Cancellation,
    ) -> CoreFuture<'a, io::Result<ObservedModels>> {
        self.delegate.local(config, kind, force, cancel)
    }
}
#[tokio::test]
async fn concurrent_catalog_requests_share_real_gated_native_fetch_without_whole_request_lock() {
    let (_root, config, delegate, _owner) = fixture();
    let io = GatedIo::new(delegate.clone());
    let owner = Arc::new(ModelsCatalog::new(config, io.clone()));
    let first = {
        let owner = owner.clone();
        tokio::spawn(async move {
            owner
                .response(false, &Cancellation::default())
                .await
                .unwrap()
        })
    };
    io.entered.notified().await;
    let cancel = Cancellation::default();
    let second = owner.response(false, &cancel);
    tokio::pin!(second);
    assert!(futures_util::poll!(&mut second).is_pending());
    assert_eq!(delegate.defaults.load(Ordering::SeqCst), 1);
    assert_eq!(io.requests.load(Ordering::SeqCst), 1);
    assert!(owner.cursor.state.lock().unwrap().flight.is_some());
    io.release.add_permits(1);
    let first = first.await.unwrap();
    let second = second.await.unwrap();
    assert_eq!(first.groups[3].models, second.groups[3].models);
    assert_eq!(io.requests.load(Ordering::SeqCst), 1);
}
#[tokio::test]
async fn native_fresh_hit_does_not_wait_for_refresh_and_detached_old_generation_cannot_overwrite_new()
 {
    let (_root, _config, delegate, _owner) = fixture();
    let io = GatedIo::new(delegate);
    io.pause.store(false, Ordering::SeqCst);
    let cache = Arc::new(Cache::new(600, 180, FlightMode::GenerationDetach));
    let initial = cache
        .get(Vec::new(), false, false, io.native("cursor-agent", false))
        .await;
    assert_eq!(initial.value[0].id, "observed-1");
    io.pause.store(true, Ordering::SeqCst);
    let old = {
        let cache = cache.clone();
        let io = io.clone();
        tokio::spawn(async move {
            cache
                .get(Vec::new(), true, false, io.native("cursor-agent", true))
                .await
        })
    };
    io.entered.notified().await;
    // Fresh cached reads do not consume or wait for the actual refresh future.
    let hit = cache
        .get(Vec::new(), false, false, async {
            panic!("fresh hit must not fetch")
        })
        .await;
    assert_eq!(hit.value[0].id, "observed-1");
    cache.invalidate();
    io.pause.store(false, Ordering::SeqCst);
    let latest = cache
        .get(Vec::new(), true, false, io.native("cursor-agent", true))
        .await;
    assert_eq!(latest.value[0].id, "observed-3");
    io.release.add_permits(1);
    assert_eq!(old.await.unwrap().value[0].id, "observed-2");
    assert_eq!(
        cache
            .get(Vec::new(), false, false, async {
                panic!("current generation cached")
            })
            .await
            .value[0]
            .id,
        "observed-3"
    );
}
fn model(id: &str) -> Model {
    Model {
        id: id.into(),
        label: id.into(),
        ..Default::default()
    }
}
impl CatalogIo for Fake {
    fn invalidate_local(&self) -> CoreFuture<'_, io::Result<()>> {
        Box::pin(async { Ok(()) })
    }
    fn defaults<'a>(
        &'a self,
        _: &'a str,
    ) -> CoreFuture<'a, io::Result<BTreeMap<String, Vec<Model>>>> {
        Box::pin(async move {
            self.defaults.fetch_add(1, Ordering::SeqCst);
            if self.failed.load(Ordering::SeqCst) {
                return Err(io::Error::other("synthetic failure"));
            }
            Ok([
                ("anthropic", "a"),
                ("openai", "b"),
                ("copilot", "c"),
                ("grok", "remote-grok"),
            ]
            .into_iter()
            .map(|(key, id)| (key.into(), vec![model(id)]))
            .collect())
        })
    }
    fn native<'a>(&'a self, provider: &'a str, _: bool) -> CoreFuture<'a, io::Result<Vec<Model>>> {
        Box::pin(async move {
            self.native.fetch_add(1, Ordering::SeqCst);
            if provider == "grok" {
                Err(io::Error::other("synthetic absent native"))
            } else {
                Ok(vec![model(provider)])
            }
        })
    }
    fn local<'a>(
        &'a self,
        _: &'a Config,
        kind: super::super::model_cache::LocalCatalog,
        _: bool,
        _: &'a Cancellation,
    ) -> CoreFuture<'a, io::Result<ObservedModels>> {
        Box::pin(async move {
            let models = match kind {
                super::super::model_cache::LocalCatalog::Ollama => vec![
                    Model {
                        remote_host: "synthetic-cloud".into(),
                        ..model("cloud-alias")
                    },
                    model("local"),
                ],
                super::super::model_cache::LocalCatalog::LmStudio => vec![model("lm")],
            };
            Ok(ObservedModels {
                models,
                at: Timestamp::now(),
                failed: false,
            })
        })
    }
}
fn fixture() -> (
    tempfile::TempDir,
    Arc<ConfigStore>,
    Arc<Fake>,
    ModelsCatalog,
) {
    let root = tempfile::tempdir().unwrap();
    let runtime = root.path().join("runtime");
    std::fs::create_dir(&runtime).unwrap();
    let paths = RuntimePaths::trial(&runtime, 49236, &root.path().join("installed")).unwrap();
    let mut config = Config::default();
    config.local_models = vec![
        crate::config::LocalModel {
            id: "local".into(),
            label: "Configured label".into(),
        },
        crate::config::LocalModel {
            id: "manual".into(),
            label: String::new(),
        },
    ];
    let config = Arc::new(ConfigStore::new(paths, config).unwrap());
    let fake = Arc::new(Fake {
        defaults: AtomicUsize::new(0),
        native: AtomicUsize::new(0),
        failed: AtomicBool::new(false),
    });
    let owner = ModelsCatalog::new(config.clone(), fake.clone());
    (root, config, fake, owner)
}
#[tokio::test(start_paused = true)]
async fn full_catalog_has_source_order_labels_fallback_routes_and_keyed_ttls() {
    let (_root, _config, fake, owner) = fixture();
    let cancel = Cancellation::default();
    let result = owner.response(false, &cancel).await.unwrap();
    assert_eq!(
        result
            .groups
            .iter()
            .map(|group| group.label.as_str())
            .collect::<Vec<_>>(),
        [
            "Anthropic",
            "OpenAI",
            "GitHub Copilot",
            "Cursor Agent",
            "Grok Build",
            "OpenCode",
            "Ollama Cloud",
            "Ollama Local",
            "LM Studio"
        ]
    );
    assert_eq!(
        result.groups[7]
            .models
            .iter()
            .map(|model| (model.id.as_str(), model.label.as_str()))
            .collect::<Vec<_>>(),
        [("local", "Configured label"), ("manual", "manual")]
    );
    assert!(result.sources["grok"].starts_with("grok models (fallback: "));
    assert!(!result.cached_at.is_empty());
    owner.response(false, &cancel).await.unwrap();
    assert_eq!(fake.defaults.load(Ordering::SeqCst), 1);
    assert_eq!(fake.native.load(Ordering::SeqCst), 3);
    tokio::time::advance(Duration::from_secs(181)).await;
    owner.response(false, &cancel).await.unwrap();
    assert_eq!(fake.native.load(Ordering::SeqCst), 4);
    owner.response(true, &cancel).await.unwrap();
    assert_eq!(fake.defaults.load(Ordering::SeqCst), 2);
    assert_eq!(fake.native.load(Ordering::SeqCst), 7);
}
#[tokio::test(start_paused = true)]
async fn remote_failure_keeps_last_actual_value_until_force_discards_it() {
    let (_root, _config, fake, owner) = fixture();
    let cancel = Cancellation::default();
    owner.response(false, &cancel).await.unwrap();
    fake.failed.store(true, Ordering::SeqCst);
    tokio::time::advance(Duration::from_secs(86401)).await;
    let stale = owner.response(false, &cancel).await.unwrap();
    assert_eq!(stale.groups[0].models[0].id, "a");
    owner.response(false, &cancel).await.unwrap();
    assert_eq!(fake.defaults.load(Ordering::SeqCst), 2);
    let forced = owner.response(true, &cancel).await.unwrap();
    assert!(forced.groups[0].models.is_empty());
    assert!(forced.groups[1].models.is_empty());
    assert!(!forced.groups.iter().any(|group| group.provider == "grok"));
    assert_eq!(fake.defaults.load(Ordering::SeqCst), 3);
}
#[test]
fn native_parsers_retain_source_order_and_reject_unsafe_ids() {
    assert_eq!(
        parsers::native(
            b"\x1b[32m* auto - Automatic\x1b[0m\nopus-4.1\nopus-4.1\nHeader text\n",
            "cursor-agent"
        )
        .unwrap()
        .iter()
        .map(|model| model.id.as_str())
        .collect::<Vec<_>>(),
        ["auto", "opus-4.1"]
    );
    assert_eq!(
        parsers::native(b"grok-4-fast\nclaude\n", "grok").unwrap()[0].label,
        "Grok 4-fast"
    );
    let parsed = parsers::native(
        br#"opencode/first
{"id":"first","name":"First Model","status":"active"}
opencode/deleted
{"id":"deleted","status":"deprecated"}
opencode/last
"#,
        "opencode",
    )
    .unwrap();
    assert_eq!(
        parsed
            .iter()
            .map(|model| model.id.as_str())
            .collect::<Vec<_>>(),
        ["opencode/first", "opencode/last"]
    );
    assert!(parsers::defaults(br#"{"anthropic":[{"id":7}]}"#).is_err());
}
/// OpenCode v2 prints every provider's models, one `provider/model` line each,
/// with no details; v1's `opencode/<id>` lines and their JSON keep working.
#[test]
fn opencode_v2_model_lines_of_any_provider_are_read() {
    let parsed = parsers::native(
        b"synthetic-plan/model-one\nopencode/sample-model\nother.provider/deep/model-two\n\
          synthetic-plan/model-one\nnot a model line\nhttps://example.invalid/list\n",
        "opencode",
    )
    .unwrap();
    assert_eq!(
        parsed
            .iter()
            .map(|model| (model.id.as_str(), model.label.as_str()))
            .collect::<Vec<_>>(),
        [
            ("synthetic-plan/model-one", "Model One (synthetic-plan)"),
            ("opencode/sample-model", "Sample Model"),
            (
                "other.provider/deep/model-two",
                "Deep Model Two (other.provider)"
            ),
        ]
    );
    // v1 output mixed with a v2-style line: both are kept, in order.
    let mixed = parsers::native(
        br#"opencode/first
{"id":"first","name":"First Model","status":"active"}
synthetic-plan/model-one
"#,
        "opencode",
    )
    .unwrap();
    assert_eq!(
        mixed.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        ["opencode/first", "synthetic-plan/model-one"]
    );
}
#[test]
fn the_model_list_command_follows_the_installed_version() {
    let declared = crate::profile::declared::builtin("opencode").unwrap();
    let v1 = list_definition(&declared, Some("1.19.5")).unwrap();
    assert_eq!(v1.args, ["models", "opencode", "--verbose"]);
    assert_eq!(v1.refresh_args, ["--refresh"]);
    assert_eq!(list_definition(&declared, None).unwrap().args, v1.args);
    assert_eq!(
        list_definition(&declared, Some("garbage")).unwrap().args,
        v1.args
    );
    let v2 = list_definition(&declared, Some("opencode v2.5.1")).unwrap();
    assert_eq!(v2.args, ["models"]);
    assert!(v2.refresh_args.is_empty());
    // A provider without variants is unaffected by any version text.
    let grok = crate::profile::declared::builtin("grok").unwrap();
    assert_eq!(
        list_definition(&grok, Some("opencode v2.5.1"))
            .unwrap()
            .args,
        ["models"]
    );
}
#[test]
fn audit_u7_b1_the_shown_list_command_is_the_one_the_hub_runs() {
    use crate::profile::{declared, registry};
    let shipped = native_command_text("grok");
    assert!(shipped.starts_with("grok "), "{shipped}");
    // An override of the built-in's executable does not change what the Hub
    // runs to read the list (the provider id on PATH), so the text keeps it.
    let mut overridden = registry::embedded_definitions()
        .unwrap()
        .into_iter()
        .find(|d| d.id == "grok")
        .unwrap();
    overridden.launch.as_mut().unwrap().executable = "synthetic-grok-override".into();
    let _registry = declared::install_test_registry(registry::Registry::build(
        crate::proto::provider::Layers {
            embedded: Some(registry::embedded_definitions().unwrap()),
            overrides: Some(vec![overridden]),
            ..Default::default()
        },
        &registry::default_adapters(),
    ));
    assert_eq!(
        declared::declared("grok")
            .and_then(|d| d.launch)
            .map(|l| l.executable)
            .as_deref(),
        Some("synthetic-grok-override")
    );
    assert_eq!(native_command_text("grok"), shipped);
}
/// The native catalog runs a declared model list command, never the one of a
/// provider that only a person drives (declared `human_only`, or ACP). The
/// executables are synthetic files that the recording runner never starts.
#[tokio::test]
async fn the_native_catalog_never_runs_a_person_only_provider() {
    use crate::hub::cli_version::{
        CliVersionCommand, CliVersionExecutor, CliVersionFailure, CliVersionProcessOutput,
    };
    use crate::profile::{declared, registry};
    use crate::proto::provider::{
        Definition, LaunchDefinition, Layers, ModelListDefinition, ModelsDefinition,
    };
    #[derive(Default)]
    struct Recording(Mutex<Vec<String>>);
    impl CliVersionExecutor for Recording {
        fn execute(
            &self,
            command: CliVersionCommand,
        ) -> CoreFuture<'_, Result<CliVersionProcessOutput, CliVersionFailure>> {
            self.0.lock().unwrap().push(command.executable);
            Box::pin(async {
                Ok(CliVersionProcessOutput {
                    output: b"synthetic-model\n".to_vec(),
                    ..Default::default()
                })
            })
        }
    }
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("runtime");
    let installed = temp.path().join("installed");
    let bin = temp.path().join("bin");
    for dir in [&root, &installed, &bin] {
        std::fs::create_dir(dir).unwrap();
    }
    let paths = RuntimePaths::trial(&root, 49375, &installed).unwrap();
    let definition = |id: &str| Definition {
        schema_version: 1,
        id: id.into(),
        display_name: id.into(),
        launch: Some(LaunchDefinition {
            executable: id.into(),
            ..Default::default()
        }),
        models: Some(ModelsDefinition {
            list: Some(ModelListDefinition {
                args: vec!["models".into()],
                ..Default::default()
            }),
            ..Default::default()
        }),
        ..Default::default()
    };
    for id in ["synthetic-person", "synthetic-acp", "synthetic-plain"] {
        let file = if cfg!(windows) {
            format!("{id}.exe")
        } else {
            id.to_owned()
        };
        let path = bin.join(file);
        std::fs::write(&path, b"synthetic fixture; never executed").unwrap();
        // The PATH lookup on Unix takes only files with an execute bit.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    let _registry = declared::install_test_registry(registry::Registry::build(
        Layers {
            embedded: Some(registry::embedded_definitions().unwrap()),
            user: Some(vec![
                Definition {
                    human_only: true,
                    ..definition("synthetic-person")
                },
                Definition {
                    connection: "acp".into(),
                    ..definition("synthetic-acp")
                },
                definition("synthetic-plain"),
            ]),
            ..Default::default()
        },
        &registry::default_adapters(),
    ));
    let recording = Arc::new(Recording::default());
    let io = native::NativeCatalogIo {
        paths,
        environment: vec![format!("PATH={}", bin.display()), "PATHEXT=.EXE".into()],
        cwd: temp.path().into(),
        locals: Arc::new(super::super::model_cache::LocalModelCache::default()),
        executor: recording.clone(),
    };
    for id in ["synthetic-person", "synthetic-acp"] {
        assert!(io.native(id, false).await.is_err(), "{id}");
    }
    assert!(recording.0.lock().unwrap().is_empty());
    let _ = io.native("synthetic-plain", true).await;
    let runs = recording.0.lock().unwrap().clone();
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert!(runs[0].contains("synthetic-plain"), "{runs:?}");
}

#[tokio::test]
async fn audit_c29_trial_catalog_defaults_never_reach_the_network() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("runtime");
    let installed = temp.path().join("installed");
    for dir in [&root, &installed] {
        std::fs::create_dir(dir).unwrap();
    }
    let paths = RuntimePaths::trial(&root, 49376, &installed).unwrap();
    let io = native::NativeCatalogIo::new(
        paths,
        vec![],
        temp.path().into(),
        Arc::new(super::super::model_cache::LocalModelCache::default()),
    );
    let error = io
        .defaults("https://raw.githubusercontent.com/o/r/main/models.json")
        .await
        .unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
}
