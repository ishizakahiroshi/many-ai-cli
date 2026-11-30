//! Audit U4-S2: a turn snapshot writes every file Git does not ignore, untracked
//! ones included, as objects. They go to one private store per session under
//! the Hub's runtime root, never into the repository's .git, and every turn of
//! the session writes to that same store, so content already written by an
//! earlier turn is not written again. The store goes with the session.
//!
//! Runs through the public FilesService API with the real session engine and
//! real Git, in an isolated temporary repository and runtime root.
use many_ai_cli::{
    config::RuntimePaths,
    files::{FilesService, WorkspaceReads},
    hub::http::Request,
    proto::{
        self,
        core::{
            CoreEffectFailure, CoreEffectSink, CoreEffects, CoreFuture, RegisterRequest,
            SessionBinding, SessionError, SpawnWaitOutcome, WrappedSessionSpawner,
            WrappedSpawnSpec, WrapperConnectionId, WrapperTransport,
        },
        time::Timestamp,
    },
    terminal::{
        events::CoreEventBus,
        journal::{JournalOptions, SessionJournal},
        session::{EngineOptions, SessionEngine},
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::Duration,
};

const STORES: &str = "git-turn-objects";

struct Sink;
impl CoreEffectSink for Sink {
    fn apply<'a>(&'a self, _: CoreEffects) -> CoreFuture<'a, Result<(), CoreEffectFailure>> {
        Box::pin(async { Ok(()) })
    }
}
struct Transport;
impl WrapperTransport for Transport {
    fn send<'a>(
        &'a self,
        _: SessionBinding,
        _: proto::Message,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async { Ok(()) })
    }
}
struct NoSpawn;
impl WrappedSessionSpawner for NoSpawn {
    fn spawn_and_wait<'a>(
        &'a self,
        _: WrappedSpawnSpec,
        _: Duration,
        _: &'a proto::core::HttpWaitCancellation,
    ) -> CoreFuture<'a, SpawnWaitOutcome> {
        Box::pin(async { SpawnWaitOutcome::Failed("synthetic test has no provider".into()) })
    }
}
struct NoWorkspace;
impl WorkspaceReads for NoWorkspace {
    fn memo_mentions(&self) -> Vec<(String, String)> {
        vec![]
    }
    fn recorded_handoff_note(&self, _: &Path, _: &Path) -> bool {
        false
    }
}

