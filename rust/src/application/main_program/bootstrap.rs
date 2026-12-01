//! Authenticated loopback discovery and owned Hub startup for provider aliases.
use super::{MainContext, context::environment_value, logger::write_stderr};
use crate::{
    application::hub_runtime::{RuntimeLedger, probe_hub_info},
    config::ConfigStore,
    process::Cancellation,
};
use std::{
    io,
    process::{Child, Command, Stdio},
    sync::Arc,
    time::Duration,
};

pub async fn running_port(context: &MainContext) -> io::Result<Option<u16>> {
    let config = context.config.snapshot().map_err(io::Error::other)?.config;
    Ok(RuntimeLedger::open(&context.paths)?
        .running_port(
            config.hub.port,
            &config.token,
            crate::hub::pin::cli_local_proof(&config).as_deref(),
        )
        .await)
}
fn set_port(context: &mut MainContext, port: u16) -> io::Result<()> {
    let mut config = context.config.snapshot().map_err(io::Error::other)?.config;
    config.hub.port = i64::from(port);
    context.config =
        Arc::new(ConfigStore::new(context.paths.clone(), config).map_err(io::Error::other)?);
    Ok(())
}
/// Audit U1-B1: a Hub this wrapper has just started saves the auth cookie
/// secret when it starts, after this wrapper loaded its config. The wrapper's
/// CLI-local proof is made from that secret, so read config.yaml again, keeping
/// this run's port. Only reads: nothing is written. If the file cannot be read
/// or parsed, the config loaded before stays, as it did before this change.
fn reload_saved_config(context: &mut MainContext, port: u16) {
    const CAP: usize = 8 * 1024 * 1024;
    let saved = crate::files::safe_fs::Dir::open(context.paths.root())
        .and_then(|root| root.read("config.yaml", CAP + 1))
        .ok()
        .filter(|bytes| bytes.len() <= CAP)
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|text| crate::config::Config::from_yaml(&text, &context.paths).ok());
    let Some(mut config) = saved else {
        return;
    };
    config.hub.port = i64::from(port);
    if let Ok(store) = ConfigStore::new(context.paths.clone(), config) {
        context.config = Arc::new(store);
    }
}
struct PendingHub(Option<Child>);
impl Drop for PendingHub {
    fn drop(&mut self) {
        if let Some(child) = &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
impl PendingHub {
    fn release(mut self) -> io::Result<()> {
        // The long-lived Hub intentionally outlives its requesting wrapper.
        // A direct-child reaper owns Wait; it has no Tokio/runtime dependency.
        // Start the reaper while the guard still owns the child, so a thread
        // allocation failure cannot leak an untracked startup process.
        let child = Arc::new(std::sync::Mutex::new(self.0.take()));
        let reaper = child.clone();
        match std::thread::Builder::new()
            .name("many-ai-hub-reaper".into())
            .spawn(move || {
                if let Some(mut child) = reaper.lock().unwrap_or_else(|p| p.into_inner()).take() {
                    let _ = child.wait();
                }
            }) {
            Ok(_) => Ok(()),
            Err(error) => {
                self.0 = child.lock().unwrap_or_else(|p| p.into_inner()).take();
                Err(error)
            }
        }
    }
}
pub async fn ensure_hub(context: &mut MainContext, cancel: &Cancellation) -> io::Result<()> {
    // Hub-originated wrappers must not probe/stop/restart their parent Hub.
    if environment_value(&context.environment, "MANY_AI_CLI") == Some("1") {
        return Ok(());
    }
    if let Some(port) = running_port(context).await? {
        set_port(context, port)?;
        if !restart_stale(context, port, cancel).await? {
            return Ok(());
        }
    }
    let config = context.config.snapshot().map_err(io::Error::other)?.config;
    let preferred = if context.paths.is_trial() {
        context.paths.port()
    } else {
        u16::try_from(config.hub.port).map_err(io::Error::other)?
    };
    let mut port = preferred;
    let count = if context.paths.is_trial() { 1 } else { 100 };
    for step in 0..count {
        let Some(candidate) = preferred.checked_add(step) else {
            break;
        };
        if let Ok(listener) =
            tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, candidate)).await
        {
            drop(listener);
            port = candidate;
            break;
        }
    }
    set_port(context, port)?;
    if cancel.is_cancelled() {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "Hub startup cancelled",
        ));
    }
    let mut command = Command::new(&context.executable);
    if context.paths.is_trial() {
        command.args([
            "--trial-root",
            &context.paths.root().to_string_lossy(),
            "--trial-port",
            &port.to_string(),
        ]);
    }
    command
        .args(["serve", "--port", &port.to_string()])
        .current_dir(&context.cwd)
        .env_clear();
    for entry in &context.environment {
        if let Some((key, value)) = entry.split_once('=') {
            command.env(key, value);
        }
    }
    if context.paths.is_trial() {
        // This is our exact executable, not a provider. Preserve the original
        // installation identity only through its bootstrap; MainContext then
        // recreates the confined vendor environment before any provider work.
        command.env("HOME", &context.application_home);
        command.env("USERPROFILE", &context.application_home);
    }
    command.env_remove(crate::process::wrapper_startup::STARTUP_JOB_ENV);
    command.env_remove("MANY_AI_CLI_INTERNAL_SPAWN_PROOF");
    command.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Automatic background helpers stay hidden under the execution policy.
        command
            .creation_flags(0x08000000)
            .stdout(Stdio::null())
            .stderr(Stdio::null());
    }
    #[cfg(not(windows))]
    {
        command.stdout(Stdio::inherit()).stderr(Stdio::inherit());
    }
    let mut startup = PendingHub(Some(command.spawn()?));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        if cancel.is_cancelled() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Hub startup cancelled",
            ));
        }
        if probe_hub_info(
            port,
            &config.token,
            crate::hub::pin::cli_local_proof(&config).as_deref(),
        )
        .await
        {
            reload_saved_config(context, port);
            return startup.release();
        }
        if startup.0.as_mut().unwrap().try_wait()?.is_some() {
            return Err(io::Error::other("Hub process exited before readiness"));
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(io::Error::other(
                "Hub did not become ready within 10 seconds",
            ));
        }
        tokio::select! { _ = cancel.cancelled() => {}, _ = tokio::time::sleep(Duration::from_millis(100)) => {} }
    }
}
async fn restart_stale(
    context: &MainContext,
    port: u16,
    cancel: &Cancellation,
) -> io::Result<bool> {
    let config = context.config.snapshot().map_err(io::Error::other)?.config;
    // The token goes only to a listener this OS user holds (U01).
    if !crate::process::listener::loopback_listener_is_own(port).unwrap_or(false) {
        return Ok(false);
    }
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(1))
        .build()
        .map_err(io::Error::other)?;
    let endpoint = |path: &str| -> io::Result<url::Url> {
        let mut url =
            url::Url::parse(&format!("http://127.0.0.1:{port}{path}")).map_err(io::Error::other)?;
        url.query_pairs_mut().append_pair("token", &config.token);
        Ok(url)
    };
    let proof = crate::hub::pin::cli_local_proof(&config);
    let proof_headers = super::super::hub_runtime::local_proof_headers(proof.as_deref());
    let Ok(mut response) = client
        .get(endpoint("/api/info")?)
        .headers(proof_headers.clone())
        .send()
        .await
    else {
        return Ok(false);
    };
    if !response.status().is_success() {
        return Ok(false);
    }
    // The answer is read up to 1 MiB, as `status` does, not to its end.
    let mut body = Vec::new();
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) if body.len().saturating_add(chunk.len()) <= 1024 * 1024 => {
                body.extend_from_slice(&chunk)
            }
            Ok(None) => break,
            _ => return Ok(false),
        }
    }
    let Ok(info) = serde_json::from_slice::<serde_json::Value>(&body) else {
        return Ok(false);
    };
    if info["binary_stale"] != true {
        return Ok(false);
    }
    if info["active_sessions"].as_i64().unwrap_or(0) > 0 || !config.hub.stale_binary_auto_restart {
        write_stderr(
            &mut io::stderr().lock(),
            b"Hub binary changed; automatic restart deferred\n",
        );
        return Ok(false);
    }
    if client
        .post(endpoint("/api/shutdown")?)
        .headers(proof_headers)
        .header(
            crate::hub::lifecycle::STOP_SOURCE_HEADER,
            "stale_binary_restart",
        )
        .send()
        .await
        .is_err()
    {
        return Ok(false);
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while tokio::time::Instant::now() < deadline {
        if cancel.is_cancelled() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Hub restart cancelled",
            ));
        }
        if !probe_hub_info(
            port,
            &config.token,
            crate::hub::pin::cli_local_proof(&config).as_deref(),
        )
        .await
        {
            return Ok(true);
        }
        tokio::select! { _ = cancel.cancelled() => {}, _ = tokio::time::sleep(Duration::from_millis(100)) => {} }
    }
    write_stderr(
        &mut io::stderr().lock(),
        b"Hub stale restart did not finish; retaining current endpoint\n",
    );
    Ok(false)
}
