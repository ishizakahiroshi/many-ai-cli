use super::{cli_version::*, task_owner::HubTaskOwner, transport};
use crate::{
    application::spawn_policy::PathEnvironment,
    config::{Config, ConfigStore, RuntimePaths},
    process::{
        Cancellation,
        execpath::{ExecutableFs, Platform},
    },
    profile::store::ProviderRegistryStore,
    proto::{
        core::{CoreEffectFailure, CoreEffectSink, CoreEffects, CoreFuture},
        time::UNIX_EPOCH,
    },
};
use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::sync::{Notify, Semaphore};

struct Sink;
impl CoreEffectSink for Sink {
    fn apply<'a>(&'a self, effects: CoreEffects) -> CoreFuture<'a, Result<(), CoreEffectFailure>> {
        assert!(effects.0.is_empty());
        Box::pin(async { Ok(()) })
    }
}
struct Fs;
impl ExecutableFs for Fs {
    fn exists(&self, _: &str) -> bool {
        true
    }
    fn is_executable(&self, _: &str, _: Platform) -> bool {
        true
    }
    fn read(&self, _: &str) -> io::Result<Vec<u8>> {
        Ok(vec![])
    }
}
struct Environment;
impl PathEnvironment for Environment {
    fn sanitize(&self, environment: &[String]) -> io::Result<Vec<String>> {
        Ok(environment.to_vec())
    }
}
struct Executor {
    calls: AtomicUsize,
    started: Notify,
    gate: Semaphore,
}
impl CliVersionExecutor for Executor {
    fn execute(
        &self,
        _: CliVersionCommand,
    ) -> CoreFuture<'_, Result<CliVersionProcessOutput, CliVersionFailure>> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.started.notify_one();
            self.gate.acquire().await.unwrap().forget();
            Ok(CliVersionProcessOutput {
                output: b"synthetic v1\n".to_vec(),
                ..Default::default()
            })
        })
    }
}

