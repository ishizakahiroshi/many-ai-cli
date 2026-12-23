//! Binary integration seam. The caller supplies its already-loaded configuration,
//! explicit runtime root, environment snapshot and effective Hub endpoint.
use super::{
    hooks::SessionHooks,
    launch::{self, LaunchHook, LaunchPlan, PreparedLaunchPrompt, WrapperArgs},
    runtime::{self, RawLogPolicy, WrapperOptions, WrapperResult},
    transport::{HubConnector, LoopbackConnector, register},
};
use crate::{
    config::{Config, RuntimePaths},
    orchestration::{headless, headless_progress::HeadlessProgress},
    process::{
        Cancellation, ProcessPlan,
        pty::{NativePtyFactory, PtyExit},
    },
    proto::{
        Message,
        core::{SPAWN_PROOF_ENV, TerminalSize},
    },
};
use std::{collections::BTreeMap, io, path::Path, time::Duration};

mod command;
mod withhold;
use command::CommandResolver;

pub struct WrapperContext<'a> {
    pub config: &'a Config,
    pub paths: &'a RuntimePaths,
    pub cwd: &'a Path,
    pub executable: &'a Path,
    /// Explicit snapshot, never write process-global environment variables.
    pub environment: &'a [String],
    pub shell: &'a str,
    pub terminal_size: TerminalSize,
    /// Already selected by the caller; trial never discovers the actual home.
    pub home_dir: &'a Path,
}
fn env<'a>(entries: &'a [String], key: &str) -> Option<&'a str> {
    entries.iter().rev().find_map(|entry| {
        entry
            .split_once('=')
            .filter(|(name, _)| name.eq_ignore_ascii_case(key))
            .map(|(_, value)| value)
    })
}
fn overrides(
    base: &[String],
    child: &[String],
) -> BTreeMap<std::ffi::OsString, Option<std::ffi::OsString>> {
    let mut values = BTreeMap::<String, (String, Option<String>)>::new();
    let key = |name: &str| {
        if cfg!(windows) {
            name.to_uppercase()
        } else {
            name.to_owned()
        }
    };
    // Preserve child-slice last-value precedence before BTreeMap sorts keys;
    // Windows environment names compare case-insensitively.
    for entry in base {
        if let Some((name, _)) = entry.split_once('=') {
            values.insert(key(name), (name.into(), None));
        }
    }
    for entry in child {
        if let Some((name, value)) = entry.split_once('=') {
            values.insert(key(name), (name.into(), Some(value.into())));
        }
    }
    values.insert(key(SPAWN_PROOF_ENV), (SPAWN_PROOF_ENV.into(), None));
    values
        .into_values()
        .map(|(name, value)| (name.into(), value.map(Into::into)))
        .collect()
}
fn prompt_path(context: &WrapperContext<'_>, raw: &str) -> std::path::PathBuf {
    let path = Path::new(raw.trim());
    if path.as_os_str().is_empty() || path.is_absolute() {
        path.into()
    } else {
        context.cwd.join(path)
    }
}

