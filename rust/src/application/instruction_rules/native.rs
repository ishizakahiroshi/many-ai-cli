use super::InstructionRootResolver;
use crate::{
    config::RuntimePaths,
    process::{
        Cancellation, ExitOutcome, ManagedProcess, SpawnOptions,
        execpath::{NativeFs, Platform, Resolver},
        git::{self, GitCommand},
    },
    proto::core::CoreFuture,
};
use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    time::Duration,
};
pub struct NativeInstructionRootResolver {
    paths: RuntimePaths,
    cwd: PathBuf,
    environment: Vec<String>,
    hub: Cancellation,
}
impl NativeInstructionRootResolver {
    pub fn new(
        paths: RuntimePaths,
        cwd: PathBuf,
        environment: Vec<String>,
        hub: Cancellation,
    ) -> io::Result<Self> {
        if !cwd.is_absolute()
            || !cwd.is_dir()
            || environment
                .iter()
                .any(|v| v.contains('\0') || v.split_once('=').is_none())
        {
            return Err(io::Error::other(
                "instruction resolver requires explicit native context",
            ));
        }
        Ok(Self {
            paths,
            cwd,
            environment,
            hub,
        })
    }
}
impl InstructionRootResolver for NativeInstructionRootResolver {
    fn root<'a>(&'a self, cwd: &'a Path, cancel: &'a Cancellation) -> CoreFuture<'a, PathBuf> {
        Box::pin(async move {
            let fallback = crate::files::scope::clean(&if cwd.is_absolute() {
                cwd.to_path_buf()
            } else {
                self.cwd.join(cwd)
            });
            if self.paths.is_trial() || self.hub.is_cancelled() || cancel.is_cancelled() {
                return fallback;
            }
            let resolver =
                Resolver::new(Platform::native(), &self.environment, &self.cwd, &NativeFs);
            let Ok(executable) = resolver.look_path(git::COMMAND) else {
                return fallback;
            };
            let env = self
                .environment
                .iter()
                .filter_map(|v| v.split_once('='))
                .map(|(k, v)| (OsString::from(k), Some(OsString::from(v))))
                .collect();
            let Ok(plan) = (GitCommand {
                executable: executable.into(),
                args: vec!["rev-parse".into(), "--show-toplevel".into()],
                cwd: fallback.clone(),
                env,
                stdin: vec![],
                timeout: Duration::from_millis(250),
                output_cap: 64 * 1024,
                pipe_drain_timeout: Duration::from_millis(100),
                user_action: false,
            })
            .plan() else {
                return fallback;
            };
            let (mut process, _events) = ManagedProcess::spawn_owned_with_options(
                plan,
                8,
                SpawnOptions {
                    stdin_null: true,
                    env_clear: true,
                    no_window: true,
                    ..Default::default()
                },
            );
            let output = tokio::select! {result=process.wait()=>result,_=cancel.cancelled()=>{process.close();process.wait().await},_=self.hub.cancelled()=>{process.close();process.wait().await}};
            if let Ok(output) = output
                && matches!(output.outcome, ExitOutcome::Exited { code: Some(0), .. })
                && !output.stdout_truncated
            {
                let root = String::from_utf8_lossy(&output.stdout);
                if !root.trim().is_empty() {
                    return reported_root_or(fallback, Path::new(root.trim()));
                }
            }
            fallback
        })
    }
}
/// The top level git reported, when it is the folder itself or one of the
/// folders it sits in. A repository's own settings (`core.worktree`) can point
/// git anywhere, and the project's `AGENTS.md` would then be written into a
/// folder the user never opened; such an answer is not taken.
fn reported_root_or(fallback: PathBuf, reported: &Path) -> PathBuf {
    let root = crate::files::scope::clean(reported);
    match (
        crate::files::scope::canonical(&fallback),
        crate::files::scope::canonical(&root),
    ) {
        (Ok(folder), Ok(top)) if folder.starts_with(&top) => root,
        _ => fallback,
    }
}
#[cfg(test)]
mod audit_u4_s1_tests {
    use super::reported_root_or;
    #[test]
    fn a_top_level_outside_the_folder_and_its_parents_is_not_taken() {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("repo");
        let folder = repo.join("sub").join("deeper");
        let elsewhere = temp.path().join("elsewhere");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::create_dir_all(&elsewhere).unwrap();
        // The folder itself and the folders it sits in are taken.
        assert_eq!(reported_root_or(folder.clone(), &repo), repo);
        assert_eq!(reported_root_or(folder.clone(), &folder), folder);
        // A folder beside it, below it, or one that does not exist is not.
        assert_eq!(reported_root_or(folder.clone(), &elsewhere), folder);
        assert_eq!(
            reported_root_or(repo.clone(), &repo.join("sub")),
            repo,
            "a folder below the opened one"
        );
        assert_eq!(
            reported_root_or(folder.clone(), &temp.path().join("not-created")),
            folder
        );
    }
}
