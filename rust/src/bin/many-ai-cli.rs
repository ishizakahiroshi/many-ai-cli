#[path = "core_contract/core_receipt.rs"]
mod core_receipt;
use many_ai_cli::{
    application::{launcher_program, main_program, runtime_context},
    cli::{self, Command},
    config::{ConfigError, ConfigStore},
    launcher,
    process::{self, Cancellation},
};
fn main() {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if many_ai_cli::wrapper::launch_payload::is_internal_invocation(&args) {
        std::process::exit(many_ai_cli::wrapper::launch_payload::run_internal_invocation(&args));
    }
    let display_args: Vec<String> = args
        .iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let tray_invocation = cli::split_trial_options(&display_args)
        .is_ok_and(|(_, args)| args.first().is_some_and(|command| command == "tray"));
    // Adopt an inherited startup Job before any provider or registration work.
    // Its lifetime remains outside Tokio so runtime cleanup happens first.
    let startup = match many_ai_cli::wrapper::startup::StartupLifetime::adopt_from_environment() {
        Ok(startup) => startup,
        Err(error) => {
            if tray_invocation {
                many_ai_cli::application::tray::report_error(&format!("wrapper startup: {error}"));
            } else {
                eprintln!("wrapper startup: {error}");
            }
            std::process::exit(1);
        }
    };
    let result = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())
        .and_then(|runtime| runtime.block_on(run()));
    let code = match result {
        Ok(()) => 0,
        Err(error) => {
            if tray_invocation {
                many_ai_cli::application::tray::report_error(&error);
            } else {
                eprintln!("{error}");
            }
            1
        }
    };
    startup.exit(code);
}
async fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (trial, command_args) = cli::split_trial_options(&args)?;
    if command_args
        .first()
        .is_some_and(|command| command == "usage-relay")
    {
        let environment: Vec<String> = std::env::vars()
            .map(|(key, value)| format!("{key}={value}"))
            .collect();
        let paths = trial
            .as_ref()
            .map(|options| {
                runtime_context::user_home()
                    .and_then(|home| runtime_context::runtime_paths(Some(options), &home))
            })
            .transpose()
            .map_err(|error| error.to_string())?;
        return many_ai_cli::application::usage_relay::run_native(
            &command_args[1..],
            &environment,
            paths,
        )
        .await
        .map_err(|error| error.to_string());
    }
    if command_args.first().map(String::as_str) == Some("provider")
        && command_args.get(1).map(String::as_str) == Some("inspect-core-receipt")
    {
        use std::io::Read;
        let [_, _, expected] = command_args else {
            return Err("usage: many-ai-cli provider inspect-core-receipt <run-id>".into());
        };
        let mut text = String::new();
        std::io::stdin()
            .take(1_048_577)
            .read_to_string(&mut text)
            .map_err(|_| "invalid Core receipt")?;
        let outcome = core_receipt::outcome(&text, expected)?;
        println!("{}", serde_json::json!({"outcome": outcome}));
        return if outcome == "success" {
            Ok(())
        } else {
            Err("Core run requires review".into())
        };
    }
    // Source custom aliases are resolved only after the known command lookup.
    let loaded = if command_args.first().is_some_and(|command| {
        !cli::BUILTIN_PROVIDERS.contains(&command.as_str())
            && !matches!(
                command.as_str(),
                "version"
                    | "--version"
                    | "-v"
                    | "help"
                    | "--help"
                    | "-h"
                    | "serve"
                    | "connect"
                    | "setup"
                    | "doctor"
                    | "issue"
                    | "provider"
                    | "wrap"
                    | "shell-init"
                    | "stop"
                    | "status"
                    | "tray"
                    | "profile-export"
                    | "log-clean"
                    | "uninstall"
                    | "usage-relay"
                    | "local-proof"
                    | "orchestrate"
                    | "owners"
            )
    }) {
        Some(main_program::MainContext::load(trial.as_ref()).map_err(|error| error.to_string())?)
    } else {
        None
    };
    let custom = loaded
        .as_ref()
        .map(|context| {
            context.config.snapshot().map(|snapshot| {
                many_ai_cli::config::effective_custom_providers(&snapshot.config.custom_providers)
                    .iter()
                    .map(|provider| provider.id.clone())
                    .collect::<Vec<_>>()
            })
        })
        .transpose()
        .map_err(|error| error.to_string())?
        .unwrap_or_default();
    let invocation = cli::parse(&args, &custom)?;
    match invocation.command {
        Command::Default => {
            let context = main_program::MainContext::load(invocation.trial.as_ref())
                .map_err(|error| error.to_string())?;
            let shutdown = Cancellation::default();
            let _signals = runtime_context::ShutdownSignals::install(shutdown.clone())
                .map_err(|error| error.to_string())?;
            if let Some(port) = main_program::running_port(&context)
                .await
                .map_err(|error| error.to_string())?
            {
                let config = context
                    .config
                    .snapshot()
                    .map_err(|error| error.to_string())?
                    .config;
                let proof = many_ai_cli::hub::pin::cli_local_proof(&config);
                let code = many_ai_cli::application::hub_runtime::request_launch_code(
                    port,
                    &config.token,
                    proof.as_deref(),
                )
                .await;
                main_program::open_existing_hub(
                    &context.paths,
                    port,
                    code.as_deref(),
                    launcher::open_browser,
                )
                .map_err(|error| error.to_string())?;
            } else {
                main_program::HubComposition::new(
                    context,
                    main_program::ServeOptions {
                        open: true,
                        ..Default::default()
                    },
                )
                .await
                .map_err(|error| error.to_string())?
                .run(&shutdown)
                .await
                .map_err(|error| error.to_string())?;
            }
        }
        Command::Version => println!("{}", env!("MANY_AI_BUILD_VERSION")),
        Command::Help => println!(
            "{}\n\n  many-ai-cli provider inspect-core-receipt <run-id>  Read v1 NDJSON from stdin. Exit 0 on success, 1 otherwise.\n\n{}",
            cli::USAGE,
            cli::TRAY_USAGE
        ),
        Command::Serve(args) => {
            let options = main_program::ServeOptions::parse(&args)?;
            let context = main_program::MainContext::load(invocation.trial.as_ref())
                .map_err(|error| error.to_string())?;
            let shutdown = Cancellation::default();
            let _signals = runtime_context::ShutdownSignals::install(shutdown.clone())
                .map_err(|error| error.to_string())?;
            main_program::HubComposition::new(context, options)
                .await
                .map_err(|error| error.to_string())?
                .run(&shutdown)
                .await
                .map_err(|error| error.to_string())?;
        }
        Command::Wrap { provider, args } => {
            let mut context = match loaded {
                Some(context) => context,
                None => main_program::MainContext::load(invocation.trial.as_ref())
                    .map_err(|error| error.to_string())?,
            };
            let cancel = Cancellation::default();
            let _signals = runtime_context::ShutdownSignals::install(cancel.clone())
                .map_err(|error| error.to_string())?;
            main_program::ensure_hub(&mut context, &cancel)
                .await
                .map_err(|error| error.to_string())?;
            let result = main_program::run_wrap(&context, &provider, &args, &cancel)
                .await
                .map_err(|error| error.to_string())?;
            if result.exit.code != 0 || !result.exit.signal.is_empty() {
                return Err(format!(
                    "wrapper provider exited: code={} signal={}",
                    result.exit.code, result.exit.signal
                ));
            }
        }
        Command::Connect(args) => {
            let home = runtime_context::user_home().map_err(|error| error.to_string())?;
            let paths = runtime_context::runtime_paths(invocation.trial.as_ref(), &home)
                .map_err(|error| error.to_string())?;
            // The fixed main application loads configuration before connect
            // parsing, unlike the independent launcher's help-only path.
            let _config = ConfigStore::load_or_create(paths.clone(), || {
                process::random_token().map_err(ConfigError::from)
            })
            .map_err(|error| error.to_string())?;
            let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
            let connector = launcher::ConnectorConfig::new(paths, cwd).with_console();
            let cancel = Cancellation::default();
            let _signals = runtime_context::ShutdownSignals::install(cancel.clone())
                .map_err(|error| error.to_string())?;
            launcher_program::run_connect(&args, connector, &cancel, &launcher::open_browser)
                .await?;
        }
        Command::ShellInit => {
            let home = runtime_context::user_home().map_err(|error| error.to_string())?;
            let paths = runtime_context::runtime_paths(invocation.trial.as_ref(), &home)
                .map_err(|error| error.to_string())?;
            let config = ConfigStore::load_or_create(paths, || {
                process::random_token().map_err(ConfigError::from)
            })
            .map_err(|error| error.to_string())?;
            let snapshot = config.snapshot().map_err(|error| error.to_string())?;
            print!(
                "{}",
                many_ai_cli::wrapper::shell::init_script_for_config(&snapshot.config)
            );
        }
        Command::ProfileExport(args) => {
            many_ai_cli::application::profile_export::write(
                &args,
                &launcher::ExportIdentity::local(),
                &mut std::io::stdout(),
                &mut std::io::stderr(),
            )?;
        }
        Command::LocalProof => {
            // Printed only to the SSH session that asked; nothing when no PIN is set.
            let context = main_program::MainContext::load(invocation.trial.as_ref())
                .map_err(|error| error.to_string())?;
            let config = context
                .config
                .snapshot()
                .map_err(|error| error.to_string())?
                .config;
            println!(
                "{}",
                many_ai_cli::hub::pin::cli_local_proof(&config).unwrap_or_default()
            );
        }
        Command::Status => {
            let context = main_program::MainContext::load(invocation.trial.as_ref())
                .map_err(|error| error.to_string())?;
            let config = context
                .config
                .snapshot()
                .map_err(|error| error.to_string())?
                .config;
            many_ai_cli::application::hub_status::write(
                &config,
                &context.paths,
                &mut std::io::stdout(),
            )
            .await
            .map_err(|error| error.to_string())?;
        }
        Command::Doctor(args) => {
            let context = main_program::MainContext::load(invocation.trial.as_ref())
                .map_err(|error| error.to_string())?;
            let cancel = Cancellation::default();
            let _signals = runtime_context::ShutdownSignals::install(cancel.clone())
                .map_err(|error| error.to_string())?;
            many_ai_cli::application::diagnostic_cli::run(
                &context,
                &args,
                &cancel,
                &mut std::io::stdout(),
                &mut std::io::stderr(),
            )
            .await?;
        }
        Command::Issue(args) => {
            use many_ai_cli::application::{
                diagnostics::NativeDiagnosticIo,
                issue_cli::{IssueCli, IssueDependencies, NativeIssueIo},
            };
            let context = main_program::MainContext::load(invocation.trial.as_ref())
                .map_err(|e| e.to_string())?;
            let cancel = Cancellation::default();
            let _signals = runtime_context::ShutdownSignals::install(cancel.clone())
                .map_err(|e| e.to_string())?;
            let owner = IssueCli::new(IssueDependencies {
                config: context.config.clone(),
                paths: context.paths.clone(),
                environment: context.environment.clone(),
                version: env!("MANY_AI_BUILD_VERSION").into(),
                platform: if cfg!(windows) {
                    "windows"
                } else if cfg!(target_os = "macos") {
                    "darwin"
                } else {
                    "linux"
                }
                .into(),
                arch: if cfg!(target_arch = "x86_64") {
                    "amd64"
                } else if cfg!(target_arch = "aarch64") {
                    "arm64"
                } else {
                    std::env::consts::ARCH
                }
                .into(),
                runtime_version: "Rust (compiler version unavailable)".into(),
                io: std::sync::Arc::new(NativeIssueIo {
                    actor: NativeDiagnosticIo {
                        paths: context.paths.clone(),
                        cwd: context.cwd.clone(),
                        environment: context.environment.clone(),
                    },
                }),
            });
            owner
                .run(
                    &args,
                    &mut std::io::stdin().lock(),
                    &mut std::io::stdout(),
                    &mut std::io::stderr(),
                    &cancel,
                )
                .await
                .map_err(|e| e.to_string())?;
        }
        Command::Orchestrate(args) => {
            use many_ai_cli::application::orchestrate_cli::{NativeOrchestrateIo, OrchestrateCli};
            let context = main_program::MainContext::load(invocation.trial.as_ref())
                .map_err(|e| e.to_string())?;
            let cancel = Cancellation::default();
            let _signals = runtime_context::ShutdownSignals::install(cancel.clone())
                .map_err(|e| e.to_string())?;
            let owner = OrchestrateCli {
                paths: context.paths.clone(),
                cwd: context.cwd,
                environment: context.environment,
                io: std::sync::Arc::new(NativeOrchestrateIo {
                    paths: context.paths,
                }),
            };
            print!(
                "{}",
                owner.run(&args, &cancel).await.map_err(|e| e.to_string())?
            );
        }
        Command::Owners(args) => {
            use many_ai_cli::application::owners;
            if owners::parse(&args)?.is_none() {
                println!("{}", owners::USAGE);
                return Ok(());
            }
            let context = main_program::MainContext::load(invocation.trial.as_ref())
                .map_err(|e| e.to_string())?;
            let config = context.config.snapshot().map_err(|e| e.to_string())?.config;
            let cancel = Cancellation::default();
            let _signals = runtime_context::ShutdownSignals::install(cancel.clone())
                .map_err(|e| e.to_string())?;
            print!(
                "{}",
                owners::run(
                    &args,
                    &context.paths,
                    &config,
                    &context.vendor_home,
                    &context.cwd,
                    &context.environment,
                    &cancel,
                )
                .await?
            );
        }
        Command::Stop => {
            let context = main_program::MainContext::load(invocation.trial.as_ref())
                .map_err(|e| e.to_string())?;
            let cancel = Cancellation::default();
            let _signals = runtime_context::ShutdownSignals::install(cancel.clone())
                .map_err(|e| e.to_string())?;
            many_ai_cli::application::maintenance_entry::stop(&context, &cancel)
                .await
                .map_err(|e| e.to_string())?;
        }
        Command::Setup(args) => {
            use many_ai_cli::application::issue_cli::flags::{self, Kind};
            let flags = flags::parse(&args, &[("port", Kind::Int)])?;
            if flags.help {
                println!(
                    "many-ai-cli setup [--port <port>]\nWindows: select the current Hub port or pass --port explicitly; shortcuts retain this home and port."
                );
                return Ok(());
            }
            if flags.values.contains_key("port") && !cfg!(windows) {
                return Err("setup --port is only available on Windows".into());
            }
            {
                let context = main_program::MainContext::load(invocation.trial.as_ref())
                    .map_err(|e| e.to_string())?;
                let cancel = Cancellation::default();
                let _signals = runtime_context::ShutdownSignals::install(cancel.clone())
                    .map_err(|e| e.to_string())?;
                let port = if !cfg!(windows) {
                    // Unix setup keeps its existing templates and does not
                    // discover/probe a Hub for this Windows-only option.
                    context.paths.port()
                } else if let Some(value) = flags.values.get("port") {
                    value
                        .parse::<u16>()
                        .ok()
                        .filter(|port| *port > 0)
                        .ok_or("setup --port requires a port from 1 to 65535")?
                } else if let Some(port) = main_program::running_port(&context)
                    .await
                    .map_err(|e| e.to_string())?
                {
                    port
                } else {
                    u16::try_from(
                        context
                            .config
                            .snapshot()
                            .map_err(|e| e.to_string())?
                            .config
                            .hub
                            .port,
                    )
                    .ok()
                    .filter(|port| *port > 0)
                    .ok_or("configured Hub port is invalid; use setup --port")?
                };
                let native = std::sync::Arc::new(
                    many_ai_cli::application::platform_cli::native::NativePlatformIo {
                        actor: many_ai_cli::application::diagnostics::NativeDiagnosticIo {
                            paths: context.paths.clone(),
                            cwd: context.cwd.clone(),
                            environment: context.environment.clone(),
                        },
                    },
                );
                let locations = native
                    .locations(context.executable, context.vendor_home, &cancel)
                    .await
                    .map_err(|e| e.to_string())?;
                let owner = many_ai_cli::application::platform_cli::PlatformCli {
                    paths: context.paths,
                    locations,
                    io: native,
                };
                owner
                    .setup_with_port(port, &mut std::io::stdout(), &cancel)
                    .await
                    .map_err(|e| e.to_string())?;
            }
        }
        Command::Uninstall(args) => {
            use many_ai_cli::application::issue_cli::flags::{self, Kind};
            let flags = flags::parse(&args, &[("purge", Kind::Bool)])?;
            if flags.help {
                return Ok(());
            }
            let context = main_program::MainContext::load(invocation.trial.as_ref())
                .map_err(|e| e.to_string())?;
            let cancel = Cancellation::default();
            let _signals = runtime_context::ShutdownSignals::install(cancel.clone())
                .map_err(|e| e.to_string())?;
            let native = std::sync::Arc::new(
                many_ai_cli::application::platform_cli::native::NativePlatformIo {
                    actor: many_ai_cli::application::diagnostics::NativeDiagnosticIo {
                        paths: context.paths.clone(),
                        cwd: context.cwd.clone(),
                        environment: context.environment.clone(),
                    },
                },
            );
            let locations = native
                .locations(
                    context.executable.clone(),
                    context.vendor_home.clone(),
                    &cancel,
                )
                .await
                .map_err(|e| e.to_string())?;
            let owner = many_ai_cli::application::platform_cli::PlatformCli {
                paths: context.paths.clone(),
                locations,
                io: native,
            };
            uninstall_entry(
                &owner,
                context,
                flags.boolean("purge"),
                &mut std::io::stdin().lock(),
                &mut std::io::stdout(),
                &cancel,
            )
            .await
            .map_err(|e| e.to_string())?;
        }
        Command::Tray => {
            let options = cli::parse_tray(&command_args[1..])?;
            if options.help {
                println!("{}", cli::TRAY_USAGE);
                return Ok(());
            }
            let context = main_program::MainContext::load_with_home(
                invocation.trial.as_ref(),
                options.home.as_deref(),
            )
            .map_err(|e| e.to_string())?;
            let stop = std::sync::Arc::new(
                many_ai_cli::application::maintenance_entry::stop_command_source(
                    &context,
                    "stop_command",
                )
                .map_err(|e| e.to_string())?,
            );
            let migration_stop = std::sync::Arc::new(
                many_ai_cli::application::maintenance_entry::stop_command_source(
                    &context,
                    "tray_migration",
                )
                .map_err(|e| e.to_string())?,
            );
            let trial = context.paths.is_trial();
            let hooks =
                std::sync::Arc::new(many_ai_cli::application::tray::native::NativeTrayHooks {
                    paths: context.paths,
                    config: context.config,
                    executable: context.executable,
                    cwd: context.cwd,
                    environment: context.environment,
                    stop,
                    migration_stop,
                    preferred_port: options.port,
                    migration_port: std::sync::Mutex::new(None),
                });
            many_ai_cli::application::tray::TrayOwner::new(hooks)
                .run_with_open(trial, options.open || options.replace, options.replace)
                .await
                .map_err(|e| e.to_string())?;
        }
        Command::LogClean(args) => {
            let context = main_program::MainContext::load(invocation.trial.as_ref())
                .map_err(|e| e.to_string())?;
            println!(
                "{}",
                many_ai_cli::application::maintenance_entry::log_clean(&context, &args)?.display()
            );
        }
        Command::Provider(args) => {
            let context = main_program::MainContext::load(invocation.trial.as_ref())
                .map_err(|e| e.to_string())?;
            print!(
                "{}",
                many_ai_cli::application::maintenance_entry::provider(&context, &args)
                    .await
                    .map_err(|e| e.to_string())?
            );
        }
        _ => {
            return Err(
                "Rust migration candidate: this command is not integrated yet; see PROGRESS.md"
                    .into(),
            );
        }
    }
    Ok(())
}