fn effective_port(context: &WrapperContext<'_>) -> io::Result<u16> {
    if context.paths.is_trial() {
        return Ok(context.paths.port());
    }
    env(context.environment, "MANY_AI_CLI_HUB_PORT")
        .and_then(|value| value.parse::<u16>().ok())
        .filter(|p| *p > 0)
        .or_else(|| {
            u16::try_from(context.config.hub.port)
                .ok()
                .filter(|p| *p > 0)
        })
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid wrapper Hub port"))
}
fn registration(
    context: &WrapperContext<'_>,
    launch: &LaunchPlan,
    session_shell: &str,
    provider_revision: &str,
) -> io::Result<Message> {
    let skill_env = |key| {
        if context.paths.is_trial() {
            String::new()
        } else {
            env(context.environment, key).unwrap_or("").into()
        }
    };
    Ok(Message {
        r#type: "register".into(),
        role: "wrapper".into(),
        provider: launch.provider.clone(),
        provider_revision: provider_revision.into(),
        display_name: launch.display.clone(),
        cwd: context.cwd.to_string_lossy().into_owned(),
        label: launch.label.clone(),
        model: launch.model.clone(),
        effort: launch.effort.clone(),
        permission_mode: launch.permission_mode.clone(),
        execution_mode: launch.execution_mode.clone(),
        agent_session_id: launch.agent_session_id.clone(),
        pid: i64::from(std::process::id()),
        shell: session_shell.into(),
        token: context.config.token.clone(),
        home_dir: if context.paths.is_trial() {
            context.paths.root()
        } else {
            context.home_dir
        }
        .to_string_lossy()
        .into_owned(),
        codex_home: skill_env("CODEX_HOME"),
        claude_dir: skill_env("CLAUDE_CONFIG_DIR"),
        grok_home: skill_env("GROK_HOME"),
        subscription_id: env(context.environment, "MANY_AI_CLI_SUBSCRIPTION_ID")
            .unwrap_or("")
            .trim()
            .into(),
        usage_probe: env(context.environment, "MANY_AI_CLI_USAGE_PROBE") == Some("1"),
        subscription_login: env(context.environment, "MANY_AI_CLI_SUBSCRIPTION_LOGIN") == Some("1"),
        cols: context.terminal_size.cols,
        rows: context.terminal_size.rows,
        ..Default::default()
    })
}
fn select_launch_shell(
    context: &WrapperContext<'_>,
    launch: &LaunchPlan,
    provider: &str,
    resolver: &CommandResolver<'_>,
) -> io::Result<Option<(String, String)>> {
    if !launch_shell_eligible(
        provider,
        launch.headless,
        launch.login_mode,
        context.environment,
    ) {
        return Ok(None);
    }
    match context.config.hub.ai_launch_shell.as_str() {
        "auto" => Ok(None),
        mode @ ("pwsh" | "cmd") => resolver
            .resolve_ai_launch_shell(mode)
            .map(|path| Some((mode.to_owned(), path))),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "hub.ai_launch_shell must be auto, pwsh, or cmd",
        )),
    }
}
fn launch_shell_eligible(
    provider: &str,
    headless: bool,
    login_mode: bool,
    environment: &[String],
) -> bool {
    !headless
        && !login_mode
        && provider != "shell"
        && env(environment, "MANY_AI_CLI_USAGE_PROBE") != Some("1")
        && env(environment, "MANY_AI_CLI_SUBSCRIPTION_LOGIN") != Some("1")
}
/// The frame a headless session ends with when its provider cannot start; a
/// command that is not found shows as "not found in PATH", and a launch
/// refused for its billing (Issue #14) shows that refusal's fixed reason, so
/// the dashboard can say why and what to do (`end_reason_<code>`).
fn start_failed(session_id: i64, error: &io::Error) -> Message {
    Message {
        r#type: "session_end".into(),
        session_id,
        state: "error".into(),
        exit_code: 1,
        reason: if let Some(billing) = crate::config::headless_billing::BillingError::of(error) {
            billing.reason_code().into()
        } else if error.kind() == io::ErrorKind::NotFound {
            "exec_not_found".into()
        } else {
            String::new()
        },
        ..Default::default()
    }
}
fn registration_shell(
    provider: &str,
    selected_shell: Option<&(String, String)>,
    command: Option<&crate::process::execpath::ResolvedCommand>,
) -> String {
    if let Some((_, path)) = selected_shell {
        path.clone()
    } else if let Some(command) =
        command.filter(|command| provider == "shell" || command.shell_shim.is_some())
    {
        command.executable.clone()
    } else {
        "direct".into()
    }
}
fn install_shell_bootstrap(
    process: &mut ProcessPlan,
    context: &WrapperContext<'_>,
    mode: &str,
    shell_executable: &str,
    payload: &super::launch_payload::PreparedLaunchPayload,
) -> io::Result<()> {
    let bootstrap = super::launch_payload::build_bootstrap_command(
        mode,
        Path::new(shell_executable),
        context.executable,
        payload.path(),
    )?;
    process.executable = bootstrap.executable.into();
    process.args = bootstrap.args;
    process
        .env
        .insert(super::launch_payload::RUNNER_ENV.into(), None);
    process
        .env
        .insert(super::launch_payload::PAYLOAD_ENV.into(), None);
    for (name, value) in bootstrap.environment {
        process.env.insert(name, Some(value));
    }
    Ok(())
}
fn clear_inherited_raw_cmd_bootstrap(process: &mut ProcessPlan) {
    let marker_keys = process
        .env
        .keys()
        .filter(|key| {
            key.to_string_lossy()
                .eq_ignore_ascii_case(super::launch_payload::CMD_RAW_BOOTSTRAP_ENV)
        })
        .cloned()
        .collect::<Vec<_>>();
    for key in marker_keys {
        process.env.remove(&key);
    }
    process
        .env
        .insert(super::launch_payload::CMD_RAW_BOOTSTRAP_ENV.into(), None);
}
/// A plan login run whose session settings could not be written is not
/// started: report a fixed reason instead of the file error (which could name
/// a path). The bounded tier's settings (sandbox, build cache folder) failing
/// is reported as such, not as the key's blanks.
fn credential_settings_failed(
    credential: Option<&launch::billing::SessionCredential<'_>>,
    bounded: bool,
    error: io::Error,
) -> io::Error {
    use crate::config::headless_billing::BillingError;
    match credential {
        Some(launch::billing::SessionCredential::PlanLogin(_)) if bounded => {
            BillingError::SessionSettingsFailed.into()
        }
        Some(launch::billing::SessionCredential::PlanLogin(_)) => {
            BillingError::PlanLoginSettingsUnwritable.into()
        }
        _ => error,
    }
}
/// A bounded child without a sandbox runs Git with the hooks and filters its
/// repository's config names switched off (audit C09). Those names are the
/// repository's own, so they are read first, with the environment the child
/// gets, and each is overridden in `process.env`; `disable_hooks` then adds
/// the fixed settings after them. Git that is not installed has nothing to run.
async fn disable_repository_programs(
    context: &WrapperContext<'_>,
    process: &mut ProcessPlan,
    cancel: &Cancellation,
) -> io::Result<()> {
    let lookup = crate::process::git::named_programs_lookup(
        crate::files::resolve_git(),
        context.cwd.to_path_buf(),
        process.env.clone(),
    );
    let listed = match crate::process::run_capped(&lookup, cancel).await {
        Ok(listed) => listed,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    crate::process::git::disable_named_programs(&mut process.env, &listed)
}
/// What `NAME=value` entries a PowerShell launch must restore after the
/// profiles ran: the provider environment, plus the variables the hooks added
/// to the plan (the Git settings of a bounded child, the Go cache), which the
/// payload built before the hooks ran cannot know (audit C09).
fn payload_environment(
    child: &[String],
    env: &BTreeMap<std::ffi::OsString, Option<std::ffi::OsString>>,
) -> Vec<String> {
    let names: Vec<String> = env
        .iter()
        .filter(|(_, value)| value.is_some())
        .filter_map(|(name, _)| name.to_str())
        .filter(|name| {
            let upper = name.to_ascii_uppercase();
            upper.starts_with("GIT_CONFIG_")
                || matches!(
                    upper.as_str(),
                    "GIT_NO_LAZY_FETCH" | "GIT_ALLOW_PROTOCOL" | "GOCACHE"
                )
        })
        .map(str::to_owned)
        .collect();
    let mut environment = child.to_vec();
    environment.push(super::launch_payload::protected_names_entry(child, &names));
    environment
}
#[allow(clippy::too_many_arguments)]
fn apply_hooks(
    context: &WrapperContext<'_>,
    launch: &LaunchPlan,
    registered: &Message,
    port: u16,
    hooks: &mut SessionHooks,
    args: &mut Vec<String>,
    env: &mut BTreeMap<std::ffi::OsString, Option<std::ffi::OsString>>,
    credential: Option<&launch::billing::SessionCredential<'_>>,
) -> io::Result<()> {
    // Issue #14: the run's credential settings (an API key billing recipe, or
    // a plan login run's blanks for any key the settings could provide) go
    // into the same session-owned settings file as the bounded settings, or
    // into one of their own.
    let mut credential_written = false;
    for hook in &launch.required_hooks {
        // A project that widens Claude Code's sandbox would loosen the bounded
        // tier from the repository; refuse on every OS (owner's decision B1 / audit K05).
        if let LaunchHook::ClaudeRegistrationSettings { bounded: true } = hook
            && let Some(reason) = super::hooks::project_widens_sandbox(context.cwd)
        {
            let message = format!(
                "bounded Claude child not started: the project settings widen the sandbox ({reason}). Choose another permission tier, or remove that setting."
            );
            eprintln!("wrapper: {message}");
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, message));
        }
        match hook {
            LaunchHook::ClaudeRegistrationSettings { bounded } => match hooks
                .claude_settings_with_credential(
                    context.paths,
                    registered,
                    context.executable,
                    port,
                    cfg!(windows),
                    launch.headless,
                    *bounded,
                    credential,
                ) {
                Ok(extra) => {
                    credential_written = credential.is_some();
                    args.extend(extra.args);
                    for (name, value) in extra.env {
                        env.insert(name.into(), Some(value));
                    }
                }
                // The bounded tier never starts without the settings that
                // keep it bounded (U49), nor a run without its credential
                // settings (an API key run's helper, a plan run's blanks).
                Err(error) if *bounded || credential.is_some() => {
                    return Err(credential_settings_failed(credential, *bounded, error));
                }
                Err(_) => eprintln!("wrapper: Claude session settings setup failed"),
            },
            LaunchHook::NoGitHooks => crate::process::git::disable_hooks(env),
            LaunchHook::DelegationPrompt { config_default } => {
                if launch::delegation_prompt_enabled(*config_default, context.environment) {
                    match hooks.delegation(context.paths, &launch.provider, registered.session_id) {
                        Ok(extra) => args.extend(extra),
                        Err(_) => eprintln!("wrapper: delegation prompt setup failed"),
                    }
                }
            }
            LaunchHook::OpenCodePermissions {
                permission,
                bash_deny,
            } => {
                if let Err(error) = hooks.opencode(context.cwd, permission, bash_deny) {
                    // Never silently widen a confirmed bounded tier into full
                    // --auto when its deny configuration was not applied.
                    if !bash_deny.is_empty() {
                        return Err(error);
                    }
                    eprintln!("wrapper: OpenCode permission configuration was not applied");
                }
            }
            LaunchHook::Utf8Console => {
                #[cfg(windows)]
                unsafe {
                    // Source deliberately tolerates a launcher without a console.
                    windows_sys::Win32::System::Console::SetConsoleCP(65001);
                    windows_sys::Win32::System::Console::SetConsoleOutputCP(65001);
                }
            }
        }
    }
    if let Some(credential) = credential.filter(|_| !credential_written) {
        let extra = hooks
            .claude_settings_with_credential(
                context.paths,
                registered,
                context.executable,
                port,
                cfg!(windows),
                launch.headless,
                false,
                Some(credential),
            )
            .map_err(|error| credential_settings_failed(Some(credential), false, error))?;
        args.extend(extra.args);
        for (name, value) in extra.env {
            env.insert(name.into(), Some(value));
        }
    }
    Ok(())
}
/// Issue #14, a headless run's credential before the provider starts: the
/// confirmed key command for API key billing (`recipe`), or for the plan
/// login of a provider that supports API key billing the blanks that switch
/// a key off for this run. A plan run whose own arguments pass another
/// `--settings` is refused, because which of the two Claude Code reads last
/// is not decided here. Then the hooks write the session settings, and the
/// key variables are removed from what the provider inherits.
#[allow(clippy::too_many_arguments)]
fn apply_credentials(
    context: &WrapperContext<'_>,
    launch: &LaunchPlan,
    registered: &Message,
    port: u16,
    hooks: &mut SessionHooks,
    args: &mut Vec<String>,
    env: &mut BTreeMap<std::ffi::OsString, Option<std::ffi::OsString>>,
    recipe: Option<&crate::config::headless_billing::PrivateRecipe>,
) -> io::Result<()> {
    let plan = (recipe.is_none()
        && !launch.billing.is_api()
        && crate::config::headless_billing::api_key_supported(&launch.provider))
    .then(|| {
        launch::billing::plan_login_override(
            context.paths,
            context.home_dir,
            context.cwd,
            context.environment,
        )
    });
    if plan
        .as_ref()
        .is_some_and(|plan| launch::billing::plan_login_override_conflicts(plan, args))
    {
        return Err(crate::config::headless_billing::BillingError::PlanLoginOwnSettings.into());
    }
    let credential = match (recipe, &plan) {
        (Some(recipe), _) => Some(launch::billing::SessionCredential::Helper(recipe)),
        (None, Some(plan)) if plan.needs_settings() => {
            Some(launch::billing::SessionCredential::PlanLogin(plan))
        }
        _ => None,
    };
    apply_hooks(
        context,
        launch,
        registered,
        port,
        hooks,
        args,
        env,
        credential.as_ref(),
    )?;
    if let Some(plan) = &plan {
        plan.remove_environment(env);
    }
    Ok(())
}
/// The version line of the CLI this launch starts (`profile::version_variant`
/// has the cache and its cost). `None` when it cannot be read: the launch then
/// follows the definition as written. The version command gets the same
/// environment the provider would, without the session's own values.
async fn launch_version(
    context: &WrapperContext<'_>,
    provider: &str,
    probe: &launch::VersionProbe,
    cancel: &Cancellation,
) -> Option<String> {
    use crate::profile::version_variant::{self, VersionCache};
    let resolver = CommandResolver::new(context.paths, context.environment, context.cwd);
    let command = resolver
        .describe_provider(provider, probe.custom_argv.as_deref(), &probe.args)
        .ok()
        .flatten()?;
    let target = command
        .shell_shim
        .clone()
        .unwrap_or_else(|| command.executable.clone());
    let stamp = version_variant::stamp(Path::new(&target));
    let cache = VersionCache::new(context.paths);
    version_variant::detect(Some(&cache), stamp, || async {
        let child = launch::child_env(context.environment, "off", &[]);
        let plan = ProcessPlan {
            executable: command.executable.clone().into(),
            args: command.args.iter().cloned().map(Into::into).collect(),
            cwd: context.cwd.into(),
            env: overrides(context.environment, &child),
            stdin: vec![],
            timeout: version_variant::VERSION_TIMEOUT,
            output_cap: version_variant::VERSION_OUTPUT_CAP,
            pipe_drain_timeout: Duration::from_secs(1),
        };
        let output = crate::process::run_capped_with_options(
            &plan,
            cancel,
            crate::process::SpawnOptions {
                stderr_null: true,
                stdin_null: true,
                ..Default::default()
            },
        )
        .await
        .ok()?;
        let clean = output.outcome
            == (crate::process::ExitOutcome::Exited {
                code: Some(0),
                signal: None,
            });
        (clean && !output.stdout_truncated).then_some(output.stdout)
    })
    .await
}
/// A provider that declares version variants, run with a subscription profile,
/// is not started when its version could not be read (a timeout, a failing
/// `--version`): "unknown" would follow the definition as written, as a CLI of
/// the older version does, and the folders and service file that keep the
/// profile apart from the person's own settings would be left out (audit C22).
/// Without a profile an unknown version still launches as written.
fn require_readable_version(
    context: &WrapperContext<'_>,
    provider: &str,
    version: Option<&str>,
) -> io::Result<()> {
    if version.is_some_and(|line| !line.trim().is_empty()) {
        return Ok(());
    }
    if crate::profile::subscriptions::session_profile(
        context.paths,
        context.home_dir,
        context.config,
        provider,
        context.environment,
    )
    .is_none()
    {
        return Ok(());
    }
    Err(io::Error::other(
        "the version of this AI CLI could not be read, so the subscription profile cannot be kept apart from your own settings and the CLI was not started",
    ))
}
/// A version that was read but that no variant matches, and that is not an old
/// one either, is not run with a subscription profile as if it were the older
/// version: the profile's folders and service file would be left out (audit
/// C22). `matched` is what the launch selected for `version`.
fn require_matched_version(
    context: &WrapperContext<'_>,
    provider: &str,
    version: Option<&str>,
    launch: &LaunchPlan,
) -> io::Result<()> {
    let Some(line) = version.filter(|line| !line.trim().is_empty()) else {
        return Ok(());
    };
    if !launch.version_variant.is_empty()
        || crate::profile::version_variant::names_an_old_version(line)
        || crate::profile::subscriptions::session_profile(
            context.paths,
            context.home_dir,
            context.config,
            provider,
            context.environment,
        )
        .is_none()
    {
        return Ok(());
    }
    Err(io::Error::other(
        "the version of this AI CLI is not one this tool knows how to keep a subscription profile apart in, so the CLI was not started",
    ))
}
/// What this launch sets in the provider's own environment, and the restart
/// a subscription profile needs before it starts.
struct ProviderEnvironment {
    entries: Vec<String>,
    settle: Option<withhold::Settle>,
    /// Arguments to put in front of the launch's own (see `withhold::apply`).
    args: Vec<String>,
}
/// What this launch sets in the provider's own environment: the version
/// variant's model value and, for a session that runs with a subscription
/// profile, the folders that version keeps inside the profile
/// (`profile::subscriptions::variant_environment`, which also writes the
/// profile's background service file when it is missing) and, for a profile
/// that withholds the person's own skills and global instructions, what the
/// version declares for that (`withhold`). Those variables are added to the
/// protected names, so a PowerShell profile the launch loads before the
/// provider cannot move them either. An error stops the launch: going on
/// would share the person's own settings and service, or pass what the
/// profile withholds.
fn provider_environment(
    context: &WrapperContext<'_>,
    launch: &LaunchPlan,
) -> io::Result<ProviderEnvironment> {
    let mut out: Vec<String> = launch
        .provider_env
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    let mut protect: Vec<String> = Vec::new();
    if let Some(profile) = &launch.variant_profile {
        let folders = crate::profile::subscriptions::variant_environment(
            context.paths,
            context.home_dir,
            context.config,
            &launch.provider,
            context.environment,
            profile,
        )?;
        protect.extend(folders.iter().map(|(name, _)| name.clone()));
        out.extend(
            folders
                .iter()
                .map(|(name, value)| format!("{name}={value}")),
        );
    }
    let applied = withhold::apply(context, launch, &mut out, &mut protect)?;
    if !protect.is_empty() {
        out.push(super::launch_payload::protected_names_entry(
            context.environment,
            &protect,
        ));
    }
    Ok(ProviderEnvironment {
        entries: out,
        settle: applied.settle,
        args: applied.args,
    })
}
/// The effective Hub must already be running. Startup/discovery is owned by the
/// application caller; the wrapper never silently revives it during reconnect.
pub async fn run_cli(
    context: WrapperContext<'_>,
    provider: &str,
    args: &[String],
    cancel: &Cancellation,
) -> io::Result<WrapperResult> {
    // One load per launch: embedded + legacy + providers.d + overrides, the same
    // layers the Hub serves. An unreadable layer is reported, never fatal.
    let (provider_registry, registry_diagnostics) =
        launch::provider_registry_for_runtime(context.config, context.paths)
            .map_err(io::Error::other)?;
    {
        // The wrapper is its own process: its declarations come from the registry
        // it just loaded.
        let shared = std::sync::Arc::new(provider_registry.clone());
        crate::profile::declared::install_registry_source(std::sync::Arc::new(move || {
            Some(shared.clone())
        }));
    }
    // A provider that declares version variants (and only such a provider)
    // has its CLI's version read first: it decides how the model, the effort
    // and the login are passed. An unknown version launches as written.
    let version = match launch::version_probe(context.config, provider, &provider_registry) {
        Some(probe) => {
            let version = launch_version(&context, provider, &probe, cancel).await;
            require_readable_version(&context, provider, version.as_deref())?;
            Some(version)
        }
        None => None,
    };
    let mut launch = launch::prepare_launch_with_registry_for_version(
        context.config,
        provider,
        WrapperArgs::parse(args),
        &provider_registry,
        version.as_ref().and_then(|line| line.as_deref()),
        context.environment,
    )
    .map_err(io::Error::other)?;
    if let Some(line) = &version {
        require_matched_version(&context, provider, line.as_deref(), &launch)?;
    }
    if !launch.version_variant.is_empty() {
        // Why a chosen model or effort did not reach this version of the CLI
        // (for example a config environment the user set that is not a JSON
        // object). Reasons only, never a value.
        for reason in &launch.diagnostics {
            eprintln!("wrapper: {reason}");
        }
    }
    for reason in &registry_diagnostics {
        eprintln!("wrapper: {reason}");
    }
    launch.diagnostics.extend(registry_diagnostics);
    let provider_revision = provider_registry.revision().to_owned();
    let port = effective_port(&context)?;
    let write_timeout = Duration::from_secs(
        u64::try_from(context.config.hub.wrapper_send_write_timeout_sec)
            .ok()
            .filter(|v| *v > 0)
            .unwrap_or(5),
    );
    let connector = LoopbackConnector::new(port, context.config.token.clone(), write_timeout)?
        .with_local_proof(crate::hub::pin::cli_local_proof(context.config));
    let resolver = CommandResolver::new(context.paths, context.environment, context.cwd);
    // A version variant's model environment, profile folders and withheld
    // context go to this provider's own environment only, through the same
    // path as the session's other values. A withholding profile's arguments go
    // in front of the launch's own, before the command is described below.
    let provider_env = provider_environment(&context, &launch)?;
    if !provider_env.args.is_empty() {
        let own = std::mem::take(&mut launch.provider_args);
        launch.provider_args = provider_env.args.iter().cloned().chain(own).collect();
    }
    // Only describes the launch until registration: `prepare` below resolves
    // the provider again and starts nothing when it cannot be found (U19).
    let command = resolver.describe_provider(
        provider,
        launch.custom_argv.as_deref(),
        &launch.provider_args,
    )?;
    let selected_shell = select_launch_shell(&context, &launch, provider, &resolver)?;
    let color = if launch.headless {
        "off"
    } else {
        &context.config.hub.terminal_color
    };
    if let Some(settle) = &provider_env.settle {
        // Before the CLI starts: what it keeps running for the profile must
        // carry the profile's current setting (see `withhold`).
        withhold::settle(&context, &launch, settle, &provider_env.entries, cancel).await?;
    }
    let provider_env = provider_env.entries;
    let child = launch::child_env(context.environment, color, &provider_env);
    let mut process = ProcessPlan {
        executable: command
            .as_ref()
            .map(|command| command.executable.clone())
            .unwrap_or_default()
            .into(),
        args: command
            .iter()
            .flat_map(|command| command.args.iter().cloned().map(Into::into))
            .collect(),
        cwd: context.cwd.into(),
        env: overrides(context.environment, &child),
        stdin: vec![],
        timeout: Duration::ZERO,
        output_cap: 16 * 1024 * 1024,
        pipe_drain_timeout: Duration::from_secs(2),
    };
    super::startup::strip_provider_environment(&mut process);
    clear_inherited_raw_cmd_bootstrap(&mut process);
    let internal_launch_env = [
        super::launch_payload::RUNNER_ENV,
        super::launch_payload::PAYLOAD_ENV,
        super::launch_payload::CMD_RAW_BOOTSTRAP_ENV,
    ];
    for name in internal_launch_env {
        process.env.insert(name.into(), None);
    }
    let mut prepared_payload = None;
    if let (Some((mode, shell_executable)), Some(command)) = (&selected_shell, &command) {
        super::launch_payload::validate_inner_cmd(command)?;
        let payload = super::launch_payload::PreparedLaunchPayload::create(
            context.paths,
            command,
            context.cwd,
            launch.required_hooks.contains(&LaunchHook::Utf8Console),
            &child,
        )?;
        install_shell_bootstrap(&mut process, &context, mode, shell_executable, &payload)?;
        prepared_payload = Some(payload);
    }
    if launch.required_hooks.contains(&LaunchHook::NoGitHooks) {
        // Before registration: a bounded child whose repository config cannot
        // be read for the programs it names does not start (audit C09).
        disable_repository_programs(&context, &mut process, cancel).await?;
    }
    let session_shell = registration_shell(provider, selected_shell.as_ref(), command.as_ref());
    let registration = registration(&context, &launch, &session_shell, &provider_revision)?;
    let proof = env(context.environment, SPAWN_PROOF_ENV).map(str::to_owned);
    let mut owner_instruction_hash = None;
    let owner = match env(context.environment, super::iris_owner::OWNER_ENV) {
        Some(encoded) => {
            if proof.is_none()
                || launch.headless
                || launch.login_mode
                || launch.custom_argv.is_some()
                || launch.args.prompt_file.trim().is_empty()
            {
                return Err(io::Error::other(
                    "Iris owner requires a core-issued PTY execution",
                ));
            }
            let profile = env(context.environment, "MANY_AI_CLI_SUBSCRIPTION_ID")
                .filter(|s| !s.is_empty())
                .unwrap_or("default");
            let owner = super::iris_owner::DurableExecutionOwner::adopt(
                context.paths.root(),
                encoded,
                &launch.provider,
                profile,
            )?;
            owner_instruction_hash = Some(owner.instruction_hash().to_owned());
            Some(std::sync::Arc::new(owner) as std::sync::Arc<dyn runtime::ExecutionOwnerObserver>)
        }
        None => None,
    };
    if launch.headless {
        return run_headless(
            context,
            launch,
            registration,
            proof,
            process,
            port,
            write_timeout,
            &connector,
            cancel,
        )
        .await;
    }
    let mut hooks = SessionHooks::default();
    let mut prompt: Option<PreparedLaunchPrompt> = None;
    let mut options = WrapperOptions::new(registration, process);
    options.initial_proof = proof;
    options.execution_owner = owner;
    options.login_mode = launch.login_mode;
    if context.config.log.session_enabled {
        options.raw_log = Some(RawLogPolicy {
            paths: context.paths.clone(),
            max_bytes: context
                .config
                .log
                .session_max_size_mb
                .saturating_mul(1024 * 1024),
        });
    }
    options.auto_shutdown = context.config.hub.auto_shutdown;
    options.write_timeout = write_timeout;
    options.reconnect_grace =
        Duration::from_secs(context.config.hub.wrapper_reconnect_grace_sec.max(0) as u64);
    let result = runtime::run(
        options,
        &connector,
        &NativePtyFactory,
        cancel,
        |registered, process| {
            let mut args = launch.provider_args.clone();
            apply_hooks(
                &context,
                &launch,
                registered,
                port,
                &mut hooks,
                &mut args,
                &mut process.env,
                None,
            )?;
            if !launch.args.prompt_file.trim().is_empty() {
                let shim = resolver.launch_shell_shim(provider, launch.custom_argv.as_deref())?;
                let prepared = launch::prepare_launch_prompt(
                    context.paths,
                    &prompt_path(&context, &launch.args.prompt_file),
                    registered.session_id,
                    shim.as_deref(),
                    std::process::id(),
                )?;
                if let Some(expected) = owner_instruction_hash.as_deref() {
                    prepared.verify_source(expected)?;
                }
                if !prepared.arg.is_empty() {
                    args = launch::with_launch_prompt(&args, &prepared.arg);
                }
                prompt = Some(prepared);
            }
            let command =
                resolver.resolve_provider(provider, launch.custom_argv.as_deref(), &args)?;
            if let Some((mode, shell_executable)) = &selected_shell {
                super::launch_payload::validate_inner_cmd(&command)?;
                let payload = super::launch_payload::PreparedLaunchPayload::create(
                    context.paths,
                    &command,
                    context.cwd,
                    launch.required_hooks.contains(&LaunchHook::Utf8Console),
                    // What the hooks added to the plan is protected too.
                    &payload_environment(&child, &process.env),
                )?;
                install_shell_bootstrap(process, &context, mode, shell_executable, &payload)?;
                prepared_payload = Some(payload);
            } else {
                process.executable = command.executable.into();
                process.args = command.args.into_iter().map(Into::into).collect();
            }
            Ok(())
        },
    )
    .await;
    let cleanup = hooks.finish();
    drop(prompt);
    drop(prepared_payload);
    match result {
        Ok(result) => {
            cleanup?;
            Ok(result)
        }
        Err(error) => Err(error),
    }
}
#[allow(clippy::too_many_arguments)]
async fn run_headless(
    context: WrapperContext<'_>,
    launch: LaunchPlan,
    registration: Message,
    mut proof: Option<String>,
    mut process: ProcessPlan,
    port: u16,
    timeout: Duration,
    connector: &dyn HubConnector,
    cancel: &Cancellation,
) -> io::Result<WrapperResult> {
    let def = launch.headless_definition.as_ref().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "provider has no headless definition",
        )
    })?;
    let resolver = CommandResolver::new(context.paths, context.environment, context.cwd);
    let argument_prompt = crate::config::normalize_headless_prompt_via(&def.prompt_via) == "arg";
    let unsafe_prompt_transport = || {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "headless argument prompts cannot run through a Windows cmd shim; use a native executable or a provider with headless prompt_via=stdin",
        )
    };
    // Refuse before registration: cmd.exe reparses CRT-escaped arguments as
    // shell source. The interactive pointer transport is not a headless API.
    if argument_prompt
        && resolver
            .launch_shell_shim(&launch.provider, launch.custom_argv.as_deref())?
            .is_some()
    {
        return Err(unsafe_prompt_transport());
    }
    let (mut socket, registered) =
        register(connector, &registration, proof.as_deref(), timeout, cancel).await?;
    proof.take();
    // Progress is reported only for the run the Hub issued at registration.
    let run_id = registered_run_id(&registered);
    let api_billing = launch.billing.is_api();
    let mut hooks = SessionHooks::default();
    let mut args = launch.provider_args.clone();
    // API key billing (Issue #14): only a selection the Hub confirmed at this
    // registration, after the auth and version checks. A refusal ends the
    // session with a fixed reason; nothing has run.
    let recipe = if api_billing {
        let version_probe = (|| -> io::Result<ProcessPlan> {
            let command = resolver.resolve_provider(
                &launch.provider,
                launch.custom_argv.as_deref(),
                &["--version".to_owned()],
            )?;
            let mut probe = process.clone();
            probe.executable = command.executable.into();
            probe.args = command.args.into_iter().map(Into::into).collect();
            probe.stdin.clear();
            Ok(probe)
        })();
        let prepared = match version_probe {
            Ok(probe) => {
                launch::billing::prepare(
                    launch::billing::BillingContext {
                        paths: context.paths,
                        home_dir: context.home_dir,
                        cwd: context.cwd,
                        environment: context.environment,
                        launch: &launch,
                        registered: &registered,
                    },
                    &probe,
                    cancel,
                )
                .await
            }
            Err(_) => Err(crate::config::headless_billing::BillingError::UnsupportedVersion.into()),
        };
        match prepared {
            Ok(recipe) => Some(recipe),
            Err(error) => {
                let frame = start_failed(registered.session_id, &error);
                let _ = tokio::time::timeout(timeout, socket.send(&frame)).await;
                return Err(error);
            }
        }
    } else {
        None
    };
    // Plan login (the default): a provider that could bill a key is not
    // billed to one the environment or settings provide (Issue #14). That key
    // is switched off for this run only; the run is refused only when that
    // cannot be done for certain, with the reason on the dashboard.
    let applied = apply_credentials(
        &context,
        &launch,
        &registered,
        port,
        &mut hooks,
        &mut args,
        &mut process.env,
        recipe.as_ref(),
    );
    let budget_limit = recipe
        .as_ref()
        .map(crate::config::headless_billing::PrivateRecipe::max_budget_usd);
    drop(recipe);
    if let Err(error) = applied {
        if crate::config::headless_billing::BillingError::of(&error).is_some() {
            let frame = start_failed(registered.session_id, &error);
            let _ = tokio::time::timeout(timeout, socket.send(&frame)).await;
        }
        return Err(error);
    }
    if api_billing
        && let Err(error) = launch::billing::finish_args(
            &mut args,
            &launch.billing,
            budget_limit.unwrap_or_default(),
        )
    {
        let frame = start_failed(registered.session_id, &error);
        let _ = tokio::time::timeout(timeout, socket.send(&frame)).await;
        hooks.finish()?;
        return Err(error);
    }
    let prompt = launch::expand_prompt(
        &launch::take_prompt_file(context.paths, Path::new(launch.args.prompt_file.trim()))?,
        registered.session_id,
    );
    add_progress_args(&launch.provider, &def.format, &mut args);
    args = headless::build_argv(def, &args, &prompt);
    let command =
        match resolver.resolve_provider(&launch.provider, launch.custom_argv.as_deref(), &args) {
            Ok(command) => command,
            Err(error) => {
                // A provider that cannot be found ends the session the same
                // way as one that fails to start below (U19).
                let frame = start_failed(registered.session_id, &error);
                let _ = tokio::time::timeout(timeout, socket.send(&frame)).await;
                return Err(error);
            }
        };
    // Recheck the actual resolved command in case the shim changed while the
    // registration/prompt preparation above was awaiting work.
    if argument_prompt && command.shell_shim.is_some() {
        return Err(unsafe_prompt_transport());
    }
    process.executable = command.executable.into();
    process.args = command.args.into_iter().map(Into::into).collect();
    launch::set_session_environment(&mut process, &registered);
    let child_cancel = Cancellation::default();
    let output_cancel = child_cancel.clone();
    let (tx, mut outputs) = tokio::sync::mpsc::channel::<Vec<u8>>(1024);
    // Progress snapshots are coalesced to the latest; raw bytes never are.
    let (progress_tx, mut latest) = tokio::sync::watch::channel::<Option<HeadlessProgress>>(None);
    let progress_enabled = run_id.is_some();
    let spec = headless::Spec {
        process,
        prompt,
        prompt_via: def.prompt_via.clone(),
        format: def.format.clone(),
        // An API key run keeps no raw provider log (Issue #14).
        raw_logs: (context.config.log.session_enabled && !api_billing).then(|| headless::RawLogs {
            paths: context.paths.clone(),
            prefix: std::path::PathBuf::from("headless").join(format!(
                "{}_{}",
                launch.provider.replace(['/', '\\'], "_"),
                jiff::ZonedDateTime::now().strftime("%Y%m%d-%H%M%S.%3f")
            )),
        }),
        event_capacity: 1024,
    };
    let execution = headless::run_with_progress_mode(
        spec,
        run_id.unwrap_or_else(|| "unreported".into()),
        api_billing,
        &child_cancel,
        move |bytes| {
            if tx.try_send(bytes.to_vec()).is_err() {
                output_cancel.cancel();
            }
        },
        move |snapshot| {
            if progress_enabled {
                progress_tx.send_replace(Some(snapshot));
            }
        },
    );
    tokio::pin!(execution);
    let mut socket = Some(socket);
    let mut total = 0i64;
    let mut cancel_seen = false;
    let mut output_open = true;
    let mut progress_open = progress_enabled;
    let mut last_sequence = None;
    let result = loop {
        enum Event {
            Output(Option<Vec<u8>>),
            Progress(bool),
            Frame(io::Result<Box<Message>>),
            Done(io::Result<headless::RunResult>),
            Cancel,
        }
        let event = if let Some(socket) = socket.as_mut() {
            tokio::select! {
                result = &mut execution => Event::Done(result),
                _ = cancel.cancelled(), if !cancel_seen => Event::Cancel,
                bytes = outputs.recv(), if output_open => Event::Output(bytes),
                changed = latest.changed(), if progress_open => Event::Progress(changed.is_ok()),
                frame = socket.receive() => Event::Frame(frame.map(Box::new)),
            }
        } else {
            tokio::select! {
                result = &mut execution => Event::Done(result),
                _ = cancel.cancelled(), if !cancel_seen => Event::Cancel,
                bytes = outputs.recv(), if output_open => Event::Output(bytes),
            }
        };
        match event {
            Event::Done(result) => match result {
                Ok(result) => break result,
                Err(error) => {
                    if let Some(socket) = socket.as_mut() {
                        if let Some(frame) = next_progress_frame(
                            registered.session_id,
                            &mut latest,
                            &mut last_sequence,
                        ) {
                            let _ = tokio::time::timeout(timeout, socket.send(&frame)).await;
                        }
                        let frame = start_failed(registered.session_id, &error);
                        let _ = tokio::time::timeout(timeout, socket.send(&frame)).await;
                    }
                    return Err(error);
                }
            },
            Event::Progress(false) => progress_open = false,
            Event::Progress(true) => {
                if let Some(current) = socket.as_mut()
                    && let Some(frame) =
                        next_progress_frame(registered.session_id, &mut latest, &mut last_sequence)
                    && tokio::time::timeout(timeout, current.send(&frame))
                        .await
                        .map_or(true, |r| r.is_err())
                {
                    socket.take();
                }
            }
            Event::Cancel => {
                cancel_seen = true;
                child_cancel.cancel();
            }
            Event::Frame(Ok(frame)) if frame.r#type == "session_dismissed" => child_cancel.cancel(),
            Event::Frame(Ok(frame)) if frame.r#type == "hub_shutdown" => {
                socket.take();
            }
            Event::Frame(Err(_)) => {
                socket.take();
            }
            Event::Frame(Ok(_)) => {}
            Event::Output(Some(bytes)) => {
                total += bytes.len() as i64;
                if let Some(current) = socket.as_mut() {
                    let frame = Message {
                        r#type: "pty_data".into(),
                        session_id: registered.session_id,
                        data: bytes,
                        ..Default::default()
                    };
                    if tokio::time::timeout(timeout, current.send(&frame))
                        .await
                        .map_or(true, |r| r.is_err())
                    {
                        socket.take();
                    }
                }
            }
            Event::Output(None) => {
                output_open = false;
            }
        }
    };
    if let Some(mut socket) = socket {
        while let Ok(bytes) = outputs.try_recv() {
            total += bytes.len() as i64;
            let _ = tokio::time::timeout(
                timeout,
                socket.send(&Message {
                    r#type: "pty_data".into(),
                    session_id: registered.session_id,
                    data: bytes,
                    ..Default::default()
                }),
            )
            .await;
        }
        // The final snapshot precedes the end frame so the card freezes on it.
        if let Some(frame) =
            next_progress_frame(registered.session_id, &mut latest, &mut last_sequence)
        {
            let _ = tokio::time::timeout(timeout, socket.send(&frame)).await;
        }
        let final_text = if result.timed_out {
            "[error] run timed out\r\n".into()
        } else if result.canceled {
            "[error] run was stopped\r\n".into()
        } else {
            format!("[result] exit={}\r\n", result.exit_code)
        };
        let final_frame = Message {
            r#type: "pty_data".into(),
            session_id: registered.session_id,
            data: final_text.as_bytes().to_vec(),
            ..Default::default()
        };
        total += final_frame.data.len() as i64;
        let _ = tokio::time::timeout(timeout, socket.send(&final_frame)).await;
        let frame = Message {
            r#type: "session_end".into(),
            session_id: registered.session_id,
            state: result.state.clone(),
            exit_code: i64::from(result.exit_code),
            ..Default::default()
        };
        let _ = tokio::time::timeout(timeout, socket.send(&frame)).await;
    }
    hooks.finish()?;
    Ok(WrapperResult {
        session_id: registered.session_id,
        exit: PtyExit {
            code: i64::from(result.exit_code),
            signal: String::new(),
            forced: result.canceled || result.timed_out,
        },
        reconnects: 0,
        output_bytes: total,
    })
}

