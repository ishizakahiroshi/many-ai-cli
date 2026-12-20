//! Non-interactive, zero-cost AI CLI update compatibility self-check (A3).
//!
//! When a CLI's detected version or executable modification timestamp changes
//! (or on explicit user request), this service runs only `<exe> --help` (and
//! `<exe> <subcommand> --help` when headless launch uses a subcommand) to verify
//! that declared launch flags and paths still match the installed binary.
//!
//! Safety guarantees:
//! - Providers declared `human_only` or ACP are strictly skipped (zero spawns).
//! - Never launches an interactive session or LLM prompt (zero token/billing cost).
//! - Persists the last-seen `(executable, version_line, executable_modified_at)`
//!   and check result to `cli-compatibility.json` (private `0o600`), so unchanged
//!   binaries pay zero subprocesses on subsequent checks.
use crate::{
    config::{Resource, RuntimePaths},
    files::safe_fs::Dir,
    hub::{
        cli_version::{
            CliVersionCommand, CliVersionDependencies, CliVersionResult, MAX_CONCURRENCY,
            all_provider_ids, normalize_provider_ids,
        },
        http::{Request, Response, decode_json, require_method},
    },
    process::execpath::Resolver,
    profile::{declared, registry::Registry, version_variant},
    proto::{
        provider::Definition,
        time::format_go_rfc3339_layout,
        wire::{Field, GoWire, Schema, go_utf8_lossy},
    },
};
use futures_util::{StreamExt, stream};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};

pub const PATH: &str = "/api/cli-compatibility";
const HELP_OUTPUT_CAP: usize = 64 * 1024;
const HELP_TIMEOUT: Duration = Duration::from_secs(10);
const STORE_READ_CAP: usize = 256 * 1024;
const STORE_VERSION: u32 = 1;

