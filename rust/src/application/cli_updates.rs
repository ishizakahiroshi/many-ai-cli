//! Explicit CLI update jobs retain the canonical provider admission lease.
use crate::{
    application::event_observer::EventWarning,
    config::RuntimePaths,
    files::safe_fs::Dir,
    hub::{
        cli_version::{CliVersionHttp, all_provider_ids, normalize_provider_ids},
        http::Response,
        task_owner::HubTaskHandle,
    },
    process::{Cancellation, ExitOutcome, ProcessOutput, SpawnOptions, run_capped_with_options},
    profile::{registry::Registry, store::ProviderRegistryStore},
    proto::{
        core::*,
        time::{Timestamp, format_go_rfc3339_layout},
    },
    terminal::session::SessionEngine,
    update::{
        job::classify,
        plan::{UpdatePlan, plan_update},
    },
};
use futures_util::{StreamExt, stream};
use serde::Serialize;
use std::{
    collections::{BTreeMap, VecDeque},
    io::{self, Read},
    path::PathBuf,
    sync::{Arc, Mutex},
};
#[cfg(test)]
mod tests;
pub type Resolve = Arc<dyn Fn(&str) -> Option<PathBuf> + Send + Sync>;
pub trait UpdateExecutor: Send + Sync {
    fn execute<'a>(
        &'a self,
        plan: &'a UpdatePlan,
        cancel: &'a Cancellation,
    ) -> CoreFuture<'a, std::io::Result<ProcessOutput>>;
}
pub struct NativeUpdateExecutor;
impl UpdateExecutor for NativeUpdateExecutor {
    fn execute<'a>(
        &'a self,
        plan: &'a UpdatePlan,
        cancel: &'a Cancellation,
    ) -> CoreFuture<'a, std::io::Result<ProcessOutput>> {
        Box::pin(async move {
            run_capped_with_options(
                &plan.command.process,
                cancel,
                SpawnOptions {
                    combined_output: true,
                    no_window: true,
                    env_clear: true,
                    stdin_null: true,
                    ..Default::default()
                },
            )
            .await
        })
    }
}
/// Vendors whose `*_API_KEY` belongs to an AI CLI. Other `*_API_KEY` names
/// stay: a registry setting may refer to one (`${ARTIFACTORY_API_KEY}`).
const AI_KEY_PREFIXES: [&str; 17] = [
    "ANTHROPIC_",
    "OPENAI_",
    "GEMINI_",
    "GOOGLE_",
    "XAI_",
    "GROK_",
    "GROQ_",
    "MISTRAL_",
    "DEEPSEEK_",
    "OPENROUTER_",
    "COHERE_",
    "CURSOR_",
    "PERPLEXITY_",
    "TOGETHER_",
    "FIREWORKS_",
    "AZURE_OPENAI_",
    "COMMAND_CODE_",
];
/// Variables that only an AI CLI or this Hub uses. An updater, and the
/// package scripts it runs, have no need of them (audit C32). Proxy settings and
/// package-manager tokens (`GH_TOKEN`, `NPM_TOKEN`, `HTTPS_PROXY`, ...) stay,
/// since an update can need them to reach its registry.
fn hub_or_ai_secret_variable(key: &str) -> bool {
    let key = key.to_ascii_uppercase();
    key.starts_with("MANY_AI_CLI")
        || key.ends_with("_OAUTH_TOKEN")
        || (key.ends_with("_API_KEY")
            && AI_KEY_PREFIXES.iter().any(|prefix| key.starts_with(prefix)))
        || matches!(
            key.as_str(),
            "ANTHROPIC_AUTH_TOKEN" | "HF_TOKEN" | "HUGGING_FACE_HUB_TOKEN"
        )
}
/// The environment an update command inherits from the Hub. `PSModulePath` is
/// dropped: a Hub started from pwsh 7 carries pwsh 7's module path, and the
/// Windows PowerShell 5.1 that `codex update` spawns then cannot resolve
/// `Get-FileHash` (the installer fails with exit code 1). With the variable
/// absent, PowerShell computes its own default for whichever edition runs.
fn update_environment(
    environment: &[String],
) -> BTreeMap<std::ffi::OsString, Option<std::ffi::OsString>> {
    environment
        .iter()
        .filter_map(|v| v.split_once('='))
        .filter(|(key, _)| !key.eq_ignore_ascii_case("PSModulePath"))
        .filter(|(key, _)| !hub_or_ai_secret_variable(key))
        .map(|(key, value)| (key.into(), Some(value.into())))
        .collect()
}
/// The Codex standalone installer moves `<codex home>/packages/standalone/current`
/// after resolving where it points today. A link whose target is gone (for
/// example left behind when the Hub's home directory moved) stops it with
/// "The system cannot find the path specified" before anything is replaced.
/// Returns that link when the update environment would reach a dangling one.
fn dangling_codex_current(
    env: &BTreeMap<std::ffi::OsString, Option<std::ffi::OsString>>,
) -> Option<PathBuf> {
    let get = |name: &str| {
        env.iter()
            .find(|(key, _)| key.to_string_lossy().eq_ignore_ascii_case(name))
            .and_then(|(_, value)| value.as_ref())
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    let home = get("CODEX_HOME").or_else(|| {
        get("USERPROFILE")
            .or_else(|| get("HOME"))
            .map(|h| h.join(".codex"))
    })?;
    let current = home.join("packages").join("standalone").join("current");
    (std::fs::symlink_metadata(&current).is_ok()
        && matches!(std::fs::metadata(&current), Err(e) if e.kind() == io::ErrorKind::NotFound))
    .then_some(current)
}
fn normalize_process(
    plan: &crate::process::ProcessPlan,
    platform: crate::process::execpath::Platform,
    fs: &dyn crate::process::execpath::ExecutableFs,
) -> crate::process::ProcessPlan {
    let environment = plan
        .env
        .iter()
        .filter_map(|(key, value)| {
            value
                .as_ref()
                .map(|value| format!("{}={}", key.to_string_lossy(), value.to_string_lossy()))
        })
        .collect::<Vec<_>>();
    let args = plan
        .args
        .iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    let command = crate::process::execpath::Resolver::new(platform, &environment, &plan.cwd, fs)
        .resolve(&plan.executable.to_string_lossy(), &args);
    let mut resolved = plan.clone();
    resolved.executable = command.executable.into();
    resolved.args = command.args.into_iter().map(Into::into).collect();
    resolved
}
pub struct Dependencies {
    pub core: Arc<SessionEngine>,
    pub store: Arc<ProviderRegistryStore>,
    pub versions: Arc<CliVersionHttp>,
    pub paths: RuntimePaths,
    pub cwd: PathBuf,
    pub environment: Vec<String>,
    pub tasks: HubTaskHandle,
    pub resolve: Resolve,
    pub executor: Arc<dyn UpdateExecutor>,
    pub warning: EventWarning,
    /// Actual current configured cli-updates directory, already scope-validated.
    pub log_directory: Arc<dyn Fn() -> io::Result<PathBuf> + Send + Sync>,
}
#[derive(Clone, Default, Serialize)]
pub struct Status {
    pub provider: String,
    pub state: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub executable: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub argv: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub version_before: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub version_after: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub exit_code: i32,
    /// Why a failed update failed, in the updater's own words (see
    /// `failure_excerpt`). The row shows it so the user need not open the log.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error_message: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub started_at: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub finished_at: String,
    #[serde(skip_serializing_if = "is_false")]
    pub log_available: bool,
    #[serde(skip)]
    pub log_name: String,
    #[serde(skip)]
    pub log_directory: Option<Arc<Dir>>,
}
const FAILURE_EXCERPT_CHARS: usize = 300;
/// The lines of an updater's output that say what went wrong: the ones that
/// start with "error", otherwise the last three. Secrets are masked.
fn failure_excerpt(output: &str) -> String {
    let plain = crate::approval::identity::strip_ansi(output);
    let lines = plain
        .split(['\r', '\n'])
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>();
    let mut picked = lines
        .iter()
        .copied()
        .filter(|line| line.to_ascii_lowercase().starts_with("error"))
        .collect::<Vec<_>>();
    if picked.is_empty() {
        picked = lines[lines.len().saturating_sub(3)..].to_vec();
    }
    let text = crate::storage::mask_secrets(&picked.join(" / "));
    match text.char_indices().nth(FAILURE_EXCERPT_CHARS) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}
fn is_zero(v: &i32) -> bool {
    *v == 0
}
fn is_false(v: &bool) -> bool {
    !*v
}
#[derive(Clone, Serialize)]
pub struct Excluded {
    pub provider: String,
    pub reason: String,
    #[serde(skip_serializing_if = "usize_zero")]
    pub running_sessions: usize,
}
fn usize_zero(v: &usize) -> bool {
    *v == 0
}
#[derive(Clone, Serialize)]
pub struct Eligibility {
    pub provider: String,
    pub eligible: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
    #[serde(skip_serializing_if = "usize_zero")]
    pub running_sessions: usize,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub executable: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub argv: Vec<String>,
}
pub struct Job {
    id: String,
    started: Timestamp,
    serial: bool,
    accepted: Vec<String>,
    excluded: Vec<Excluded>,
    statuses: Mutex<BTreeMap<String, Status>>,
}
impl Job {
    pub fn snapshot(&self) -> serde_json::Value {
        let statuses = self.statuses.lock().unwrap_or_else(|p| p.into_inner());
        let providers = self
            .accepted
            .iter()
            .filter_map(|id| statuses.get(id))
            .collect::<Vec<_>>();
        serde_json::json!({"job_id":self.id,"started_at":rfc(self.started),"serial":self.serial,"providers":providers,"excluded":if self.excluded.is_empty(){None}else{Some(&self.excluded)}})
    }
}
fn rfc(at: Timestamp) -> String {
    format_go_rfc3339_layout(at, 0, false).unwrap_or_default()
}
struct Lease {
    core: Arc<SessionEngine>,
    lease: Option<ProviderUpdateLease>,
}
impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(lease) = self.lease.take() {
            self.core.end_provider_update(lease);
        }
    }
}
struct Work {
    plan: UpdatePlan,
    definition: crate::proto::provider::Definition,
    _lease: Lease,
    job: Option<Arc<Job>>,
}
impl Drop for Work {
    fn drop(&mut self) {
        if let Some(job) = &self.job {
            let mut statuses = job.statuses.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(status) = statuses.get_mut(&self.plan.command.provider)
                && matches!(status.state.as_str(), "queued" | "running")
            {
                status.state = "failed".into();
                status.exit_code = -1;
                status.finished_at = rfc(Timestamp::now());
            }
        }
    }
}
pub struct CliUpdates {
    dependencies: Dependencies,
    jobs: Mutex<VecDeque<Arc<Job>>>,
}
impl CliUpdates {
    pub fn new(dependencies: Dependencies) -> Arc<Self> {
        Arc::new(Self {
            dependencies,
            jobs: Mutex::new(VecDeque::new()),
        })
    }
    fn registry(&self) -> Result<Arc<Registry>, Response> {
        self.dependencies
            .store
            .snapshot()
            .map(|s| s.registry)
            .map_err(|_| {
                Response::error(
                    503,
                    "provider_registry_unavailable",
                    "provider registry is unavailable",
                )
            })
    }
    fn plan(
        &self,
        id: &str,
        registry: &Registry,
    ) -> Result<(UpdatePlan, crate::proto::provider::Definition), String> {
        let definition = registry.lookup(id).ok_or("not_installed")?.definition;
        let mut plan = plan_update(&definition, &self.dependencies.cwd, |name| {
            (self.dependencies.resolve)(name)
        })
        .map_err(|e| e.code().to_owned())?;
        plan.command.process.env = update_environment(&self.dependencies.environment);
        let selected_updater = plan.command.process.executable.clone();
        let trial_root = if self.dependencies.paths.is_trial() {
            let root = std::fs::canonicalize(self.dependencies.paths.root())
                .map_err(|_| "trial_scope".to_owned())?;
            // Refuse external shims before their contents can be inspected.
            for path in [&selected_updater, &plan.launch_path] {
                if crate::profile::subscriptions::check_path(&self.dependencies.paths, path)
                    .is_err()
                    || !std::fs::canonicalize(path).is_ok_and(|path| path.starts_with(&root))
                {
                    return Err("trial_scope".into());
                }
            }
            Some(root)
        } else {
            None
        };
        // Resolve Windows shims before admission and preview. The native
        // executor must execute this exact plan without a later path rewrite.
        plan.command.process = normalize_process(
            &plan.command.process,
            crate::process::execpath::Platform::native(),
            &crate::process::execpath::NativeFs,
        );
        if let Some(root) = trial_root {
            // trial の外にある本物の CLI は更新させない。入っていないわけではないので、
            // 「未インストール」ではなく専用の理由（trial_scope）で画面へ伝える。
            for path in [
                &plan.command.process.executable,
                &plan.launch_path,
                &selected_updater,
            ] {
                if crate::profile::subscriptions::check_path(&self.dependencies.paths, path)
                    .is_err()
                    || !std::fs::canonicalize(path).is_ok_and(|path| path.starts_with(&root))
                {
                    return Err("trial_scope".into());
                }
            }
        }
        Ok((plan, definition))
    }
    pub fn eligibility(&self) -> Result<Vec<Eligibility>, Response> {
        let registry = self.registry()?;
        Ok(all_provider_ids(&registry)
            .into_iter()
            .map(|id| match self.plan(&id, &registry) {
                Err(reason) => Eligibility {
                    provider: id,
                    eligible: false,
                    reason,
                    running_sessions: 0,
                    executable: String::new(),
                    argv: vec![],
                },
                Ok((plan, _)) => {
                    let count = self.dependencies.core.provider_session_count(&id);
                    let reason = if self.dependencies.core.provider_updating(&id) {
                        "already_updating"
                    } else if count > 0 {
                        "running_sessions"
                    } else {
                        ""
                    };
                    Eligibility {
                        provider: id,
                        eligible: reason.is_empty(),
                        reason: reason.into(),
                        running_sessions: if reason == "running_sessions" {
                            count
                        } else {
                            0
                        },
                        executable: plan.selected_launch_executable.clone(),
                        argv: display_argv(&plan),
                    }
                }
            })
            .collect())
    }
    pub fn create(
        self: &Arc<Self>,
        providers: Vec<String>,
        serial: bool,
        at: Timestamp,
    ) -> Result<serde_json::Value, Response> {
        let ids = normalize_provider_ids(&providers);
        if ids.is_empty() {
            return Err(Response::error(400, "bad_request", "providers is required"));
        }
        let registry = self.registry()?;
        let permit = self.dependencies.tasks.effect_permit().map_err(|_| {
            Response::error(503, "update_unavailable", "CLI updater is shutting down")
        })?;
        let cancellation = permit.cancellation();
        let mut work = Vec::new();
        let mut excluded = Vec::new();
        let mut accepted = Vec::new();
        for id in ids {
            match self.plan(&id, &registry) {
                Err(reason) => excluded.push(Excluded {
                    provider: id,
                    reason,
                    running_sessions: 0,
                }),
                Ok((plan, definition)) => match self.dependencies.core.begin_provider_update(&id) {
                    Ok(lease) => {
                        accepted.push(id);
                        work.push(Work {
                            plan,
                            definition,
                            _lease: Lease {
                                core: self.dependencies.core.clone(),
                                lease: Some(lease),
                            },
                            job: None,
                        });
                    }
                    Err(error) => {
                        let (reason, count) = match error {
                            ProviderAdmissionError::AlreadyUpdating => ("already_updating", 0),
                            ProviderAdmissionError::RunningSessions { count }
                            | ProviderAdmissionError::PendingSpawns { count } => {
                                ("running_sessions", count)
                            }
                            _ => ("already_updating", 0),
                        };
                        excluded.push(Excluded {
                            provider: id,
                            reason: reason.into(),
                            running_sessions: count,
                        });
                    }
                },
            }
        }
        let id = crate::process::random_token()
            .map(|token| format!("cliu-{}", &token[..16]))
            .unwrap_or_else(|_| {
                format!(
                    "cliu-{:x}",
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_nanos()
                )
            });
        let job = Arc::new(Job {
            id: id.clone(),
            started: at,
            serial,
            statuses: Mutex::new(
                accepted
                    .iter()
                    .map(|id| {
                        (
                            id.clone(),
                            Status {
                                provider: id.clone(),
                                state: "queued".into(),
                                ..Default::default()
                            },
                        )
                    })
                    .collect(),
            ),
            accepted: accepted.clone(),
            excluded: excluded.clone(),
        });
        for work in &mut work {
            work.job = Some(job.clone());
        }
        {
            let mut jobs = self.jobs.lock().unwrap_or_else(|p| p.into_inner());
            jobs.push_back(job.clone());
            while jobs.len() > 10 {
                jobs.pop_front();
            }
        }
        let owner = self.clone();
        drop(permit.start(async move {
            if serial {
                for work in work {
                    owner.run_one(job.clone(), work, cancellation.token()).await;
                }
            } else {
                // The retained job directly owns these futures. Aborting the
                // job drops every process/lease synchronously; no nested task
                // can outlive its Hub effect receipt or journal shutdown.
                stream::iter(work)
                    .map(|work| {
                        let owner = owner.clone();
                        let job = job.clone();
                        let cancel = cancellation.token().clone();
                        async move { owner.run_one(job, work, &cancel).await }
                    })
                    .buffer_unordered(8)
                    .collect::<Vec<_>>()
                    .await;
            }
        }));
        Ok(
            serde_json::json!({"job_id":id,"accepted":if accepted.is_empty(){None}else{Some(accepted)},"excluded":excluded}),
        )
    }
    pub fn job(&self, id: &str) -> Option<Arc<Job>> {
        self.jobs
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .find(|j| j.id == id)
            .cloned()
    }
    pub fn log(&self, id: &str, provider: &str) -> Result<serde_json::Value, Response> {
        let job = self
            .job(id)
            .ok_or_else(|| Response::error(404, "not_found", "unknown job"))?;
        let (directory, name) = job
            .statuses
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(provider)
            .and_then(|s| s.log_directory.clone().map(|dir| (dir, s.log_name.clone())))
            .filter(|(_, name)| !name.is_empty())
            .ok_or_else(|| Response::error(404, "not_found", "log not available"))?;
        let mut file = directory
            .open_file(&name, false)
            .map_err(|_| Response::error(404, "not_found", "log not available"))?;
        let bytes = read_log(&mut file)?;
        // Logs written before they were masked on the way in are masked here too.
        let content = crate::notify::mask_outbound(&String::from_utf8_lossy(
            &bytes[..bytes.len().min(256 * 1024)],
        ));
        Ok(serde_json::json!({"content":content,"truncated":bytes.len()>256*1024}))
    }
    async fn run_one(&self, job: Arc<Job>, work: Work, cancel: &Cancellation) {
        let started = Timestamp::now();
        let id = work.plan.command.provider.clone();
        let argv = display_argv(&work.plan);
        let mut status = Status {
            provider: id.clone(),
            state: "running".into(),
            executable: work.plan.selected_launch_executable.clone(),
            argv: argv.clone(),
            started_at: rfc(started),
            ..Default::default()
        };
        job.statuses
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(id.clone(), status.clone());
        let dangling = (id == "codex")
            .then(|| dangling_codex_current(&work.plan.command.process.env))
            .flatten();
        let before = tokio::select! {_=cancel.cancelled()=>None,result=self.dependencies.versions.check_one(&id,&work.definition)=>result.ok()};
        let output = if cancel.is_cancelled() {
            Ok(ProcessOutput {
                stdout: Vec::new(),
                stderr: Vec::new(),
                stdout_truncated: false,
                stderr_truncated: false,
                pipes_forced_closed: false,
                outcome: ExitOutcome::Cancelled,
            })
        } else {
            self.dependencies.executor.execute(&work.plan, cancel).await
        };
        let (start_failed, text, outcome) = match &output {
            Ok(output) => (
                false,
                String::from_utf8_lossy(&output.stdout).into_owned(),
                output.outcome.clone(),
            ),
            Err(_) => (
                true,
                String::new(),
                ExitOutcome::Exited {
                    code: Some(-1),
                    signal: None,
                },
            ),
        };
        let after = if !start_failed
            && matches!(
                outcome,
                ExitOutcome::Exited {
                    code: Some(0),
                    signal: None
                }
            ) {
            tokio::select! {_=cancel.cancelled()=>None,result=self.dependencies.versions.check_one(&id,&work.definition)=>result.ok()}
        } else {
            None
        };
        let result = classify(
            &text,
            &outcome,
            start_failed,
            before
                .as_ref()
                .filter(|r| r.error.is_empty())
                .map(|r| r.version_text.as_str()),
            after
                .as_ref()
                .filter(|r| r.error.is_empty())
                .map(|r| r.version_text.as_str()),
        );
        let finished = Timestamp::now();
        status.state = result.as_str().into();
        status.exit_code = match outcome {
            ExitOutcome::Exited { code, .. } => code.unwrap_or(-1),
            _ => -1,
        };
        status.finished_at = rfc(finished);
        if !matches!(
            result,
            crate::update::job::Outcome::Updated
                | crate::update::job::Outcome::Latest
                | crate::update::job::Outcome::Unknown
        ) {
            status.error_message = match &output {
                Ok(_) => failure_excerpt(&text),
                Err(error) => failure_excerpt(&error.to_string()),
            };
        }
        status.version_before = before
            .as_ref()
            .map(|r| r.version_line.clone())
            .unwrap_or_default();
        status.version_after = after
            .as_ref()
            .map(|r| r.version_line.clone())
            .unwrap_or_default();
        let payload = format!(
            "provider: {id}\nargv: {}\nresolved_executable: {}\nstarted_at: {}\nfinished_at: {}\nexit_code: {}\ntimed_out: {}\n{}{}version_before: {}\nversion_after: {}\n--- output ---\n{text}",
            argv.join(" "),
            work.plan.command.process.executable.display(),
            status.started_at,
            status.finished_at,
            status.exit_code,
            matches!(outcome, ExitOutcome::TimedOut),
            output
                .as_ref()
                .err()
                .map(|e| format!("start_error: {e}\n"))
                .unwrap_or_default(),
            dangling
                .map(|path| format!(
                    "warning: the link {} points to a missing folder; the installer cannot replace it. Remove or re-point it, then update again.
",
                    path.display()
                ))
                .unwrap_or_default(),
            status.version_before,
            status.version_after
        );
        // The updater's output, its arguments and a start error can all carry
        // a credential (a proxy URL, a token in a custom command).
        let payload = crate::notify::mask_outbound(&payload);
        let name = format!(
            "{}_{}.log",
            crate::proto::time::utc(started)
                .map(|time| time
                    .to_zoned_datetime(jiff::tz::TimeZone::system())
                    .strftime("%Y%m%d-%H%M%S%.3f")
                    .to_string())
                .unwrap_or_default(),
            crate::orchestration::child_launch::safe_token(&id)
        );
        match (self.dependencies.log_directory)()
            .and_then(|path| Dir::open_or_create_private_components(&path))
            .and_then(|dir| {
                dir.replace(&name, payload.as_bytes(), 0o600)?;
                Ok(Arc::new(dir))
            }) {
            Ok(directory) => {
                status.log_available = true;
                status.log_name = name;
                status.log_directory = Some(directory);
            }
            Err(_) => (self.dependencies.warning)(
                "CLI update log",
                &SessionError::InvalidRequest("private update log unavailable".into()),
            ),
        }
        if let Some(updated) = after.filter(|r| r.error.is_empty()) {
            if result == crate::update::job::Outcome::Updated {
                self.dependencies
                    .versions
                    .force_observe_compatibility(&id, &work.definition, &updated)
                    .await;
            }
            self.dependencies.versions.refresh_update_result(updated);
        } else if result == crate::update::job::Outcome::Latest
            && let Some(prev) = before.filter(|r| r.error.is_empty())
        {
            self.dependencies.versions.refresh_update_result(prev);
        }
        job.statuses
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(id, status);
    }
    /// Source log-retention sweep. The Hub's real periodic owner supplies now
    /// and the live setting; zero days disables deletion.
    pub fn clean_logs(&self, now: std::time::SystemTime, days: i64) -> io::Result<()> {
        if days <= 0 {
            return Ok(());
        }
        let directory = match Dir::open(&(self.dependencies.log_directory)()?) {
            Ok(dir) => dir,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        let Some(cutoff) = now.checked_sub(std::time::Duration::from_secs(
            (days as u64).saturating_mul(86400),
        )) else {
            return Ok(());
        };
        for name in directory.entries()? {
            let Ok(file) = directory.open_file(&name, false) else {
                continue;
            };
            let Ok(metadata) = file.metadata() else {
                continue;
            };
            // Windows private handles deliberately omit FILE_SHARE_DELETE.
            // Finish the handle-based metadata read before unlinking the file.
            drop(file);
            if metadata.modified().is_ok_and(|modified| modified < cutoff) {
                let _ = directory.remove_file(&name);
            }
        }
        Ok(())
    }
}
fn read_log(reader: &mut impl Read) -> Result<Vec<u8>, Response> {
    let mut bytes = Vec::new();
    reader
        .take(256 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Response::error(500, "read_failed", "cannot read log"))?;
    Ok(bytes)
}
/// The arguments as shown to the user. They are masked as one command line, so
/// `--password value` is seen together. When something is hidden the line is
/// returned as a single masked element.
fn display_argv(plan: &UpdatePlan) -> Vec<String> {
    let argv = plan.argv();
    let joined = argv.join(" ");
    let masked = crate::notify::mask_outbound(&joined);
    if masked == joined { argv } else { vec![masked] }
}
