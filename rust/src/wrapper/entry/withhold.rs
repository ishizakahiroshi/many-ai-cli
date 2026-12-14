//! A session of a subscription profile set not to pass the person's own
//! skills and global instructions (`withhold_user_context`). The CLI version's
//! declaration (`version_variants[].withhold`) says how: variables to set, and
//! entries for the JSON object one variable carries. Both go to the provider's
//! own environment, and their names join the protected names, so a PowerShell
//! profile the launch loads first cannot undo them.
//!
//! Nothing here applies to a session without such a profile. A profile set to
//! withhold whose launch cannot withhold (its version declares no way, or the
//! entries cannot be added to a value the user set) does not start: it would
//! pass them. The sign-in of a version that declares no way starts as before.
//!
//! What the CLI keeps running is brought in line before the launch
//! (`profile::subscriptions::withhold`): the declared restart command runs with
//! the profile's folders, its output is neither read nor logged, and a restart
//! that does not end with exit code 0 stops the launch. That is not enough on
//! its own: a session opened before the setting changed can start the stopped
//! service again with what it passes, and a later session would join it. So an
//! interactive or headless session of a withholding profile also gets the
//! declared `args` (OpenCode 2: `--standalone`, a server of its own that reads
//! this launch's environment).
use super::{CommandResolver, WrapperContext, overrides};
use crate::{
    process::{Cancellation, ExitOutcome, ProcessPlan, SpawnOptions},
    wrapper::launch::{self, LaunchPlan},
};
use std::{io, path::PathBuf, time::Duration};

/// How long the restart command may run before the launch is stopped.
pub(super) const RESTART_TIMEOUT: Duration = Duration::from_secs(30);

const NO_WAY: &str = "this subscription profile is set not to pass your own skills and global instructions, but the installed version of this CLI has no declared way to withhold them (or its version could not be read), so it was not started; update the CLI, or turn the setting off for this profile in Settings > Subscriptions";
const RESTART_FAILED: &str = "this subscription profile's setting for passing your own skills and global instructions changed, and what the CLI keeps running for the profile (its background service) could not be stopped to apply it, so the CLI was not started";

/// The restart a launch needs before it starts (see the module comment).
pub(super) struct Settle {
    pub folder: PathBuf,
    pub withhold: bool,
    pub args: Vec<String>,
}

/// What [`apply`] decided for the launch.
#[derive(Default)]
pub(super) struct Applied {
    /// The restart the launch needs first.
    pub settle: Option<Settle>,
    /// Arguments to put in front of the launch's own (the declared `args`).
    pub args: Vec<String>,
}

/// The value `name` has for the provider: the last entry in `entries` (what
/// this launch sets), else the last inherited one. Windows names compare
/// case-insensitively.
fn value_of(entries: &[String], environment: &[String], name: &str) -> Option<String> {
    let find = |list: &[String]| {
        list.iter().rev().find_map(|entry| {
            let (key, value) = entry.split_once('=')?;
            let same = if cfg!(windows) {
                key.eq_ignore_ascii_case(name)
            } else {
                key == name
            };
            same.then(|| value.to_owned())
        })
    };
    find(entries).or_else(|| find(environment))
}

/// Adds what the session's profile withholds to `entries` (the provider's own
/// environment of this launch, the model value included) and its names to
/// `protect`. Returns the restart the launch needs first, if the version
/// declares one, and the arguments that keep an interactive or headless
/// session of a withholding profile off a service another session started
/// (the declared `args`, unless the launch's arguments already hold one of
/// `args_unless`). An error stops the launch.
pub(super) fn apply(
    context: &WrapperContext<'_>,
    launch: &LaunchPlan,
    entries: &mut Vec<String>,
    protect: &mut Vec<String>,
) -> io::Result<Applied> {
    let Some((profile, folder)) = crate::profile::subscriptions::session_profile(
        context.paths,
        context.home_dir,
        context.config,
        &launch.provider,
        context.environment,
    ) else {
        return Ok(Applied::default());
    };
    let withhold = profile.withholds_user_context();
    let Some(declared) = &launch.variant_withhold else {
        if withhold && !launch.login_mode {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, NO_WAY));
        }
        return Ok(Applied::default());
    };
    let mut args = Vec::new();
    if withhold
        && !launch.login_mode
        && !declared
            .args_unless
            .iter()
            .any(|flag| crate::profile::version_variant::has_flag(&launch.provider_args, flag))
    {
        args = declared.args.clone();
    }
    if withhold {
        let added = crate::profile::version_variant::withhold_environment(declared, |name| {
            value_of(entries, context.environment, name)
        })
        .map_err(|reason| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "this subscription profile is set not to pass your own skills and global instructions, and they cannot be withheld because {reason}, so the CLI was not started"
                ),
            )
        })?;
        for (name, value) in added {
            entries.push(format!("{name}={value}"));
            protect.push(name);
        }
    }
    Ok(Applied {
        settle: (!declared.restart_args.is_empty()).then(|| Settle {
            folder,
            withhold,
            args: declared.restart_args.clone(),
        }),
        args,
    })
}

/// The restart command: the provider's executable with the declared
/// arguments, in the profile folder, with the provider environment of this
/// launch (`entries`: the profile's folders among them).
pub(super) fn restart_plan(
    context: &WrapperContext<'_>,
    launch: &LaunchPlan,
    settle: &Settle,
    entries: &[String],
) -> io::Result<ProcessPlan> {
    let executable = launch
        .custom_argv
        .as_ref()
        .map(|argv| argv.iter().take(1).cloned().collect::<Vec<_>>());
    let command = CommandResolver::new(context.paths, context.environment, context.cwd)
        .resolve_provider(&launch.provider, executable.as_deref(), &settle.args)?;
    let child = launch::child_env(context.environment, "off", entries);
    Ok(ProcessPlan {
        executable: command.executable.into(),
        args: command.args.into_iter().map(Into::into).collect(),
        cwd: settle.folder.clone(),
        env: overrides(context.environment, &child),
        stdin: vec![],
        timeout: RESTART_TIMEOUT,
        // Both output streams go to the null device: nothing is read.
        output_cap: 4096,
        pipe_drain_timeout: Duration::from_secs(1),
    })
}

/// Brings what the CLI keeps running in line with the profile's setting
/// before the launch, when the setting changed since the Hub last launched
/// the profile.
pub(super) async fn settle(
    context: &WrapperContext<'_>,
    launch: &LaunchPlan,
    settle: &Settle,
    entries: &[String],
    cancel: &Cancellation,
) -> io::Result<()> {
    crate::profile::subscriptions::withhold::settle(
        context.paths,
        &settle.folder,
        settle.withhold,
        || async {
            let plan = restart_plan(context, launch, settle, entries)?;
            run_restart(&plan, cancel).await
        },
    )
    .await
    .map(|_| ())
}

/// Runs the restart without reading or keeping its output.
pub(super) async fn run_restart(plan: &ProcessPlan, cancel: &Cancellation) -> io::Result<()> {
    let output = crate::process::run_capped_with_options(
        plan,
        cancel,
        SpawnOptions {
            stdout_null: true,
            stderr_null: true,
            stdin_null: true,
            ..Default::default()
        },
    )
    .await
    .map_err(|_| io::Error::other(RESTART_FAILED))?;
    if output.outcome
        == (ExitOutcome::Exited {
            code: Some(0),
            signal: None,
        })
    {
        Ok(())
    } else {
        Err(io::Error::other(RESTART_FAILED))
    }
}

#[cfg(test)]
mod tests;