#[tokio::test]
async fn served_versions_keep_owned_run_after_http_waiter_disappears_and_share_cache() {
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let root = tempfile::tempdir().unwrap();
    let installed = tempfile::tempdir().unwrap();
    let paths = RuntimePaths::trial(root.path(), port, installed.path()).unwrap();
    let config = Arc::new(
        ConfigStore::new(
            paths.clone(),
            Config {
                token: "synthetic-version-token".into(),
                ..Default::default()
            },
        )
        .unwrap(),
    );
    let store = Arc::new(ProviderRegistryStore::new(&paths, config.clone()).unwrap());
    let executor = Arc::new(Executor {
        calls: AtomicUsize::new(0),
        started: Notify::new(),
        gate: Semaphore::new(0),
    });
    let versions = Arc::new(CliVersionHttp::new(CliVersionDependencies {
        executor: Some(executor.clone()),
        cwd: "/synthetic".into(),
        environment: vec!["PATH=/synthetic/bin".into()],
        platform: Platform::Unix,
        path_environment: Arc::new(Environment),
        executable_fs: Arc::new(Fs),
        modified_at: Arc::new(|_| None),
        clock: Arc::new(|| UNIX_EPOCH + Duration::from_secs(100)),
    }));
    let tasks = HubTaskOwner::new(tokio::runtime::Handle::current());
    // Starting a version check needs the dashboard's proof, so the router has
    // a live session core (which issues it).
    let _ = (config, paths, store);
    let super::provider_transport_tests::CoreRouter { _root, router, .. } =
        super::provider_transport_tests::core_router(port, "synthetic-version-token");
    let router = Arc::new(
        router
            .with_cli_versions(versions.clone())
            .with_task_owner(tasks.handle()),
    );
    let cancel = Cancellation::default();
    let server = tokio::spawn(transport::serve(
        listener,
        router,
        Arc::new(Sink),
        cancel.clone(),
    ));
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(3))
        .build()
        .unwrap();
    let base = format!("http://127.0.0.1:{port}/api/cli-versions");
    assert_eq!(
        client
            .post(&base)
            .body("{bad")
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    let authorized = format!("{base}?token=synthetic-version-token");
    // The dashboard page hands the browser its signed cookie; a check carries
    // it with the same-origin headers a browser sends.
    let page = client
        .get(format!(
            "http://127.0.0.1:{port}/?token=synthetic-version-token"
        ))
        .send()
        .await
        .unwrap();
    let cookie = page
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find(|c| c.starts_with(super::pin::UI_ORIGIN_COOKIE))
        .and_then(|c| c.split(';').next())
        .unwrap()
        .to_owned();
    let dashboard = move |request: reqwest::RequestBuilder| {
        request
            .header("Cookie", cookie.clone())
            .header("Sec-Fetch-Site", "same-origin")
            .header("Origin", format!("http://127.0.0.1:{port}"))
    };
    assert_eq!(client.put(&authorized).send().await.unwrap().status(), 405);
    // Only the Hub token: refused before anything runs.
    let refused = client
        .post(&authorized)
        .json(&serde_json::json!({"providers":["codex"]}))
        .send()
        .await
        .unwrap();
    assert_eq!(refused.status(), 403);
    assert_eq!(executor.calls.load(Ordering::SeqCst), 0);
    // An update runs a provider's own command with the Hub's environment: the
    // Hub token alone is refused before the updater is consulted, and the
    // dashboard's proof gets past (this router has no updater, so 503).
    let updates = format!("http://127.0.0.1:{port}/api/cli-updates?token=synthetic-version-token");
    let refused_update = client
        .post(&updates)
        .json(&serde_json::json!({"providers":["codex"]}))
        .send()
        .await
        .unwrap();
    assert_eq!(refused_update.status(), 403);
    assert!(refused_update.text().await.unwrap().contains("ui_required"));
    let past_the_gate = dashboard(client.post(&updates))
        .json(&serde_json::json!({"providers":["codex"]}))
        .send()
        .await
        .unwrap();
    assert_eq!(past_the_gate.status(), 503);
    assert_eq!(executor.calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        dashboard(client.post(&authorized))
            .body("{bad")
            .send()
            .await
            .unwrap()
            .status(),
        400
    );
    assert_eq!(executor.calls.load(Ordering::SeqCst), 0);
    let empty: serde_json::Value = client
        .get(&authorized)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(empty, serde_json::json!({"checked_at":"", "results":[]}));
    let first_client = client.clone();
    let first_dashboard = dashboard.clone();
    let first_url = authorized.clone();
    let first = tokio::spawn(async move {
        first_dashboard(first_client.post(first_url))
            .json(&serde_json::json!({"providers":["codex"]}))
            .send()
            .await
    });
    tokio::time::timeout(Duration::from_secs(3), executor.started.notified())
        .await
        .unwrap();
    first.abort();
    let _ = first.await;
    let joined_client = client.clone();
    let joined_dashboard = dashboard.clone();
    let joined_url = authorized.clone();
    let joined = tokio::spawn(async move {
        joined_dashboard(joined_client.post(joined_url))
            .json(&serde_json::json!({"providers":["claude"]}))
            .send()
            .await
    });
    tokio::time::timeout(Duration::from_secs(3), async {
        while tasks.snapshot().requests.running < 2 {
            tokio::task::yield_now().await;
        }
        // Both requests have entered owned work. The follower is blocked on
        // the leader's shared flight rather than a second process operation.
        while versions.inflight_waiter_count_for_test() < 1 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    executor.gate.add_permits(1);
    let response = joined.await.unwrap().unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["cache-control"], "no-store");
    let result: serde_json::Value = response.json().await.unwrap();
    assert_eq!(result["results"][0]["provider"], "codex");
    assert_eq!(result["results"][0]["version_text"], "synthetic v1\n");
    assert_eq!(executor.calls.load(Ordering::SeqCst), 1);
    let cached: serde_json::Value = client
        .get(&authorized)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(cached, result);
    tasks.stop_requests();
    tokio::time::timeout(Duration::from_secs(3), tasks.drain_requests())
        .await
        .unwrap();
    cancel.cancel();
    server.await.unwrap().unwrap();
}