struct Fixture {
    repo: PathBuf,
    paths: RuntimePaths,
    environment: BTreeMap<OsString, Option<OsString>>,
    files: FilesService,
    core: Arc<SessionEngine>,
    binding: SessionBinding,
    // Last: on Windows the folder cannot be removed while a field above holds
    // a file inside it.
    _root: tempfile::TempDir,
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("synthetic-project");
        let runtime = root.path().join("runtime");
        std::fs::create_dir(&repo).unwrap();
        std::fs::create_dir(&runtime).unwrap();
        let paths =
            RuntimePaths::trial(&runtime, 49441, &root.path().join("installed/.many-ai-cli"))
                .unwrap();
        let git_config = root.path().join("empty-git-config");
        std::fs::write(&git_config, "").unwrap();
        let environment = BTreeMap::from([
            (
                OsString::from("GIT_CONFIG_GLOBAL"),
                Some(git_config.into_os_string()),
            ),
            ("GIT_CONFIG_NOSYSTEM".into(), Some("1".into())),
            ("GIT_AUTHOR_NAME".into(), Some("Synthetic Author".into())),
            (
                "GIT_AUTHOR_EMAIL".into(),
                Some("synthetic-author".into()),
            ),
            ("GIT_COMMITTER_NAME".into(), Some("Synthetic Author".into())),
            (
                "GIT_COMMITTER_EMAIL".into(),
                Some("synthetic-author".into()),
            ),
            ("GIT_INDEX_FILE".into(), None),
            ("GIT_DIR".into(), None),
            ("GIT_WORK_TREE".into(), None),
            ("GIT_OBJECT_DIRECTORY".into(), None),
            ("GIT_ALTERNATE_OBJECT_DIRECTORIES".into(), None),
        ]);
        let mut files = FilesService::new(repo.clone(), paths.clone());
        files.git_environment = environment.clone();
        let core = Arc::new(SessionEngine::new(
            EngineOptions::default(),
            Arc::new(SessionJournal::new(
                paths.clone(),
                None,
                JournalOptions::default(),
            )),
            Arc::new(Transport),
            Arc::new(Sink),
            Arc::new(NoSpawn),
            CoreEventBus::new(64).unwrap(),
        ));
        let registration = core
            .register(
                RegisterRequest {
                    message: proto::Message {
                        provider: "copilot".into(),
                        cwd: repo.to_string_lossy().into_owned(),
                        pid: 7,
                        cols: 120,
                        rows: 30,
                        ..Default::default()
                    },
                    spawn_proof: None,
                },
                WrapperConnectionId(1),
                Timestamp::now(),
            )
            .await
            .unwrap();
        let fixture = Self {
            repo,
            paths,
            environment,
            files,
            core,
            binding: registration.binding,
            _root: root,
        };
        fixture.git(&["init", "-b", "synthetic"]);
        fixture.git(&["config", "gc.auto", "0"]);
        fixture.git(&["config", "maintenance.auto", "false"]);
        std::fs::write(fixture.repo.join("a.md"), "one\n").unwrap();
        fixture.git(&["add", "a.md"]);
        fixture.git(&["commit", "-m", "Synthetic baseline"]);
        fixture
    }
    fn git(&self, args: &[&str]) -> String {
        let mut command = Command::new("git");
        command.arg("-C").arg(&self.repo).args(args);
        for (key, value) in &self.environment {
            match value {
                Some(value) => command.env(key, value),
                None => command.env_remove(key),
            };
        }
        let output = command.output().unwrap();
        assert!(output.status.success(), "synthetic git command failed");
        String::from_utf8(output.stdout).unwrap()
    }
    fn stores(&self) -> Vec<String> {
        match std::fs::read_dir(self.paths.root().join(STORES)) {
            Ok(entries) => {
                let mut names: Vec<_> = entries
                    .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                    .collect();
                names.sort();
                names
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => vec![],
            Err(error) => panic!("{error}"),
        }
    }
    fn now() -> String {
        proto::time::format_rfc3339(Timestamp::now()).unwrap()
    }
    /// One whole turn: a start capture, `change`, and an end capture.
    async fn turn(&self, change: impl FnOnce(&Path)) -> many_ai_cli::files::GitTurnCompleted {
        let started = Self::now();
        assert!(
            self.files
                .observe_git_turn(self.core.as_ref(), self.binding, &started, None)
                .await
                .unwrap()
                .is_none()
        );
        change(&self.repo);
        let ended = Self::now();
        self.files
            .observe_git_turn(self.core.as_ref(), self.binding, &started, Some(&ended))
            .await
            .unwrap()
            .expect("an end capture after a start completes the turn")
    }
    async fn turn_diff(&self, turn: i64) -> (u16, serde_json::Value) {
        let request = Request {
            method: "GET".into(),
            path: "/api/git-turn-diff".into(),
            query: format!("session={}&turn={turn}", self.binding.session.0),
            host: "127.0.0.1".into(),
            remote_addr: "127.0.0.1:1".into(),
            tls: false,
            headers: vec![],
            body: vec![],
        };
        let response = self
            .files
            .handle(&request, self.core.as_ref(), None, false, &NoWorkspace)
            .await
            .expect("the turn diff route is a Files route");
        let body = serde_json::from_slice(&response.body).unwrap_or(serde_json::Value::Null);
        (response.status, body)
    }
}

fn files_under(dir: &Path) -> BTreeSet<PathBuf> {
    let mut found = BTreeSet::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                found.insert(path);
            }
        }
    }
    found
}