/// Claude reports response boundaries and token usage only with partial
/// messages; without them the last utterance and the estimate stay unknown.
fn add_progress_args(provider: &str, format: &str, args: &mut Vec<String>) {
    const PARTIAL: &str = "--include-partial-messages";
    if provider == "claude"
        && format == crate::config::HEADLESS_FORMAT_CLAUDE_STREAM_JSON
        && !args.iter().any(|arg| arg == PARTIAL)
    {
        args.push(PARTIAL.into());
    }
}
/// The run identity the Hub issued for this headless registration. Anything
/// else (an older Hub, an unexpected payload) disables progress reporting
/// without stopping the run.
fn registered_run_id(registered: &Message) -> Option<String> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct RegistrationData {
        headless_run_id: String,
        /// Read by `launch::billing::hub_confirmed` (Issue #14).
        #[serde(default)]
        #[allow(dead_code)]
        headless_billing: Option<serde::de::IgnoredAny>,
    }
    if registered.data.is_empty() || registered.data.len() > 1024 {
        return None;
    }
    let data: RegistrationData = serde_json::from_slice(&registered.data).ok()?;
    HeadlessProgress::new(data.headless_run_id.clone(), 0)
        .validate()
        .ok()?;
    Some(data.headless_run_id)
}
/// The latest unsent snapshot as a headless_progress frame. The payload uses
/// the frozen Message's existing base64 data bytes.
fn next_progress_frame(
    session_id: i64,
    latest: &mut tokio::sync::watch::Receiver<Option<HeadlessProgress>>,
    last_sequence: &mut Option<u64>,
) -> Option<Message> {
    let value = latest.borrow_and_update().clone()?;
    if last_sequence.is_some_and(|sent| value.sequence <= sent) {
        return None;
    }
    let frame = headless_progress_frame(session_id, &value)?;
    *last_sequence = Some(value.sequence);
    Some(frame)
}
fn headless_progress_frame(session_id: i64, value: &HeadlessProgress) -> Option<Message> {
    value.validate().ok()?;
    let data = serde_json::to_vec(value).ok()?;
    if data.len() > crate::orchestration::headless_progress::MAX_PROGRESS_BYTES {
        return None;
    }
    Some(Message {
        r#type: "headless_progress".into(),
        session_id,
        data,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        process::execpath::ResolvedCommand,
        wrapper::launch_payload::{PAYLOAD_ENV, PreparedLaunchPayload},
    };

    #[test]
    fn registration_shell_describes_the_actual_launch_path() {
        let direct = ResolvedCommand {
            executable: r"C:\synthetic\codex.exe".into(),
            args: vec![],
            shell_shim: None,
        };
        assert_eq!(registration_shell("codex", None, Some(&direct)), "direct");
        let explicit = ("pwsh".into(), r"C:\PowerShell\pwsh.exe".into());
        assert_eq!(
            registration_shell("codex", Some(&explicit), Some(&direct)),
            r"C:\PowerShell\pwsh.exe"
        );
        let shim = ResolvedCommand {
            executable: r"C:\Windows\System32\cmd.exe".into(),
            args: vec!["/c".into(), r"C:\synthetic\codex.cmd".into()],
            shell_shim: Some(r"C:\synthetic\codex.cmd".into()),
        };
        assert_eq!(
            registration_shell("codex", None, Some(&shim)),
            r"C:\Windows\System32\cmd.exe"
        );
        assert_eq!(
            registration_shell("shell", None, Some(&direct)),
            r"C:\synthetic\codex.exe"
        );
        // A provider that is not found registers as a direct launch, which
        // then ends as "not found in PATH" instead of starting anything.
        assert_eq!(registration_shell("codex", None, None), "direct");
        assert_eq!(
            registration_shell("codex", Some(&explicit), None),
            r"C:\PowerShell\pwsh.exe"
        );
    }
    #[test]
    fn a_plan_run_whose_key_settings_cannot_be_written_says_why_without_the_path() {
        use crate::config::headless_billing::BillingError;
        let file_error = || io::Error::other(r"C:\synthetic\claude-settings-9.json: denied");
        let plan = launch::billing::PlanLoginOverride::default();
        let credential = launch::billing::SessionCredential::PlanLogin(&plan);
        for (bounded, expected) in [
            (false, BillingError::PlanLoginSettingsUnwritable),
            // The bounded tier's own settings failing is not the key's blanks.
            (true, BillingError::SessionSettingsFailed),
        ] {
            let mapped = credential_settings_failed(Some(&credential), bounded, file_error());
            assert_eq!(BillingError::of(&mapped), Some(expected));
            assert!(!mapped.to_string().contains("synthetic"));
            assert_eq!(start_failed(9, &mapped).reason, expected.reason_code());
        }
        // Without a plan run's blanks the original error stays.
        assert!(
            credential_settings_failed(None, true, file_error())
                .to_string()
                .contains("denied")
        );
    }

    #[test]
    fn start_failed_carries_the_billing_refusal_reason_for_the_dashboard() {
        use crate::config::headless_billing::BillingError;
        for error in [
            BillingError::PlanLoginOwnSettings,
            BillingError::AuthConflict,
            BillingError::BudgetOverLimit,
        ] {
            let frame = start_failed(4, &error.into());
            assert_eq!(frame.r#type, "session_end");
            assert_eq!(frame.state, "error");
            assert_eq!(frame.reason, error.reason_code());
        }
        let missing = io::Error::new(io::ErrorKind::NotFound, "synthetic");
        assert_eq!(start_failed(4, &missing).reason, "exec_not_found");
        assert_eq!(start_failed(4, &io::Error::other("synthetic")).reason, "");
    }

    /// The plan login wiring of a headless Claude run (Issue #14), through the
    /// same function `run_headless` calls: a key in the environment is
    /// removed from what the provider inherits, and the run's one session
    /// settings file blanks the key sources, whether or not a key was found.
    /// Synthetic names and values only.
    #[test]
    fn a_plan_login_headless_run_switches_the_key_off_in_its_env_and_settings() {
        use crate::config::headless_billing::BillingError;
        let temp = tempfile::tempdir().unwrap();
        let runtime = temp.path().join("runtime");
        let installed = temp.path().join("installed");
        let home = temp.path().join("runtime").join("home");
        let cwd = temp.path().join("runtime").join("project");
        for directory in [&runtime, &installed, &home, &cwd] {
            std::fs::create_dir_all(directory).unwrap();
        }
        let paths = RuntimePaths::trial(&runtime, 49441, &installed).unwrap();
        let config = Config::default();
        let executable = temp.path().join("synthetic-runner.exe");
        let launch_for = |provider: &str| {
            launch::prepare_launch(
                &config,
                provider,
                WrapperArgs {
                    headless: true,
                    ..Default::default()
                },
            )
            .unwrap()
        };
        let registered = Message {
            session_id: 9,
            ..Default::default()
        };
        const KEY: &str = "synthetic-not-a-key";
        struct Outcome {
            result: io::Result<()>,
            env: BTreeMap<std::ffi::OsString, Option<std::ffi::OsString>>,
            settings: Option<serde_json::Value>,
            settings_flags: usize,
        }
        let run = |provider: &str, environment: Vec<String>, args: Vec<String>| {
            let context = WrapperContext {
                config: &config,
                paths: &paths,
                cwd: &cwd,
                executable: &executable,
                environment: &environment,
                shell: "synthetic-shell",
                terminal_size: TerminalSize { cols: 80, rows: 24 },
                home_dir: &home,
            };
            let launch = launch_for(provider);
            let mut env = overrides(&environment, &environment);
            let mut args = args;
            let mut hooks = SessionHooks::default();
            let result = apply_credentials(
                &context,
                &launch,
                &registered,
                49441,
                &mut hooks,
                &mut args,
                &mut env,
                None,
            );
            let settings = args
                .iter()
                .position(|arg| arg == "--settings")
                .and_then(|index| args.get(index + 1))
                .filter(|path| Path::new(path).is_absolute())
                .map(|path| serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap());
            let outcome = Outcome {
                result,
                env,
                settings,
                settings_flags: args.iter().filter(|arg| *arg == "--settings").count(),
            };
            hooks.finish().unwrap();
            outcome
        };
        let inherited = |env: &BTreeMap<std::ffi::OsString, Option<std::ffi::OsString>>,
                         name: &str| {
            env.get(std::ffi::OsStr::new(name)).cloned()
        };
        // A key in the environment: removed for the provider, and the run's
        // own settings carry the blanks.
        let found = run(
            "claude",
            vec![
                format!("ANTHROPIC_API_KEY={KEY}"),
                "CLAUDE_CODE_API_KEY_FILE_DESCRIPTOR=9".into(),
            ],
            vec![],
        );
        found.result.unwrap();
        assert_eq!(inherited(&found.env, "ANTHROPIC_API_KEY"), Some(None));
        assert_eq!(
            inherited(&found.env, "CLAUDE_CODE_API_KEY_FILE_DESCRIPTOR"),
            Some(None)
        );
        assert_eq!(found.settings_flags, 1);
        let settings = found.settings.unwrap();
        assert_eq!(settings["apiKeyHelper"], "");
        assert_eq!(settings["env"]["ANTHROPIC_API_KEY"], "");
        assert!(!settings.to_string().contains(KEY));
        // Nothing found (or a settings file too large to read): the blanks are
        // written all the same.
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        std::fs::write(
            home.join(".claude").join("settings.json"),
            format!(
                r#"{{"apiKeyHelper":"synthetic-do-not-execute","padding":"{}"}}"#,
                "x".repeat(200 * 1024)
            ),
        )
        .unwrap();
        let quiet = run("claude", vec![], vec![]);
        quiet.result.unwrap();
        assert_eq!(quiet.settings_flags, 1);
        assert_eq!(quiet.settings.unwrap()["apiKeyHelper"], "");
        // The run's own --settings would compete with the blanks: refused,
        // with the reason the dashboard shows.
        for own in [
            vec!["--settings".to_owned(), "other.json".to_owned()],
            vec!["--settings=other.json".to_owned()],
        ] {
            let refused = run("claude", vec![format!("ANTHROPIC_API_KEY={KEY}")], own);
            let error = refused.result.unwrap_err();
            assert_eq!(
                BillingError::of(&error),
                Some(BillingError::PlanLoginOwnSettings)
            );
            assert_eq!(
                start_failed(9, &error).reason,
                BillingError::PlanLoginOwnSettings.reason_code()
            );
        }
        let to_gateway = || {
            vec![
                format!("ANTHROPIC_API_KEY={KEY}"),
                "ANTHROPIC_BASE_URL=http://127.0.0.1:9".to_owned(),
            ]
        };
        // While the person's own settings cannot be read (too large), whether
        // they replace the gateway in the environment is not decided: the key
        // is switched off.
        let undecided = run("claude", to_gateway(), vec![]);
        undecided.result.unwrap();
        assert_eq!(inherited(&undecided.env, "ANTHROPIC_API_KEY"), Some(None));
        assert_eq!(undecided.settings.unwrap()["apiKeyHelper"], "");
        std::fs::remove_file(home.join(".claude").join("settings.json")).unwrap();
        // Another endpoint (a local model route or the person's gateway)
        // keeps its key and its settings as before.
        let gateway = run("claude", to_gateway(), vec![]);
        gateway.result.unwrap();
        assert_eq!(
            inherited(&gateway.env, "ANTHROPIC_API_KEY"),
            Some(Some(KEY.into()))
        );
        assert!(
            gateway
                .settings
                .is_none_or(|settings| settings.get("apiKeyHelper").is_none())
        );
        // The same gateway written in the person's Claude settings instead of
        // the environment: the key and the settings stay as before as well.
        std::fs::write(
            home.join(".claude").join("settings.json"),
            r#"{"apiKeyHelper":"synthetic-do-not-execute","env":{"ANTHROPIC_BASE_URL":"https://gateway.invalid"}}"#,
        )
        .unwrap();
        let gateway = run("claude", vec![format!("ANTHROPIC_API_KEY={KEY}")], vec![]);
        gateway.result.unwrap();
        assert_eq!(
            inherited(&gateway.env, "ANTHROPIC_API_KEY"),
            Some(Some(KEY.into()))
        );
        assert!(
            gateway
                .settings
                .is_none_or(|settings| settings.get("apiKeyHelper").is_none())
        );
        // The same gateway written only in the project's settings does not
        // count (anyone can write those into a repository): the key is
        // switched off.
        std::fs::create_dir_all(cwd.join(".claude")).unwrap();
        std::fs::rename(
            home.join(".claude").join("settings.json"),
            cwd.join(".claude").join("settings.json"),
        )
        .unwrap();
        let project = run("claude", vec![format!("ANTHROPIC_API_KEY={KEY}")], vec![]);
        project.result.unwrap();
        assert_eq!(inherited(&project.env, "ANTHROPIC_API_KEY"), Some(None));
        assert_eq!(project.settings.unwrap()["apiKeyHelper"], "");
        // A provider without API key billing is not touched.
        let other = run("codex", vec![format!("ANTHROPIC_API_KEY={KEY}")], vec![]);
        other.result.unwrap();
        assert_eq!(
            inherited(&other.env, "ANTHROPIC_API_KEY"),
            Some(Some(KEY.into()))
        );
        assert_eq!(other.settings_flags, 0);
    }

    #[test]
    fn shell_mode_bypasses_shell_headless_login_usage_and_subscription_auxiliary_flows() {
        assert!(launch_shell_eligible("codex", false, false, &[]));
        assert!(!launch_shell_eligible("shell", false, false, &[]));
        assert!(!launch_shell_eligible("codex", true, false, &[]));
        assert!(!launch_shell_eligible("codex", false, true, &[]));
        assert!(!launch_shell_eligible(
            "codex",
            false,
            false,
            &["MANY_AI_CLI_USAGE_PROBE=1".into()]
        ));
        assert!(!launch_shell_eligible(
            "codex",
            false,
            false,
            &["MANY_AI_CLI_SUBSCRIPTION_LOGIN=1".into()]
        ));
    }

    #[test]
    fn inherited_raw_cmd_marker_is_cleared_before_auto_resolution() {
        let marker = crate::wrapper::launch_payload::CMD_RAW_BOOTSTRAP_ENV;
        let mut process = ProcessPlan {
            executable: "synthetic-provider".into(),
            args: vec![],
            cwd: std::path::PathBuf::from("C:/synthetic"),
            env: BTreeMap::from([(
                "many_ai_cli_internal_cmd_raw_bootstrap".into(),
                Some("v1".into()),
            )]),
            stdin: vec![],
            timeout: Duration::ZERO,
            output_cap: 1024,
            pipe_drain_timeout: Duration::from_secs(1),
        };
        clear_inherited_raw_cmd_bootstrap(&mut process);
        assert_eq!(process.env.get(std::ffi::OsStr::new(marker)), Some(&None));
        assert!(process.env.keys().all(|key| {
            !key.to_string_lossy().eq_ignore_ascii_case(marker)
                || key == std::ffi::OsStr::new(marker)
        }));
    }

    fn shell_test_context<'a>(
        config: &'a Config,
        paths: &'a RuntimePaths,
        cwd: &'a Path,
        executable: &'a Path,
    ) -> WrapperContext<'a> {
        WrapperContext {
            config,
            paths,
            cwd,
            executable,
            environment: &[],
            shell: "synthetic-shell",
            terminal_size: crate::proto::core::TerminalSize { cols: 80, rows: 24 },
            home_dir: cwd,
        }
    }

    #[test]
    fn post_hook_payload_replaces_pre_registration_payload_and_failed_setup_cleans_up() {
        let temp = tempfile::tempdir().unwrap();
        let runtime = temp.path().join("runtime");
        std::fs::create_dir(&runtime).unwrap();
        let installed = temp.path().join("installed");
        std::fs::create_dir(&installed).unwrap();
        let paths = RuntimePaths::trial(&runtime, 49440, &installed).unwrap();
        let config = Config::default();
        let executable = temp.path().join("synthetic-runner.exe");
        let context = shell_test_context(&config, &paths, temp.path(), &executable);
        let command = |args: &[&str]| ResolvedCommand {
            executable: "synthetic-provider".into(),
            args: args.iter().map(|arg| (*arg).into()).collect(),
            shell_shim: None,
        };
        let mut process = ProcessPlan {
            executable: "synthetic-provider".into(),
            args: vec!["before-hooks".into()],
            cwd: temp.path().into(),
            env: BTreeMap::new(),
            stdin: vec![],
            timeout: Duration::ZERO,
            output_cap: 1024,
            pipe_drain_timeout: Duration::from_secs(1),
        };
        let initial = PreparedLaunchPayload::create(
            &paths,
            &command(&["before-hooks"]),
            temp.path(),
            false,
            &[],
        )
        .unwrap();
        let initial_path = initial.path().to_owned();
        install_shell_bootstrap(
            &mut process,
            &context,
            "pwsh",
            r"C:\synthetic\pwsh.exe",
            &initial,
        )
        .unwrap();
        let after_hooks = PreparedLaunchPayload::create(
            &paths,
            &command(&["after", "hook", "and prompt"]),
            temp.path(),
            true,
            &[],
        )
        .unwrap();
        let after_hooks_path = after_hooks.path().to_owned();
        install_shell_bootstrap(
            &mut process,
            &context,
            "pwsh",
            r"C:\synthetic\pwsh.exe",
            &after_hooks,
        )
        .unwrap();
        drop(initial);
        assert!(!initial_path.exists());
        assert!(after_hooks_path.exists());
        let active_path = process
            .env
            .get(std::ffi::OsStr::new(PAYLOAD_ENV))
            .and_then(Option::as_deref)
            .unwrap();
        assert_eq!(active_path, after_hooks_path.as_os_str());
        drop(after_hooks);
        assert!(!after_hooks_path.exists());

        let failed_path = {
            let payload = PreparedLaunchPayload::create(
                &paths,
                &command(&["synthetic"]),
                temp.path(),
                false,
                &[],
            )
            .unwrap();
            let path = payload.path().to_owned();
            let invalid_runner = Path::new(r"C:\synthetic\100%\runner.exe");
            let failed_context = shell_test_context(&config, &paths, temp.path(), invalid_runner);
            assert!(
                install_shell_bootstrap(
                    &mut process,
                    &failed_context,
                    "cmd",
                    r"C:\Windows\System32\cmd.exe",
                    &payload,
                )
                .is_err()
            );
            path
        };
        assert!(!failed_path.exists());
        assert!(process.env.contains_key(std::ffi::OsStr::new(PAYLOAD_ENV)));
    }

    /// Audit C09 (D03): the payload a PowerShell launch restores from protects
    /// the Git settings the hooks put in the plan, not only what the provider
    /// environment held before the hooks ran. Synthetic folders only.
    #[test]
    fn the_powershell_payload_protects_what_the_hooks_added_to_the_plan() {
        let temp = tempfile::tempdir().unwrap();
        let runtime = temp.path().join("runtime");
        std::fs::create_dir(&runtime).unwrap();
        let installed = temp.path().join("installed");
        std::fs::create_dir(&installed).unwrap();
        let paths = RuntimePaths::trial(&runtime, 49441, &installed).unwrap();
        let child = vec!["SYNTHETIC_PLAIN=kept".to_owned()];
        let names_of = |environment: &[String]| -> Vec<String> {
            let payload = PreparedLaunchPayload::create(
                &paths,
                &ResolvedCommand {
                    executable: "synthetic-provider".into(),
                    args: vec![],
                    shell_shim: None,
                },
                temp.path(),
                false,
                environment,
            )
            .unwrap();
            let decoded: serde_json::Value =
                serde_json::from_slice(&std::fs::read(payload.path()).unwrap()).unwrap();
            decoded["protected_environment_names"]
                .as_array()
                .unwrap()
                .iter()
                .map(|name| name.as_str().unwrap().to_owned())
                .collect()
        };
        // What the payload was made from before the hooks: no Git setting.
        let before = names_of(&child);
        assert!(!before.iter().any(|n| n.starts_with("GIT_")));
        // The hooks' environment: protected.
        let mut env = BTreeMap::new();
        crate::process::git::disable_hooks(&mut env);
        env.insert("SYNTHETIC_PLAIN".into(), Some("changed".into()));
        let after = names_of(&payload_environment(&child, &env));
        for name in [
            "GIT_CONFIG_COUNT",
            "GIT_CONFIG_KEY_0",
            "GIT_CONFIG_VALUE_0",
            "GIT_NO_LAZY_FETCH",
            "GIT_ALLOW_PROTOCOL",
        ] {
            assert!(after.iter().any(|n| n == name), "{name}: {after:?}");
        }
        // A variable the hooks did not add is not newly protected.
        assert!(!after.iter().any(|n| n == "SYNTHETIC_PLAIN"));
    }

    /// Audit C22: a version that cannot be read does not start a CLI with a
    /// subscription profile as if it were the older version.
    #[test]
    fn an_unreadable_version_stops_a_profile_launch_but_not_a_plain_one() {
        let temp = tempfile::tempdir().unwrap();
        let runtime = temp.path().join("runtime");
        let installed = temp.path().join("installed");
        let home = runtime.join("home");
        let cwd = runtime.join("project");
        for directory in [&runtime, &installed, &home, &cwd] {
            std::fs::create_dir_all(directory).unwrap();
        }
        let paths = RuntimePaths::trial(&runtime, 49443, &installed).unwrap();
        let mut config = Config::defaults(&paths);
        config.subscriptions.insert(
            "opencode".into(),
            vec![crate::config::SubscriptionProfile {
                id: "work".into(),
                ..Default::default()
            }],
        );
        let (environment, _) = crate::profile::subscriptions::SubscriptionLauncher::new(
            paths.clone(),
            home.clone(),
            runtime.clone(),
        )
        .launch(&config, "opencode", "work", &[])
        .unwrap();
        let executable = temp.path().join("synthetic-runner.exe");
        let context = |environment: &'static [String]| WrapperContext {
            config: &config,
            paths: &paths,
            cwd: &cwd,
            executable: &executable,
            environment,
            shell: "synthetic-shell",
            terminal_size: TerminalSize { cols: 80, rows: 24 },
            home_dir: &home,
        };
        let with_profile: &'static [String] = Box::leak(environment.into_boxed_slice());
        let profile = context(with_profile);
        assert!(require_readable_version(&profile, "opencode", None).is_err());
        assert!(require_readable_version(&profile, "opencode", Some("  ")).is_err());
        assert!(require_readable_version(&profile, "opencode", Some("opencode v2.5.1")).is_ok());
        assert!(require_readable_version(&profile, "opencode", Some("1.19.5")).is_ok());
        // No profile in the environment: an unknown version launches as written.
        let plain = context(&[]);
        assert!(require_readable_version(&plain, "opencode", None).is_ok());
        // A version that was read: v2 (a variant matches) and v1 pass; a line that
        // no variant matches and that is no old version does not run a profile.
        let registry = launch::provider_registry_for_config(&config).unwrap();
        let planned = |line: &str| {
            launch::prepare_launch_with_registry_for_version(
                &config,
                "opencode",
                WrapperArgs::parse(&[]),
                &registry,
                Some(line),
                with_profile,
            )
            .unwrap()
        };
        for (line, allowed) in [
            ("opencode v2.5.1", true),
            ("1.19.5", true),
            ("opencode v0.9.0", true),
            ("nightly-build", false),
            ("opencode", false),
        ] {
            let plan = planned(line);
            assert_eq!(
                require_matched_version(&profile, "opencode", Some(line), &plan).is_ok(),
                allowed,
                "{line}"
            );
            // Without a profile every version launches as before.
            assert!(require_matched_version(&plain, "opencode", Some(line), &plan).is_ok());
        }
    }

    /// OpenCode v2 with a subscription profile: the interactive session, a
    /// headless run and the login get the profile's own settings and state
    /// folders, which a PowerShell profile cannot move; v1 and a session
    /// without a profile get nothing new. Synthetic folders only; no CLI runs.
    #[test]
    fn a_v2_profile_session_gets_its_folders_and_v1_gets_nothing_new() {
        let temp = tempfile::tempdir().unwrap();
        let runtime = temp.path().join("runtime");
        let installed = temp.path().join("installed");
        let home = runtime.join("home");
        let cwd = runtime.join("project");
        for directory in [&runtime, &installed, &home, &cwd] {
            std::fs::create_dir_all(directory).unwrap();
        }
        let paths = RuntimePaths::trial(&runtime, 49442, &installed).unwrap();
        let mut config = Config::defaults(&paths);
        config.subscriptions.insert(
            "opencode".into(),
            vec![crate::config::SubscriptionProfile {
                id: "work".into(),
                ..Default::default()
            }],
        );
        let (mut environment, _) = crate::profile::subscriptions::SubscriptionLauncher::new(
            paths.clone(),
            home.clone(),
            runtime.clone(),
        )
        .launch(&config, "opencode", "work", &[])
        .unwrap();
        let folder = crate::profile::subscriptions::profile_environment(
            &paths, &home, &config, "opencode", "work",
        )
        .unwrap()
        .1;
        // What the Hub protects for this session.
        environment.push(format!(
            "{}={}",
            crate::wrapper::launch_payload::PROTECTED_ENV_NAMES_ENV,
            serde_json::to_string(&["XDG_DATA_HOME", "MANY_AI_CLI_SUBSCRIPTION_ID"]).unwrap()
        ));
        // A settings folder of OpenCode's own variable from outside the
        // profile (the person's, or a trial runtime's): OpenCode 2 would read
        // its service file there instead, so every profile would share a port.
        environment.push("OPENCODE_CONFIG_DIR=synthetic-shared-settings".into());
        let executable = temp.path().join("synthetic-runner.exe");
        let context = WrapperContext {
            config: &config,
            paths: &paths,
            cwd: &cwd,
            executable: &executable,
            environment: &environment,
            shell: "synthetic-shell",
            terminal_size: TerminalSize { cols: 80, rows: 24 },
            home_dir: &home,
        };
        let registry = launch::provider_registry_for_config(&config).unwrap();
        let plan = |version: &str, args: &[&str]| {
            launch::prepare_launch_with_registry_for_version(
                &config,
                "opencode",
                WrapperArgs::parse(&args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>()),
                &registry,
                Some(version),
                &environment,
            )
            .unwrap()
        };
        let value = |entries: &[String], name: &str| {
            entries
                .iter()
                .rev()
                .find_map(|e| e.strip_prefix(&format!("{name}=")).map(str::to_owned))
        };

        // v1: only what the launch passed before (nothing here).
        assert!(
            provider_environment(&context, &plan("1.19.5", &[]))
                .unwrap()
                .entries
                .is_empty()
        );
        assert!(!folder.join("config").exists());
        assert!(!folder.join("state").exists());

        for args in [
            &["--model=synthetic-plan/model-one"][..],
            &["--model=synthetic-plan/model-one", "--headless"],
            &["--subscription-login"],
        ] {
            let out = provider_environment(&context, &plan("opencode v2.5.1", args))
                .unwrap()
                .entries;
            // A profile without the withhold setting passes them, as before.
            assert!(value(&out, "OPENCODE_DISABLE_CLAUDE_CODE").is_none());
            assert_eq!(
                value(&out, "XDG_CONFIG_HOME").as_deref(),
                Some(folder.join("config").to_string_lossy().as_ref()),
                "{args:?}"
            );
            assert_eq!(
                value(&out, "XDG_STATE_HOME").as_deref(),
                Some(folder.join("state").to_string_lossy().as_ref()),
                "{args:?}"
            );
            let settings = folder.join("config").join("opencode");
            assert_eq!(
                value(&out, "OPENCODE_CONFIG_DIR").as_deref(),
                Some(settings.to_string_lossy().as_ref()),
                "{args:?}"
            );
            // The data folder stays the profile folder the Hub set.
            assert!(value(&out, "XDG_DATA_HOME").is_none(), "{args:?}");
            let child = launch::child_env(&environment, "off", &out);
            assert_eq!(
                value(&child, "XDG_DATA_HOME").as_deref(),
                Some(folder.to_string_lossy().as_ref())
            );
            // The profile's settings folder wins over the one from outside.
            assert_eq!(
                value(&child, "OPENCODE_CONFIG_DIR").as_deref(),
                Some(settings.to_string_lossy().as_ref())
            );
            // The payload a PowerShell launch reads protects all of them.
            let payload = PreparedLaunchPayload::create(
                &paths,
                &ResolvedCommand {
                    executable: r"C:\synthetic\opencode.exe".into(),
                    args: vec![],
                    shell_shim: None,
                },
                &cwd,
                false,
                &child,
            )
            .unwrap();
            let decoded: serde_json::Value =
                serde_json::from_slice(&std::fs::read(payload.path()).unwrap()).unwrap();
            let names = decoded["protected_environment_names"].as_array().unwrap();
            for name in [
                "XDG_DATA_HOME",
                "XDG_CONFIG_HOME",
                "XDG_STATE_HOME",
                "OPENCODE_CONFIG_DIR",
            ] {
                assert!(names.iter().any(|n| n == name), "{name}: {names:?}");
            }
        }
        let service: serde_json::Value = serde_json::from_slice(
            &std::fs::read(folder.join("config").join("opencode").join("service.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(service["port"], 28895);

        // Without the profile in the environment, v2 gets nothing new either.
        let plain = WrapperContext {
            environment: &[],
            ..context
        };
        assert!(
            provider_environment(&plain, &plan("opencode v2.5.1", &[]))
                .unwrap()
                .entries
                .is_empty()
        );
    }
}

#[cfg(test)]
mod progress_boundary_tests {
    use super::*;
    use crate::orchestration::headless_progress::{decode_progress, safe_excerpt};

    #[test]
    fn registration_run_id_is_hub_issued_and_progress_uses_the_existing_byte_contract() {
        let mut registered = Message {
            session_id: 12,
            ..Default::default()
        };
        assert_eq!(registered_run_id(&registered), None);
        registered.data = br#"{"headless_run_id":"12:8"}"#.to_vec();
        assert_eq!(registered_run_id(&registered).as_deref(), Some("12:8"));
        registered.data = br#"{"headless_run_id":"12:8","api_key":"PRIVATE_SENTINEL"}"#.to_vec();
        assert_eq!(registered_run_id(&registered), None);
        registered.data = br#"{"headless_run_id":"not a run id"}"#.to_vec();
        assert_eq!(registered_run_id(&registered), None);

        let mut progress = HeadlessProgress::new("12:8".into(), 1);
        progress.sequence = 1;
        progress.last_assistant = safe_excerpt("API_KEY=synthetic_secret_123456", 512);
        let frame = headless_progress_frame(12, &progress).unwrap();
        let serialized = serde_json::to_value(&frame).unwrap();
        assert_eq!(serialized["type"], "headless_progress");
        // The generated Message keeps its base64 data field.
        assert!(serialized["data"].is_string());
        let restored =
            crate::proto::decode_wire::<Message>(&serde_json::to_vec(&frame).unwrap()).unwrap();
        assert_eq!(decode_progress(&restored.data).unwrap(), progress);
        assert!(
            !String::from_utf8(restored.data)
                .unwrap()
                .contains("synthetic_secret")
        );
    }

    #[test]
    fn progress_frames_are_sent_once_per_newer_sequence() {
        let (tx, mut latest) = tokio::sync::watch::channel::<Option<HeadlessProgress>>(None);
        let mut sent = None;
        assert!(next_progress_frame(3, &mut latest, &mut sent).is_none());
        let mut progress = HeadlessProgress::new("3:1".into(), 1);
        tx.send_replace(Some(progress.clone()));
        assert!(next_progress_frame(3, &mut latest, &mut sent).is_some());
        assert!(next_progress_frame(3, &mut latest, &mut sent).is_none());
        progress.sequence = 2;
        tx.send_replace(Some(progress.clone()));
        assert!(next_progress_frame(3, &mut latest, &mut sent).is_some());
        assert_eq!(sent, Some(2));
        progress.sequence = 1;
        tx.send_replace(Some(progress));
        assert!(next_progress_frame(3, &mut latest, &mut sent).is_none());
    }

    #[test]
    fn partial_messages_are_requested_only_for_the_claude_stream() {
        let mut args = vec!["--model".to_string(), "synthetic".to_string()];
        add_progress_args("claude", "claude-stream-json", &mut args);
        add_progress_args("claude", "claude-stream-json", &mut args);
        assert_eq!(
            args.iter()
                .filter(|arg| *arg == "--include-partial-messages")
                .count(),
            1
        );
        for (provider, format) in [("claude", "text"), ("codex", "claude-stream-json")] {
            let mut args = vec![];
            add_progress_args(provider, format, &mut args);
            assert!(args.is_empty());
        }
    }
}