/// Only the native Hub discovery/stop boundary is replaceable in entry tests.
/// Confirmation, preparation order and deletion stay in the actual CLI path.
trait UninstallHub {
    fn running_port(
        &self,
    ) -> many_ai_cli::proto::core::CoreFuture<'_, std::io::Result<Option<u16>>>;
    fn stop<'a>(
        &'a self,
        cancel: &'a Cancellation,
    ) -> many_ai_cli::proto::core::CoreFuture<'a, std::io::Result<()>>;
}
impl UninstallHub for main_program::MainContext {
    fn running_port(
        &self,
    ) -> many_ai_cli::proto::core::CoreFuture<'_, std::io::Result<Option<u16>>> {
        Box::pin(main_program::running_port(self))
    }
    fn stop<'a>(
        &'a self,
        cancel: &'a Cancellation,
    ) -> many_ai_cli::proto::core::CoreFuture<'a, std::io::Result<()>> {
        Box::pin(many_ai_cli::application::maintenance_entry::stop(
            self, cancel,
        ))
    }
}
async fn uninstall_entry(
    owner: &many_ai_cli::application::platform_cli::PlatformCli,
    context: impl UninstallHub,
    purge: bool,
    input: &mut impl std::io::BufRead,
    out: &mut impl std::io::Write,
    cancel: &Cancellation,
) -> std::io::Result<()> {
    let stop_cancel = cancel.clone();
    owner
        .uninstall_with_prepare(purge, input, out, cancel, || async move {
            if context.running_port().await?.is_some() {
                println!("Hub を停止中...");
                // Preserve the native command's best-effort stop contract.
                let _ = context.stop(&stop_cancel).await;
            }
            // Release ConfigStore's held Windows root before removing data.
            drop(context);
            Ok(())
        })
        .await
}

#[cfg(test)]
#[path = "many-ai-cli/uninstall_tests.rs"]
mod uninstall_tests;