fn diff_text(diff: &serde_json::Value, name: &str) -> String {
    diff["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|file| file["path"] == name || file["new_path"] == name)
        .and_then(|file| file["diff"].as_str())
        .unwrap_or_else(|| panic!("{name} is not in the turn diff: {diff}"))
        .to_owned()
}

#[tokio::test]
async fn every_turn_of_a_session_writes_to_one_store_outside_the_repository() {
    let f = Fixture::new().await;
    std::fs::write(f.repo.join(".env"), "SYNTHETIC_TOKEN=one\n").unwrap();
    let repository = files_under(&f.repo.join(".git/objects"));

    let first = f
        .turn(|repo| {
            std::fs::write(repo.join("a.md"), "two\n").unwrap();
            std::fs::write(repo.join(".env"), "SYNTHETIC_TOKEN=two\n").unwrap();
        })
        .await;
    assert!(diff_text(&first.diff, ".env").contains("+SYNTHETIC_TOKEN=two"));
    let store = first.snapshot.objects.clone();
    assert!(!store.is_empty());
    drop(first);
    assert_eq!(f.stores(), vec![store.clone()]);
    let after_first = files_under(&f.paths.root().join(STORES).join(&store));
    assert!(!after_first.is_empty());

    // The untracked file is unchanged in this turn. With one store per turn its
    // whole content was compressed and written again on every turn.
    let second = f
        .turn(|repo| std::fs::write(repo.join("a.md"), "three\n").unwrap())
        .await;
    assert!(diff_text(&second.diff, "a.md").contains("+three"));
    assert_eq!(second.snapshot.objects, store);
    drop(second);
    assert_eq!(f.stores(), vec![store.clone()]);
    let after_second = files_under(&f.paths.root().join(STORES).join(&store));
    assert!(after_second.is_superset(&after_first));

    // Nothing was added to the user's .git.
    assert_eq!(files_under(&f.repo.join(".git/objects")), repository);

    // Both turns are still readable through the shared store.
    let (status, diff) = f.turn_diff(1).await;
    assert_eq!(status, 200, "{diff}");
    assert!(diff_text(&diff, ".env").contains("+SYNTHETIC_TOKEN=two"));
    let (status, diff) = f.turn_diff(2).await;
    assert_eq!(status, 200, "{diff}");
    assert!(diff_text(&diff, "a.md").contains("+three"));

    // The session's end removes its store, Git's read-only object files
    // included (on Windows they carry the read-only attribute).
    assert!(
        after_second
            .iter()
            .any(|path| std::fs::metadata(path).unwrap().permissions().readonly())
    );
    f.files.forget_git_session(f.binding);
    assert!(f.stores().is_empty());
    assert_ne!(f.turn_diff(1).await.0, 200);
}

#[tokio::test]
async fn a_new_hub_removes_every_store_a_previous_one_left() {
    let f = Fixture::new().await;
    std::fs::write(f.repo.join(".env"), "SYNTHETIC_TOKEN=one\n").unwrap();
    let completed = f
        .turn(|repo| std::fs::write(repo.join("a.md"), "two\n").unwrap())
        .await;
    drop(completed);
    assert_eq!(f.stores().len(), 1);
    // The previous Hub's snapshots ended with it; the next one starts clean.
    let next = FilesService::new(f.repo.clone(), f.paths.clone());
    next.clear_git_turn_objects();
    assert!(!f.paths.root().join(STORES).exists());
}

#[tokio::test]
async fn a_repeated_start_keeps_the_one_session_store() {
    let f = Fixture::new().await;
    // A second start before the end captures nothing new; the turn that
    // follows still completes, in the same single store.
    let started = Fixture::now();
    assert!(
        f.files
            .observe_git_turn(f.core.as_ref(), f.binding, &started, None)
            .await
            .unwrap()
            .is_none()
    );
    let store = f.stores();
    assert_eq!(store.len(), 1);
    let completed = f
        .turn(|repo| std::fs::write(repo.join("a.md"), "two\n").unwrap())
        .await;
    assert_eq!(vec![completed.snapshot.objects.clone()], store);
    drop(completed);
    assert_eq!(f.stores(), store);
}
