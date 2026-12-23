//! Official CLI authentication-status boundary. Raw stdout never reaches HTTP,
//! logs, configuration or errors; credentials remain vendor-owned files.
use crate::{
    config::{ConfigStore, RuntimePaths},
    process::{self, ExitOutcome, ManagedProcess, ProcessPlan, SpawnOptions},
    proto::{
        core::{CoreFuture, TaskCancellation},
        provider::{VariantStatusDefinition, VersionVariantDefinition},
    },
};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    ffi::OsString,
    hash::{Hash, Hasher},
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
#[derive(Clone, Default, PartialEq, Eq, Serialize)]
pub struct Status {
    pub logged_in: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub plan: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub method: String,
    /// Process-local fingerprint of the signed-in account (Claude only). It exists
    /// only so two profiles that landed on the same account can be told apart from
    /// two different ones. It is never serialized, persisted, logged or shown.
    #[serde(skip)]
    pub account: Option<u64>,
}
pub const PROVIDERS: &[&str] = &["claude", "codex", "grok", "opencode"];
pub fn env_key(provider: &str) -> Option<String> {
    crate::profile::declared::subscription_config_dir_env(provider)
}
/// An AI CLI the person added has profiles but no known login status command.
pub fn has_status_check(provider: &str) -> bool {
    PROVIDERS.contains(&provider)
}
pub trait SubscriptionCli: Send + Sync {
    fn status<'a>(
        &'a self,
        provider: &'a str,
        profile: &'a Path,
        timeout: Duration,
        cancel: &'a TaskCancellation,
    ) -> CoreFuture<'a, io::Result<Status>>;
}
pub struct NativeSubscriptionCli {
    paths: RuntimePaths,
    cwd: PathBuf,
    pub(super) environment: Vec<String>,
    /// The Hub's configuration and vendor home, so a version that keeps a
    /// background service file in a profile gets it before its first run here
    /// too, with a port no other profile uses (see `with_profiles`).
    profiles: Option<(Arc<ConfigStore>, PathBuf)>,
}
impl NativeSubscriptionCli {
    pub fn new(paths: RuntimePaths, cwd: PathBuf, environment: Vec<String>) -> Self {
        Self {
            paths,
            cwd,
            environment,
            profiles: None,
        }
    }
    /// Without this, a version that declares profile folders still gets them
    /// for its status check, but no service file is written.
    pub fn with_profiles(mut self, config: Arc<ConfigStore>, home: PathBuf) -> Self {
        self.profiles = Some((config, home));
        self
    }
    pub(super) fn lookup(&self, provider: &str) -> io::Result<String> {
        process::execpath::Resolver::new(
            process::execpath::Platform::native(),
            &self.environment,
            &self.cwd,
            &process::execpath::NativeFs,
        )
        .look_path(provider)
    }
    pub(super) fn command(
        &self,
        provider: &str,
        profile: &Path,
        timeout: Duration,
    ) -> io::Result<ProcessPlan> {
        self.command_for(provider, profile, timeout, None, &[])
    }
    /// The provider's CLI on PATH. Trial acceptance can invoke only an
    /// explicitly supplied synthetic CLI.
    fn executable(&self, provider: &str) -> io::Result<String> {
        let executable = self.lookup(provider).map_err(|_| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("provider CLI not found in PATH: {provider}"),
            )
        })?;
        if self.paths.is_trial()
            && !crate::files::scope::under_roots(
                Path::new(&executable),
                &[self.paths.root().to_owned()],
            )
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "trial requires a synthetic profile CLI",
            ));
        }
        Ok(executable)
    }
    /// The Hub's environment (the last spelling of a name wins).
    fn base_env(&self) -> BTreeMap<OsString, Option<OsString>> {
        let mut env = BTreeMap::new();
        for entry in &self.environment {
            if let Some((name, value)) = entry.split_once('=') {
                set_env(&mut env, name, value.into());
            }
        }
        env
    }
    /// The status command: `args` declared by the installed version (else the
    /// provider's fixed status arguments), run with the profile folder and the
    /// `folders` that version keeps inside it.
    fn command_for(
        &self,
        provider: &str,
        profile: &Path,
        timeout: Duration,
        args: Option<&[String]>,
        folders: &[(String, String)],
    ) -> io::Result<ProcessPlan> {
        let key = env_key(provider)
            .ok_or_else(|| io::Error::other("provider does not support subscription profiles"))?;
        if args.is_none() && !has_status_check(provider) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "an added AI CLI has no login status check: start a session with this profile to see whether it is signed in",
            ));
        }
        crate::profile::subscriptions::check_path(&self.paths, profile)?;
        let executable = self.executable(provider)?;
        let args: Vec<OsString> = match args {
            Some(args) => args.iter().map(OsString::from).collect(),
            None => match provider {
                "claude" => vec!["auth".into(), "status".into()],
                "codex" => vec!["login".into(), "status".into()],
                "grok" => vec!["models".into()],
                _ => vec!["providers".into(), "list".into()],
            },
        };
        let (executable, args) = vendor_command(&self.environment, executable, args);
        let mut env = self.base_env();
        set_env(&mut env, &key, profile.as_os_str().to_owned());
        for (name, value) in folders {
            set_env(&mut env, name, value.into());
        }
        Ok(ProcessPlan {
            executable: executable.into(),
            args,
            cwd: self.cwd.clone(),
            env,
            stdin: vec![],
            timeout,
            output_cap: 16 * 1024 * 1024,
            pipe_drain_timeout: Duration::from_secs(2),
        })
    }
    /// The version variant of the provider's installed CLI, read the way a
    /// launch reads it (`profile::version_variant`: cached by executable, so an
    /// unchanged CLI starts nothing extra). `None` for a provider without
    /// variants, or a version that matches none: the status check then runs as
    /// before. A version that cannot be read is an error, not "none": the
    /// check would run without the folders that keep the profile apart from the
    /// person's own settings (audit C22).
    async fn variant(
        &self,
        provider: &str,
        cancel: &TaskCancellation,
    ) -> io::Result<Option<VersionVariantDefinition>> {
        use crate::profile::version_variant::{self, VersionCache};
        let Some(declared) = crate::profile::declared::builtin(provider) else {
            return Ok(None);
        };
        if declared.version_variants.is_empty() {
            return Ok(None);
        }
        let Ok(executable) = self.executable(provider) else {
            return Ok(None);
        };
        let stamp = version_variant::stamp(Path::new(&executable));
        let cache = VersionCache::new(&self.paths);
        let line = version_variant::detect(Some(&cache), stamp, || async {
            let args = crate::update::plan::version_args(declared.update.as_ref())
                .into_iter()
                .map(OsString::from)
                .collect();
            let (program, args) = vendor_command(&self.environment, executable.clone(), args);
            let plan = ProcessPlan {
                executable: program.into(),
                args,
                cwd: self.cwd.clone(),
                env: self.base_env(),
                stdin: vec![],
                timeout: version_variant::VERSION_TIMEOUT,
                output_cap: version_variant::VERSION_OUTPUT_CAP,
                pipe_drain_timeout: Duration::from_secs(1),
            };
            let output = process::run_capped_with_options(
                &plan,
                cancel.token(),
                SpawnOptions {
                    no_window: true,
                    stderr_null: true,
                    stdin_null: true,
                    env_clear: true,
                    ..Default::default()
                },
            )
            .await
            .ok()?;
            let clean = output.outcome
                == (ExitOutcome::Exited {
                    code: Some(0),
                    signal: None,
                });
            (clean && !output.stdout_truncated).then_some(output.stdout)
        })
        .await;
        if line.is_none() {
            return Err(io::Error::other("provider version could not be read"));
        }
        let selected =
            version_variant::select(&declared.version_variants, line.as_deref()).cloned();
        // Read, but neither a version a variant describes nor an old one: the
        // check would run without the profile's folders (audit C22).
        if selected.is_none()
            && line
                .as_deref()
                .is_some_and(|line| !version_variant::names_an_old_version(line))
        {
            return Err(io::Error::other("provider version is not recognised"));
        }
        Ok(selected)
    }
    /// The folders a version keeps inside the profile, prepared as a launch
    /// prepares them (with the service file when the Hub's profiles are known).
    fn variant_folders(
        &self,
        provider: &str,
        profile: &Path,
        variant: Option<&VersionVariantDefinition>,
    ) -> io::Result<Vec<(String, String)>> {
        let Some(declared) = variant.and_then(|v| v.profile.as_ref()) else {
            return Ok(vec![]);
        };
        let snapshot = match &self.profiles {
            Some((config, home)) => Some((
                config
                    .snapshot()
                    .map_err(|_| io::Error::other("subscription configuration unavailable"))?
                    .config,
                home,
            )),
            None => None,
        };
        let set = snapshot
            .as_ref()
            .map(|(cfg, home)| crate::profile::subscriptions::ProfileSet {
                home,
                cfg,
                provider,
            });
        crate::profile::subscriptions::folder_environment(
            &self.paths,
            profile,
            declared,
            set.as_ref(),
        )
    }
}
/// Sets `name` (Windows names compare case-insensitively, so an older spelling
/// is replaced).
fn set_env(env: &mut BTreeMap<OsString, Option<OsString>>, name: &str, value: OsString) {
    if cfg!(windows) {
        let old = env
            .keys()
            .find(|name0| name0.to_string_lossy().eq_ignore_ascii_case(name))
            .cloned();
        if let Some(old) = old {
            env.remove(&old);
        }
    }
    env.insert(name.into(), Some(value));
}
impl SubscriptionCli for NativeSubscriptionCli {
    fn status<'a>(
        &'a self,
        provider: &'a str,
        profile: &'a Path,
        timeout: Duration,
        cancel: &'a TaskCancellation,
    ) -> CoreFuture<'a, io::Result<Status>> {
        Box::pin(async move {
            if cancel.token().is_cancelled() {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "provider status command cancelled",
                ));
            }
            // The installed version decides the arguments, how the output is
            // read, and which folders of the profile it needs (C2's version
            // variants; v1 or an unknown version keeps the fixed check).
            let variant = self.variant(provider, cancel).await?;
            let declared = variant
                .as_ref()
                .and_then(|v| v.status.clone())
                .filter(|s| !s.args.is_empty());
            let folders = self.variant_folders(provider, profile, variant.as_ref())?;
            let plan = self.command_for(
                provider,
                profile,
                timeout,
                declared.as_ref().map(|s| s.args.as_slice()),
                &folders,
            )?;
            let (mut child, _) = ManagedProcess::spawn_owned_with_options(
                plan,
                1,
                SpawnOptions {
                    no_window: true,
                    // A declared check also reads its error output for a usage error.
                    stderr_null: declared.is_none(),
                    stdin_null: true,
                    env_clear: true,
                    ..Default::default()
                },
            );
            let output=tokio::select!{result=child.wait()=>result,_=cancel.token().cancelled()=>{child.close();child.wait().await}}.map_err(|_|io::Error::other("provider status command failed"))?;
            if output.stdout_truncated {
                return Err(io::Error::other("provider status output exceeds limit"));
            }
            let code = match output.outcome {
                ExitOutcome::Exited {
                    code: Some(code), ..
                } => code,
                ExitOutcome::TimedOut => {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "provider status command timed out",
                    ));
                }
                _ => {
                    return Err(io::Error::new(
                        io::ErrorKind::Interrupted,
                        "provider status command cancelled",
                    ));
                }
            };
            let stdout = String::from_utf8_lossy(&output.stdout);
            match &declared {
                Some(declared) => declared_status(
                    declared,
                    &stdout,
                    &String::from_utf8_lossy(&output.stderr),
                    code,
                ),
                None => parse_status(provider, &stdout, code),
            }
        })
    }
}
/// The sign-in status a version declares (`version_variants[].status`, see
/// [`VariantStatusDefinition`]): unknown (an error) when the command failed or
/// printed a declared error phrase on either stream (a usage error can still
/// exit 0), signed out on a declared signed-out phrase, unknown when it printed
/// nothing, and signed in otherwise. Nothing of the output is kept: a signed-in
/// listing names the account, often an email address.
pub fn declared_status(
    declared: &VariantStatusDefinition,
    stdout: &str,
    stderr: &str,
    code: i32,
) -> io::Result<Status> {
    if code != 0 {
        return Err(io::Error::other("provider status command failed"));
    }
    let said = |phrase: &String| {
        !phrase.is_empty() && (stdout.contains(phrase.as_str()) || stderr.contains(phrase.as_str()))
    };
    if declared.error_phrases.iter().any(said) {
        return Err(io::Error::other(
            "provider status command did not accept its arguments",
        ));
    }
    let lower = crate::proto::unicode::simple_lower(stdout);
    if declared.logged_out_phrases.iter().any(|phrase| {
        let phrase = crate::proto::unicode::simple_lower(phrase.trim());
        !phrase.is_empty() && lower.contains(&phrase)
    }) {
        return Ok(Status::default());
    }
    if stdout.trim().is_empty() {
        return Err(io::Error::other("provider status command printed nothing"));
    }
    Ok(Status {
        logged_in: true,
        ..Default::default()
    })
}
pub(super) fn vendor_command(
    environment: &[String],
    path: String,
    args: Vec<OsString>,
) -> (String, Vec<OsString>) {
    if cfg!(windows)
        && (path.to_ascii_lowercase().ends_with(".cmd")
            || path.to_ascii_lowercase().ends_with(".bat"))
    {
        let comspec = environment
            .iter()
            .rev()
            .find_map(|entry| {
                entry
                    .split_once('=')
                    .filter(|(name, _)| name.eq_ignore_ascii_case("COMSPEC"))
                    .map(|(_, value)| value)
            })
            .filter(|value| !value.is_empty())
            .unwrap_or(r"C:\Windows\System32\cmd.exe");
        let mut argv = vec![OsString::from("/c"), path.into()];
        argv.extend(args);
        (comspec.into(), argv)
    } else {
        (path, args)
    }
}
/// Hash of the account identity in `claude auth status` (email + organization id),
/// used only to detect two profiles that share one account. Returns `None` when
/// the output carries neither field. The hash is kept in memory and never leaves
/// the process, so the identity itself is not exposed anywhere.
fn account_fingerprint(out: &str) -> Option<u64> {
    let value: serde_json::Value = serde_json::from_str(out.trim()).ok()?;
    let field = |name: &str| {
        value
            .get(name)
            .and_then(serde_json::Value::as_str)
            .map(|v| v.trim().to_lowercase())
            .unwrap_or_default()
    };
    let (email, org) = (field("email"), field("orgId"));
    if email.is_empty() && org.is_empty() {
        return None;
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    email.hash(&mut hasher);
    org.hash(&mut hasher);
    Some(hasher.finish())
}
pub fn parse_status(provider: &str, out: &str, code: i32) -> io::Result<Status> {
    let lower = crate::proto::unicode::simple_lower(out);
    match provider {
        "claude" => {
            #[derive(Default, serde::Deserialize)]
            #[serde(default)]
            struct Claude {
                #[serde(rename = "loggedIn")]
                logged_in: bool,
                #[serde(rename = "authMethod")]
                method: String,
                #[serde(rename = "subscriptionType")]
                plan: String,
            }
            impl crate::proto::wire::GoWire for Claude {
                const GO_TYPE: &'static str = "ClaudeAuthStatus";
                const SCHEMAS: &'static [crate::proto::wire::Schema] =
                    &[crate::proto::wire::Schema {
                        name: "ClaudeAuthStatus",
                        fields: &[
                            crate::proto::wire::Field {
                                name: "loggedIn",
                                kind: "bool",
                            },
                            crate::proto::wire::Field {
                                name: "authMethod",
                                kind: "string",
                            },
                            crate::proto::wire::Field {
                                name: "subscriptionType",
                                kind: "string",
                            },
                        ],
                    }];
            }
            let parsed: Claude = crate::proto::wire::decode(out.trim().as_bytes())
                .map_err(|_| io::Error::other("could not read `claude auth status` output"))?;
            if parsed.logged_in {
                Ok(Status {
                    logged_in: true,
                    plan: parsed.plan,
                    method: parsed.method,
                    account: account_fingerprint(out),
                })
            } else {
                Ok(Status::default())
            }
        }
        "codex" => {
            if lower.contains("not logged in") || (code != 0 && !lower.contains("logged in")) {
                return Ok(Status::default());
            }
            let method = if lower.contains("chatgpt") {
                "chatgpt"
            } else if lower.contains("api key") || lower.contains("api-key") {
                "api-key"
            } else {
                ""
            };
            Ok(Status {
                logged_in: true,
                method: method.into(),
                ..Default::default()
            })
        }
        "grok" => {
            if lower.contains("not authenticated")
                || lower.contains("not logged in")
                || (!lower.contains("logged in") && !lower.contains("authenticated"))
            {
                return Ok(Status::default());
            }
            let method = ["grok.com", "x.ai"]
                .into_iter()
                .find(|method| lower.contains(method))
                .unwrap_or("");
            Ok(Status {
                logged_in: true,
                method: method.into(),
                ..Default::default()
            })
        }
        "opencode" => {
            let regex = regex::Regex::new(r"([0-9]+)[\t\n\x0b\x0c\r ]+credentials?")
                .expect("fixed Go status regex");
            let count = regex
                .captures(&lower)
                .and_then(|capture| capture[1].parse::<isize>().ok())
                .unwrap_or(-1);
            if count == 0 || (count < 0 && !lower.contains("credential")) {
                return Ok(Status::default());
            }
            Ok(Status {
                logged_in: true,
                plan: if lower.contains("opencode go") {
                    "go".into()
                } else {
                    String::new()
                },
                ..Default::default()
            })
        }
        _ => Err(io::Error::other(
            "provider does not support subscription profiles",
        )),
    }
}
#[cfg(test)]
mod tests;