pub const STATUS_OK: &str = "ok";
pub const STATUS_INCOMPATIBLE: &str = "incompatible";
pub const STATUS_CHECK_FAILED: &str = "check_failed";
pub const STATUS_SKIPPED_HUMAN_ONLY: &str = "skipped_human_only";
pub const STATUS_NOT_INSTALLED: &str = "not_installed";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CliMissingFlag {
    pub flag: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub subcommand: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CliCompatibilityRecord {
    pub provider: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub executable: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub version_line: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub previous_version_line: String,
    #[serde(default)]
    pub version_changed: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub executable_modified_at: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub checked_at: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_flags: Vec<CliMissingFlag>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_paths: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub help_error: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CliCompatibilitySnapshot {
    pub checked_at: String,
    pub results: Vec<CliCompatibilityRecord>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct PersistedStore {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    checked_at: String,
    #[serde(default)]
    providers: BTreeMap<String, CliCompatibilityRecord>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlagSpec {
    pub flag: String,
    pub source: String,
    /// When `true`, the flag may appear in either top-level `--help` or the
    /// headless subcommand's `--help`.
    pub allow_subcommand: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExpectedChecks {
    pub human_only: bool,
    pub top_level: Vec<FlagSpec>,
    pub headless_subcommand: Option<String>,
    pub subcommand_flags: Vec<FlagSpec>,
}

fn push_flag_tokens(
    out: &mut Vec<FlagSpec>,
    seen: &mut BTreeSet<(String, String)>,
    args: &[String],
    source: &str,
    allow_subcommand: bool,
) {
    for raw in args {
        let token = raw.trim();
        if !token.starts_with('-') || token == "-" || token == "--" {
            continue;
        }
        let flag = token.split('=').next().unwrap_or(token).trim();
        if flag.is_empty() || flag.contains('{') || flag.contains('}') {
            continue;
        }
        if seen.insert((flag.to_owned(), source.to_owned())) {
            out.push(FlagSpec {
                flag: flag.to_owned(),
                source: source.to_owned(),
                allow_subcommand,
            });
        }
    }
}

/// Extracts non-interactive `--help` flag expectations from a resolved provider
/// definition and optional detected version line (selecting matching
/// `version_variants`).
pub fn expected_checks(definition: &Definition, version_line: Option<&str>) -> ExpectedChecks {
    let resolved = declared::resolved_for(&definition.id, Some(definition))
        .unwrap_or_else(|| definition.clone());
    if declared::human_only_reason(&resolved).is_some() {
        return ExpectedChecks {
            human_only: true,
            ..Default::default()
        };
    }

    let variant = version_variant::select(&resolved.version_variants, version_line);
    let mut out = ExpectedChecks::default();
    let mut seen_top = BTreeSet::new();
    let mut seen_sub = BTreeSet::new();

    if let Some(launch) = &resolved.launch {
        let headless_sub = launch.headless.as_ref().and_then(|h| {
            h.args
                .first()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty() && !s.starts_with('-') && !s.contains('{'))
                .map(str::to_owned)
        });
        let has_sub = headless_sub.is_some();
        out.headless_subcommand = headless_sub;

        push_flag_tokens(
            &mut out.top_level,
            &mut seen_top,
            &launch.args,
            "launch.args",
            false,
        );

        if let Some(v) = variant {
            if let Some(v_launch) = &v.launch {
                push_flag_tokens(
                    &mut out.top_level,
                    &mut seen_top,
                    &v_launch.model_args,
                    "variant.model_args",
                    has_sub,
                );
                if v_launch.model_effort.is_empty() {
                    push_flag_tokens(
                        &mut out.top_level,
                        &mut seen_top,
                        &v_launch.effort_args,
                        "variant.effort_args",
                        has_sub,
                    );
                }
                if let Some(me) = &v_launch.model_env {
                    push_flag_tokens(
                        &mut out.top_level,
                        &mut seen_top,
                        &me.args,
                        "variant.model_env.args",
                        false,
                    );
                }
            } else {
                push_flag_tokens(
                    &mut out.top_level,
                    &mut seen_top,
                    &launch.model_args,
                    "launch.model_args",
                    has_sub,
                );
                push_flag_tokens(
                    &mut out.top_level,
                    &mut seen_top,
                    &launch.effort_args,
                    "launch.effort_args",
                    has_sub,
                );
            }
            if let Some(w) = &v.withhold {
                push_flag_tokens(
                    &mut out.top_level,
                    &mut seen_top,
                    &w.args,
                    "variant.withhold.args",
                    false,
                );
            }
        } else {
            push_flag_tokens(
                &mut out.top_level,
                &mut seen_top,
                &launch.model_args,
                "launch.model_args",
                has_sub,
            );
            push_flag_tokens(
                &mut out.top_level,
                &mut seen_top,
                &launch.effort_args,
                "launch.effort_args",
                has_sub,
            );
        }

        if let Some(headless) = &launch.headless {
            if has_sub {
                push_flag_tokens(
                    &mut out.subcommand_flags,
                    &mut seen_sub,
                    &headless.args[1..],
                    "launch.headless.args",
                    false,
                );
            } else {
                push_flag_tokens(
                    &mut out.top_level,
                    &mut seen_top,
                    &headless.args,
                    "launch.headless.args",
                    false,
                );
            }
        }
    }

    if let Some(perms) = &resolved.permissions {
        for (mode, args) in &perms.modes {
            let source = format!("permissions.modes.{mode}");
            push_flag_tokens(&mut out.top_level, &mut seen_top, args, &source, false);
        }
        push_flag_tokens(
            &mut out.top_level,
            &mut seen_top,
            &perms.allowed_tools_args,
            "permissions.allowed_tools_args",
            false,
        );
    }

    if let Some(models) = &resolved.models
        && let Some(list) = &models.list
    {
        push_flag_tokens(
            &mut out.top_level,
            &mut seen_top,
            &list.args,
            "models.list.args",
            false,
        );
    }

    out
}

fn is_flag_boundary_before(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, ',' | '[' | '(' | '|' | '/' | '\'' | '"' | '`')
}

fn is_flag_boundary_after(ch: char) -> bool {
    ch.is_whitespace()
        || matches!(
            ch,
            ',' | '=' | '[' | ']' | '<' | '>' | ')' | '|' | ':' | ';' | '.' | '\'' | '"' | '`'
        )
}

/// Token-boundary search for `flag` inside ANSI-stripped help text.
pub fn help_contains_flag(stripped_help: &str, flag: &str) -> bool {
    if flag.is_empty() {
        return true;
    }
    let bytes = stripped_help.as_bytes();
    let mut offset = 0;
    while let Some(pos) = stripped_help[offset..].find(flag) {
        let start = offset + pos;
        let end = start + flag.len();
        let before_ok = start == 0
            || stripped_help[..start]
                .chars()
                .next_back()
                .is_some_and(is_flag_boundary_before);
        let after_ok = end == bytes.len()
            || stripped_help[end..]
                .chars()
                .next()
                .is_some_and(is_flag_boundary_after);
        if before_ok && after_ok {
            return true;
        }
        offset = end;
    }
    false
}

/// Heuristic guarding against false-positive `incompatible` reports when a CLI
/// fails to print help (crash / auth error / empty output).
pub fn looks_like_help(stripped_help: &str) -> bool {
    let lower = stripped_help.to_ascii_lowercase();
    let non_empty_lines = stripped_help
        .lines()
        .filter(|l| !l.trim().is_empty())
        .count();
    non_empty_lines >= 3
        && (lower.contains("usage")
            || lower.contains("options")
            || lower.contains("flags")
            || lower.contains("commands")
            || lower.contains("--help")
            || lower.contains("-h,"))
}

pub fn verify_help_flags(
    top_help: &str,
    sub_help: Option<&str>,
    expected: &ExpectedChecks,
) -> Vec<CliMissingFlag> {
    let clean_top = crate::approval::identity::strip_ansi(top_help);
    let clean_sub = sub_help.map(crate::approval::identity::strip_ansi);
    let mut missing = Vec::new();
    for spec in &expected.top_level {
        let found_top = help_contains_flag(&clean_top, &spec.flag);
        let found_sub = spec.allow_subcommand
            && clean_sub
                .as_deref()
                .is_some_and(|sub| help_contains_flag(sub, &spec.flag));
        if !found_top && !found_sub {
            missing.push(CliMissingFlag {
                flag: spec.flag.clone(),
                source: spec.source.clone(),
                subcommand: String::new(),
            });
        }
    }
    if let (Some(subcmd), Some(sub_text)) = (&expected.headless_subcommand, clean_sub.as_deref()) {
        for spec in &expected.subcommand_flags {
            if !help_contains_flag(sub_text, &spec.flag) {
                missing.push(CliMissingFlag {
                    flag: spec.flag.clone(),
                    source: spec.source.clone(),
                    subcommand: subcmd.clone(),
                });
            }
        }
    }
    missing
}

pub fn needs_recheck(
    previous: Option<&CliCompatibilityRecord>,
    executable: &str,
    version_line: &str,
    modified_at: &str,
) -> bool {
    let Some(prev) = previous else {
        return true;
    };
    prev.executable != executable
        || prev.version_line != version_line
        || prev.executable_modified_at != modified_at
        || prev.status == STATUS_CHECK_FAILED
}

fn check_dangling_standalone_link(
    definition: &Definition,
    environment: &[String],
) -> Option<String> {
    let env_name = definition
        .launch
        .as_ref()
        .map(|l| l.config_dir_env.as_str())
        .filter(|s| !s.is_empty())?;
    let home = environment
        .iter()
        .filter_map(|entry| entry.split_once('='))
        .find(|(k, _)| k.eq_ignore_ascii_case(env_name))
        .map(|(_, v)| PathBuf::from(v))
        .filter(|p| !p.as_os_str().is_empty())?;
    let current = home.join("packages").join("standalone").join("current");
    if std::fs::symlink_metadata(&current).is_ok()
        && matches!(std::fs::metadata(&current), Err(e) if e.kind() == io::ErrorKind::NotFound)
    {
        return Some(format!(
            "dangling standalone symlink: {}",
            current.display()
        ));
    }
    None
}

fn is_gh_wrapper_executable(executable: &str) -> bool {
    Path::new(executable)
        .file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|stem| stem.eq_ignore_ascii_case("gh"))
}

fn load_persisted(paths: &RuntimePaths) -> PersistedStore {
    let path = paths.resource(Resource::CliCompatibility);
    let Ok(bytes) = std::fs::read(&path) else {
        return PersistedStore {
            version: STORE_VERSION,
            ..Default::default()
        };
    };
    if bytes.len() > STORE_READ_CAP {
        return PersistedStore {
            version: STORE_VERSION,
            ..Default::default()
        };
    }
    serde_json::from_slice::<PersistedStore>(&bytes).unwrap_or(PersistedStore {
        version: STORE_VERSION,
        ..Default::default()
    })
}

fn save_persisted(paths: &RuntimePaths, store: &PersistedStore) {
    let Ok(bytes) = serde_json::to_vec_pretty(store) else {
        return;
    };
    let Ok(dir) = Dir::open_or_create_private_components(paths.root()) else {
        return;
    };
    let _ = dir.replace("cli-compatibility.json", &bytes, 0o600);
}

/// Read-only inspection of persisted CLI compatibility issues for `doctor`
/// (zero subprocess spawns).
pub fn persisted_incompatibilities(paths: &RuntimePaths) -> Vec<CliCompatibilityRecord> {
    let store = load_persisted(paths);
    store
        .providers
        .into_values()
        .filter(|r| r.status == STATUS_INCOMPATIBLE || !r.missing_paths.is_empty())
        .collect()
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct CheckRequest {
    providers: Vec<String>,
    force: bool,
}
impl GoWire for CheckRequest {
    const GO_TYPE: &'static str = "CliCompatibilityRequest";
    const SCHEMAS: &'static [Schema] = &[Schema {
        name: "CliCompatibilityRequest",
        fields: &[
            Field {
                name: "providers",
                kind: "[]string",
            },
            Field {
                name: "force",
                kind: "bool",
            },
        ],
    }];
}

pub struct CliCompatibilityService {
    paths: RuntimePaths,
    dependencies: CliVersionDependencies,
    state: Mutex<PersistedStore>,
}

impl CliCompatibilityService {
    pub fn new(paths: RuntimePaths, dependencies: CliVersionDependencies) -> Self {
        let store = load_persisted(&paths);
        Self {
            paths,
            dependencies,
            state: Mutex::new(store),
        }
    }

    pub fn snapshot(&self) -> CliCompatibilitySnapshot {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        CliCompatibilitySnapshot {
            checked_at: guard.checked_at.clone(),
            results: guard.providers.values().cloned().collect(),
        }
    }

    /// Called after a CLI version check or update finishes. Runs `--help` only
    /// when `(executable, version_line, executable_modified_at)` changed (or
    /// `force == true`). Strictly skips `human_only` providers.
    pub async fn observe_version(
        &self,
        id: &str,
        definition: &Definition,
        version: &CliVersionResult,
        force: bool,
    ) -> CliCompatibilityRecord {
        let checked_at =
            format_go_rfc3339_layout((self.dependencies.clock)(), 0, false).unwrap_or_default();
        let expected = expected_checks(
            definition,
            (!version.version_line.is_empty()).then_some(version.version_line.as_str()),
        );
        if expected.human_only {
            let rec = CliCompatibilityRecord {
                provider: id.into(),
                checked_at,
                status: STATUS_SKIPPED_HUMAN_ONLY.into(),
                ..Default::default()
            };
            self.store_record(rec.clone());
            return rec;
        }
        if !version.error.is_empty() || version.executable.is_empty() {
            let rec = CliCompatibilityRecord {
                provider: id.into(),
                executable: version.executable.clone(),
                version_line: version.version_line.clone(),
                executable_modified_at: version.executable_modified_at.clone(),
                checked_at,
                status: STATUS_NOT_INSTALLED.into(),
                ..Default::default()
            };
            self.store_record(rec.clone());
            return rec;
        }

        let prev = {
            let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.providers.get(id).cloned()
        };
        if !force
            && !needs_recheck(
                prev.as_ref(),
                &version.executable,
                &version.version_line,
                &version.executable_modified_at,
            )
            && let Some(cached) = prev
        {
            return cached;
        }

        let previous_version_line = prev
            .as_ref()
            .map(|p| p.version_line.clone())
            .unwrap_or_default();
        let version_changed = !previous_version_line.is_empty()
            && !version.version_line.is_empty()
            && previous_version_line != version.version_line;

        let mut missing_paths = Vec::new();
        let environment = self
            .dependencies
            .path_environment
            .sanitize(&self.dependencies.environment)
            .unwrap_or_default();
        if let Some(dangling) = check_dangling_standalone_link(definition, &environment) {
            missing_paths.push(dangling);
        }

        if is_gh_wrapper_executable(&version.executable) {
            let rec = CliCompatibilityRecord {
                provider: id.into(),
                executable: version.executable.clone(),
                version_line: version.version_line.clone(),
                previous_version_line,
                version_changed,
                executable_modified_at: version.executable_modified_at.clone(),
                checked_at,
                status: if missing_paths.is_empty() {
                    STATUS_OK.into()
                } else {
                    STATUS_INCOMPATIBLE.into()
                },
                missing_flags: Vec::new(),
                missing_paths,
                help_error: String::new(),
            };
            self.store_record(rec.clone());
            return rec;
        }

        let Some(executor) = &self.dependencies.executor else {
            let rec = CliCompatibilityRecord {
                provider: id.into(),
                executable: version.executable.clone(),
                version_line: version.version_line.clone(),
                previous_version_line,
                version_changed,
                executable_modified_at: version.executable_modified_at.clone(),
                checked_at,
                status: STATUS_CHECK_FAILED.into(),
                missing_flags: Vec::new(),
                missing_paths,
                help_error: "compatibility runner unavailable".into(),
            };
            self.store_record(rec.clone());
            return rec;
        };

        let resolver = Resolver::new(
            self.dependencies.platform,
            &environment,
            &self.dependencies.cwd,
            self.dependencies.executable_fs.as_ref(),
        );
        let help_args = vec!["--help".to_owned()];
        let top_cmd = resolver.resolve(&version.executable, &help_args);
        let top_out = executor
            .execute(CliVersionCommand {
                executable: top_cmd.executable,
                args: top_cmd.args,
                cwd: self.dependencies.cwd.clone(),
                environment: environment.clone(),
                platform: self.dependencies.platform,
                timeout: HELP_TIMEOUT,
                output_cap: HELP_OUTPUT_CAP,
            })
            .await;

        let (top_text, help_error) = match top_out {
            Ok(output) => {
                let text = go_utf8_lossy(&output.output);
                let stripped = crate::approval::identity::strip_ansi(&text);
                if output.timed_out {
                    (String::new(), "help command timed out".to_owned())
                } else if output.exit_code == 0 || looks_like_help(&stripped) {
                    (text, String::new())
                } else {
                    (
                        String::new(),
                        format!("help command exited with code {}", output.exit_code),
                    )
                }
            }
            Err(_) => (
                String::new(),
                "help command could not be executed".to_owned(),
            ),
        };

        if !help_error.is_empty() {
            let rec = CliCompatibilityRecord {
                provider: id.into(),
                executable: version.executable.clone(),
                version_line: version.version_line.clone(),
                previous_version_line,
                version_changed,
                executable_modified_at: version.executable_modified_at.clone(),
                checked_at,
                status: STATUS_CHECK_FAILED.into(),
                missing_flags: Vec::new(),
                missing_paths,
                help_error,
            };
            self.store_record(rec.clone());
            return rec;
        }

        let sub_text = if let Some(subcmd) = &expected.headless_subcommand {
            let sub_args = vec![subcmd.clone(), "--help".to_owned()];
            let sub_cmd = resolver.resolve(&version.executable, &sub_args);
            executor
                .execute(CliVersionCommand {
                    executable: sub_cmd.executable,
                    args: sub_cmd.args,
                    cwd: self.dependencies.cwd.clone(),
                    environment,
                    platform: self.dependencies.platform,
                    timeout: HELP_TIMEOUT,
                    output_cap: HELP_OUTPUT_CAP,
                })
                .await
                .ok()
                .filter(|o| !o.timed_out)
                .map(|o| go_utf8_lossy(&o.output))
                .filter(|txt| looks_like_help(&crate::approval::identity::strip_ansi(txt)))
        } else {
            None
        };

        let missing_flags = verify_help_flags(&top_text, sub_text.as_deref(), &expected);
        let status = if missing_flags.is_empty() && missing_paths.is_empty() {
            STATUS_OK.into()
        } else {
            STATUS_INCOMPATIBLE.into()
        };

        let rec = CliCompatibilityRecord {
            provider: id.into(),
            executable: version.executable.clone(),
            version_line: version.version_line.clone(),
            previous_version_line,
            version_changed,
            executable_modified_at: version.executable_modified_at.clone(),
            checked_at,
            status,
            missing_flags,
            missing_paths,
            help_error: String::new(),
        };
        self.store_record(rec.clone());
        rec
    }

    fn store_record(&self, record: CliCompatibilityRecord) {
        let snapshot_to_save = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.version = STORE_VERSION;
            if !record.checked_at.is_empty() {
                guard.checked_at = record.checked_at.clone();
            }
            guard.providers.insert(record.provider.clone(), record);
            guard.clone()
        };
        save_persisted(&self.paths, &snapshot_to_save);
    }

    pub async fn handle_authenticated(
        &self,
        request: &Request,
        registry: Option<&Registry>,
        versions: &crate::hub::cli_version::CliVersionHttp,
    ) -> Response {
        if let Err(response) = require_method(request, &["GET", "POST"]) {
            return response;
        }
        if request.method == "GET" {
            return Response::json(200, &self.snapshot()).no_store();
        }
        let body: CheckRequest = if request.body.is_empty() {
            CheckRequest::default()
        } else {
            match decode_json(request) {
                Ok(v) => v,
                Err(e) => return e,
            }
        };
        let Some(registry) = registry else {
            return Response::error(
                503,
                "provider_registry_unavailable",
                "provider registry unavailable",
            );
        };
        let ids = if body.providers.is_empty() {
            all_provider_ids(registry)
        } else {
            normalize_provider_ids(&body.providers)
        };
        let force = body.force;
        let _results = stream::iter(ids.into_iter().map(|id| async move {
            let Some(effective) = registry.lookup(&id) else {
                return;
            };
            if let Ok(ver) = versions.check_one(&id, &effective.definition).await {
                let _ = self
                    .observe_version(&id, &effective.definition, &ver, force)
                    .await;
            }
        }))
        .buffer_unordered(MAX_CONCURRENCY)
        .collect::<Vec<_>>()
        .await;
        Response::json(200, &self.snapshot()).no_store()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        hub::cli_version::{CliVersionExecutor, CliVersionFailure, CliVersionProcessOutput},
        process::execpath::{ExecutableFs, Platform},
        proto::{
            core::CoreFuture,
            provider::{
                HeadlessDefinition, LaunchDefinition, PermissionsDefinition,
                VariantLaunchDefinition, VersionVariantDefinition,
            },
            time::Timestamp,
        },
    };
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    struct FakeFs;
    impl ExecutableFs for FakeFs {
        fn exists(&self, _path: &str) -> bool {
            true
        }
        fn is_executable(&self, _path: &str, _platform: Platform) -> bool {
            true
        }
        fn read(&self, _path: &str) -> io::Result<Vec<u8>> {
            Ok(Vec::new())
        }
    }
    struct IdentityEnvironment;
    impl crate::application::spawn_policy::PathEnvironment for IdentityEnvironment {
        fn sanitize(&self, environment: &[String]) -> io::Result<Vec<String>> {
            Ok(environment.to_vec())
        }
    }

    struct FakeExec {
        calls: Arc<AtomicUsize>,
        responses: BTreeMap<Vec<String>, CliVersionProcessOutput>,
    }
    impl CliVersionExecutor for FakeExec {
        fn execute<'a>(
            &'a self,
            command: CliVersionCommand,
        ) -> CoreFuture<'a, Result<CliVersionProcessOutput, CliVersionFailure>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let out =
                self.responses
                    .get(&command.args)
                    .cloned()
                    .unwrap_or(CliVersionProcessOutput {
                        output: b"Usage: tool [OPTIONS]\n  --help  Show help\n".to_vec(),
                        exit_code: 0,
                        timed_out: false,
                        start_failed: false,
                    });
            Box::pin(async move { Ok(out) })
        }
    }

    fn sample_def() -> Definition {
        Definition {
            id: "synthetic-cli".into(),
            launch: Some(LaunchDefinition {
                executable: "synthetic-cli".into(),
                model_args: vec!["--model".into(), "{model}".into()],
                effort_args: vec!["--variant".into(), "{effort}".into()],
                headless: Some(HeadlessDefinition {
                    args: vec!["run".into(), "--format".into(), "default".into()],
                    ..Default::default()
                }),
                ..Default::default()
            }),
            permissions: Some(PermissionsDefinition {
                modes: BTreeMap::from([("bypassPermissions".into(), vec!["--auto".into()])]),
                ..Default::default()
            }),
            version_variants: vec![VersionVariantDefinition {
                version_pattern: r"^2\.".into(),
                launch: Some(VariantLaunchDefinition {
                    model_args: vec!["--model".into(), "{model}".into()],
                    model_effort: "{model}#{effort}".into(),
                    ..Default::default()
                }),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn flag_boundary_matching_rejects_partial_substrings() {
        let help = "Usage: cli [OPTIONS]\n  --permission-mode <m>\n  --auto-review\n";
        assert!(help_contains_flag(help, "--permission-mode"));
        assert!(!help_contains_flag(help, "-p"));
        assert!(!help_contains_flag(help, "--auto"));
        assert!(help_contains_flag(help, "--auto-review"));
    }

    #[test]
    fn expected_checks_respects_version_variant_and_headless_subcommand() {
        let def = sample_def();
        let v1 = expected_checks(&def, Some("1.5.0"));
        assert_eq!(v1.headless_subcommand.as_deref(), Some("run"));
        assert!(v1.top_level.iter().any(|f| f.flag == "--variant"));
        assert!(v1.subcommand_flags.iter().any(|f| f.flag == "--format"));

        // v2 folds effort into model_effort and drops --variant.
        let v2 = expected_checks(&def, Some("2.5.1"));
        assert!(!v2.top_level.iter().any(|f| f.flag == "--variant"));
        assert!(
            v2.top_level
                .iter()
                .any(|f| f.flag == "--model" && f.allow_subcommand)
        );
    }

    #[tokio::test]
    async fn human_only_provider_is_never_executed() {
        let temp = tempfile::tempdir().unwrap();
        let trial = temp.path().join("trial");
        std::fs::create_dir(&trial).unwrap();
        let paths = RuntimePaths::trial(&trial, 49691, &temp.path().join("installed")).unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let service = CliCompatibilityService::new(
            paths,
            CliVersionDependencies {
                executor: Some(Arc::new(FakeExec {
                    calls: calls.clone(),
                    responses: BTreeMap::new(),
                })),
                cwd: temp.path().to_path_buf(),
                environment: Vec::new(),
                platform: Platform::Unix,
                path_environment: Arc::new(IdentityEnvironment),
                executable_fs: Arc::new(FakeFs),
                modified_at: Arc::new(|_| None),
                clock: Arc::new(Timestamp::now),
            },
        );
        let mut def = sample_def();
        def.human_only = true;
        let ver = CliVersionResult {
            provider: def.id.clone(),
            executable: "/usr/bin/synthetic-cli".into(),
            version_line: "1.0.0".into(),
            ..Default::default()
        };
        let rec = service.observe_version(&def.id, &def, &ver, true).await;
        assert_eq!(rec.status, STATUS_SKIPPED_HUMAN_ONLY);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn detects_missing_flag_on_version_change_and_caches_unchanged_runs() {
        let temp = tempfile::tempdir().unwrap();
        let trial = temp.path().join("trial");
        std::fs::create_dir(&trial).unwrap();
        let paths = RuntimePaths::trial(&trial, 49692, &temp.path().join("installed")).unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let mut responses = BTreeMap::new();
        responses.insert(
            vec!["--help".into()],
            CliVersionProcessOutput {
                output: b"Usage: synthetic-cli [OPTIONS]\n  --auto  Enable auto\n".to_vec(),
                exit_code: 0,
                timed_out: false,
                start_failed: false,
            },
        );
        responses.insert(
            vec!["run".into(), "--help".into()],
            CliVersionProcessOutput {
                output: b"Usage: synthetic-cli run [OPTIONS]\n  --model <m>\n  --format <f>\n"
                    .to_vec(),
                exit_code: 0,
                timed_out: false,
                start_failed: false,
            },
        );
        let service = CliCompatibilityService::new(
            paths.clone(),
            CliVersionDependencies {
                executor: Some(Arc::new(FakeExec {
                    calls: calls.clone(),
                    responses,
                })),
                cwd: temp.path().to_path_buf(),
                environment: Vec::new(),
                platform: Platform::Unix,
                path_environment: Arc::new(IdentityEnvironment),
                executable_fs: Arc::new(FakeFs),
                modified_at: Arc::new(|_| None),
                clock: Arc::new(Timestamp::now),
            },
        );
        let def = sample_def();
        // v1 expects --variant, which is absent in help -> incompatible.
        let v1_res = CliVersionResult {
            provider: def.id.clone(),
            executable: "/usr/bin/synthetic-cli".into(),
            version_line: "1.9.0".into(),
            executable_modified_at: "2026-12-01T00:00:00Z".into(),
            ..Default::default()
        };
        let rec1 = service.observe_version(&def.id, &def, &v1_res, false).await;
        assert_eq!(rec1.status, STATUS_INCOMPATIBLE);
        assert_eq!(rec1.missing_flags.len(), 1);
        assert_eq!(rec1.missing_flags[0].flag, "--variant");
        let calls_after_first = calls.load(Ordering::SeqCst);
        assert_eq!(calls_after_first, 2);

        // Same version + mtime -> zero subprocesses (cached).
        let rec_cached = service.observe_version(&def.id, &def, &v1_res, false).await;
        assert_eq!(rec_cached.status, STATUS_INCOMPATIBLE);
        assert_eq!(calls.load(Ordering::SeqCst), calls_after_first);

        // Upgraded to v2.5.1 -> rechecks automatically, records version_changed=true, now OK.
        let v2_res = CliVersionResult {
            version_line: "2.5.1".into(),
            executable_modified_at: "2026-12-20T00:00:00Z".into(),
            ..v1_res
        };
        let rec2 = service.observe_version(&def.id, &def, &v2_res, false).await;
        assert_eq!(rec2.status, STATUS_OK);
        assert!(rec2.version_changed);
        assert_eq!(rec2.previous_version_line, "1.9.0");
        assert!(persisted_incompatibilities(&paths).is_empty());
    }
}
