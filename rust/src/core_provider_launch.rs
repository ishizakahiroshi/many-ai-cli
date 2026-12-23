//! Portable provider launch definitions and pure argument planning.
//! A plan describes the existing CLI convention. The caller still authorizes
//! the run, resolves an executable and enforces the process environment.
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;

pub(crate) fn null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}
// encoding/json accepts a null element for a nonpointer value and leaves zero.
pub(crate) fn go_optional_vec<'de, D, T>(deserializer: D) -> Result<Option<Vec<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<Vec<Option<T>>>::deserialize(deserializer)?
        .map(|items| items.into_iter().map(Option::unwrap_or_default).collect()))
}
pub(crate) fn go_vec<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(go_optional_vec(deserializer)?.unwrap_or_default())
}
pub(crate) fn go_optional_map<'de, D, T>(
    deserializer: D,
) -> Result<Option<BTreeMap<String, T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(
        Option::<BTreeMap<String, Option<T>>>::deserialize(deserializer)?.map(|items| {
            items
                .into_iter()
                .map(|(key, value)| (key, value.unwrap_or_default()))
                .collect()
        }),
    )
}
pub(crate) fn go_map<'de, D, T>(deserializer: D) -> Result<BTreeMap<String, T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(go_optional_map(deserializer)?.unwrap_or_default())
}

/// Source: `internal/provider/schema.go`, `LaunchDefinition`.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LaunchDefinition {
    #[serde(
        rename = "executable",
        deserialize_with = "null_default",
        skip_serializing_if = "String::is_empty"
    )]
    pub executable: String,
    #[serde(
        rename = "executable_candidates",
        deserialize_with = "go_vec",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub executable_candidates: Vec<String>,
    #[serde(
        rename = "args",
        deserialize_with = "go_vec",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub args: Vec<String>,
    #[serde(
        rename = "model_args",
        deserialize_with = "go_vec",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub model_args: Vec<String>,
    #[serde(
        rename = "effort_args",
        deserialize_with = "go_vec",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub effort_args: Vec<String>,
    #[serde(
        rename = "effort_levels",
        deserialize_with = "go_vec",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub effort_levels: Vec<String>,
    /// Approval mode (`plan` / `acceptEdits` / `auto` / `bypassPermissions`) ->
    /// the provider's own argv for it. A mode without an entry is not offered
    /// for this provider, so an unmapped flag is never guessed.
    #[serde(
        rename = "permission_args",
        deserialize_with = "go_map",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub permission_args: BTreeMap<String, Vec<String>>,
    #[serde(
        rename = "allowed_env",
        deserialize_with = "go_vec",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub allowed_env: Vec<String>,
    #[serde(rename = "headless", skip_serializing_if = "Option::is_none")]
    pub headless: Option<HeadlessDefinition>,
    /// Name of the environment variable that moves the CLI's config directory
    /// (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, ...). Rust-only declarative field.
    #[serde(
        rename = "config_dir_env",
        deserialize_with = "null_default",
        skip_serializing_if = "String::is_empty"
    )]
    pub config_dir_env: String,
    /// The CLI's own arguments that open one of its earlier conversations
    /// again, with `{session_id}` for that conversation's id (Claude
    /// `["--resume", "{session_id}"]`, Codex `["resume", "{session_id}"]`).
    /// Empty: the Hub cannot open a stopped session of this CLI where it left
    /// off. Rust-only declarative field.
    #[serde(
        rename = "resume_args",
        deserialize_with = "go_vec",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub resume_args: Vec<String>,
    /// How the Hub finds the id to put there when the CLI names none to the
    /// Hub: the layout of the CLI's own conversation record
    /// (`application::agent_history::ResumeSource`). Rust-only declarative
    /// field.
    #[serde(
        rename = "resume_source",
        deserialize_with = "null_default",
        skip_serializing_if = "String::is_empty"
    )]
    pub resume_source: String,
}

/// The placeholder of `LaunchDefinition::resume_args`.
pub const RESUME_ID_PLACEHOLDER: &str = "{session_id}";

/// `launch.resume_args` with the conversation id filled in. `None` when the
/// CLI declares none, when the declaration does not name the id, or when the
/// id could pass as an option or a path (see
/// `core_provider_session::conversation_id_shape`).
pub fn resume_args(launch: Option<&LaunchDefinition>, id: &str) -> Option<Vec<String>> {
    let template = &launch?.resume_args;
    if template.is_empty()
        || !template
            .iter()
            .any(|arg| arg.contains(RESUME_ID_PLACEHOLDER))
        || !crate::core_provider_session::conversation_id_shape(id)
    {
        return None;
    }
    expand(template, "session_id", id).ok()
}

/// Source: `internal/provider/schema.go`, `HeadlessDefinition`.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HeadlessDefinition {
    #[serde(
        rename = "args",
        deserialize_with = "go_vec",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub args: Vec<String>,
    #[serde(
        rename = "format",
        deserialize_with = "null_default",
        skip_serializing_if = "String::is_empty"
    )]
    pub format: String,
    #[serde(
        rename = "prompt_via",
        deserialize_with = "null_default",
        skip_serializing_if = "String::is_empty"
    )]
    pub prompt_via: String,
}

/// Source: `internal/provider/launch.go`, `LaunchRequest`.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LaunchRequest {
    #[serde(rename = "Model", deserialize_with = "null_default")]
    pub model: String,
    #[serde(rename = "Effort", deserialize_with = "null_default")]
    pub effort: String,
    #[serde(rename = "SessionID", deserialize_with = "null_default")]
    pub session_id: String,
    #[serde(rename = "Prompt", deserialize_with = "null_default")]
    pub prompt: String,
    #[serde(rename = "Headless", deserialize_with = "null_default")]
    pub headless: bool,
}

/// Source: `internal/provider/launch.go`, `ResolvedLaunch`.
/// Unresolved executable candidates and argv; never execute this DTO directly.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ResolvedLaunch {
    #[serde(rename = "ExecutableCandidates", deserialize_with = "go_optional_vec")]
    pub executable_candidates: Option<Vec<String>>,
    #[serde(rename = "Args", deserialize_with = "go_optional_vec")]
    pub args: Option<Vec<String>>,
    #[serde(rename = "AllowedEnv", deserialize_with = "go_optional_vec")]
    pub allowed_env: Option<Vec<String>>,
    #[serde(rename = "Revision", deserialize_with = "null_default")]
    pub revision: String,
}

fn expand(args: &[String], key: &str, value: &str) -> Result<Vec<String>, String> {
    args.iter()
        .map(|arg| {
            let v = arg.replace(&format!("{{{key}}}"), value);
            if v.contains(['{', '}']) {
                Err("argv contains an unresolved placeholder".into())
            } else {
                Ok(v)
            }
        })
        .collect()
}
pub fn effort_args(
    provider: &str,
    launch: Option<&LaunchDefinition>,
    effort: &str,
) -> Result<Vec<String>, String> {
    let Some(launch) = launch else {
        return Ok(vec![]);
    };
    if effort.is_empty() {
        return Ok(vec![]);
    }
    if !launch.effort_levels.is_empty() && !launch.effort_levels.iter().any(|s| s == effort) {
        return Err(format!(
            "invalid effort {effort:?} for provider {:?}",
            provider
        ));
    }
    expand(&launch.effort_args, "effort", effort)
}
pub fn model_args(launch: Option<&LaunchDefinition>, model: &str) -> Result<Vec<String>, String> {
    if model.is_empty() {
        return Ok(vec![]);
    }
    launch
        .map(|l| expand(&l.model_args, "model", model))
        .unwrap_or(Ok(vec![]))
}
pub fn executable_candidates(
    provider: &str,
    launch: &LaunchDefinition,
) -> Result<Vec<String>, String> {
    let candidates: Vec<_> = std::iter::once(&launch.executable)
        .filter(|s| !s.is_empty())
        .chain(launch.executable_candidates.iter())
        .cloned()
        .collect();
    if candidates.is_empty() {
        return Err(format!("provider {:?} has no executable", provider));
    }
    Ok(candidates)
}

pub fn resolve_launch(
    provider: &str,
    launch: Option<&LaunchDefinition>,
    revision: &str,
    request: &LaunchRequest,
) -> Result<ResolvedLaunch, String> {
    let launch =
        launch.ok_or_else(|| format!("provider {:?} has no launch definition", provider))?;
    let candidates = executable_candidates(provider, launch)?;
    let mut args = launch.args.clone();
    if request.headless
        && let Some(headless) = &launch.headless
    {
        args.extend(headless.args.clone());
        if !request.prompt.is_empty() && headless.prompt_via == "arg" {
            args.push(argument_prompt(&request.prompt));
        }
    }
    if !request.model.is_empty() {
        args.extend(expand(&launch.model_args, "model", &request.model)?);
    }
    if !request.effort.is_empty() {
        args.extend(expand(&launch.effort_args, "effort", &request.effort)?);
    }
    Ok(ResolvedLaunch {
        executable_candidates: Some(candidates),
        args: if args.is_empty() { None } else { Some(args) },
        allowed_env: if launch.allowed_env.is_empty() {
            None
        } else {
            Some(launch.allowed_env.clone())
        },
        revision: revision.into(),
    })
}

/// A prompt passed as an argument must not be read as an option by the
/// provider's CLI, so one that starts with `-` gets a leading space. The prompt
/// is otherwise passed unchanged.
fn argument_prompt(prompt: &str) -> String {
    if prompt.starts_with('-') {
        format!(" {prompt}")
    } else {
        prompt.into()
    }
}

/// Build the argv consumed by the headless runner. An empty argv prompt is
/// significant here; registry planning separately models an omitted prompt.
pub fn headless_argv(
    args: &[String],
    prompt_via: &str,
    launch_args: &[String],
    prompt: &str,
) -> Vec<String> {
    let mut args = args.to_vec();
    if prompt_via.trim() == "arg" {
        args.push(argument_prompt(prompt));
    }
    args.extend_from_slice(launch_args);
    args
}

/// Shipped interactive CLI conventions are independent of custom manifests.
pub mod interactive {
    pub const MAX_EFFORT_LEVEL_LEN: usize = 32;
    /// One provider's effort mapping; the returned levels are an owned copy.
    #[derive(Clone, Debug)]
    pub struct EffortSupport {
        pub provider: String,
        pub levels: Vec<String>,
        pub accepts_any_level: bool,
        /// Call only after validate_effort has accepted the value.
        pub args: fn(&str) -> Vec<String>,
    }

    struct EffortSupportRow {
        provider: &'static str,
        levels: &'static [&'static str],
        accepts_any_level: bool,
        args: fn(&str) -> Vec<String>,
    }

    const EFFORT_SUPPORT_ROWS: &[EffortSupportRow] = &[
        EffortSupportRow {
            provider: "claude",
            levels: &["low", "medium", "high", "xhigh", "max"],
            accepts_any_level: false,
            args: |level| vec!["--effort".into(), level.into()],
        },
        EffortSupportRow {
            provider: "codex",
            levels: &["minimal", "low", "medium", "high", "xhigh", "max"],
            accepts_any_level: false,
            args: |level| vec!["-c".into(), format!("model_reasoning_effort={level:?}")],
        },
        EffortSupportRow {
            provider: "opencode",
            levels: &["low", "medium", "high"],
            accepts_any_level: true,
            args: |level| vec!["--variant".into(), level.into()],
        },
    ];

    pub fn effort_support_for(provider: &str) -> Option<EffortSupport> {
        EFFORT_SUPPORT_ROWS
            .iter()
            .find(|row| row.provider == provider)
            .map(|row| EffortSupport {
                provider: row.provider.into(),
                levels: row.levels.iter().map(|value| (*value).to_owned()).collect(),
                accepts_any_level: row.accepts_any_level,
                args: row.args,
            })
    }

    pub fn effort_providers() -> Vec<String> {
        EFFORT_SUPPORT_ROWS
            .iter()
            .map(|row| row.provider.to_owned())
            .collect()
    }

    pub fn effort_levels_for(provider: &str) -> Vec<String> {
        effort_support_for(provider)
            .map(|row| row.levels)
            .unwrap_or_default()
    }

    /// The shape every effort level keeps, shipped or declared: short, of
    /// letters, digits and `-_.`, never read as a flag (no leading `-`).
    pub fn valid_effort_level_shape(level: &str) -> bool {
        !level.is_empty()
            && level.len() <= MAX_EFFORT_LEVEL_LEN
            && !level.starts_with('-')
            && level
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
    }

    pub fn validate_effort(provider: &str, level: &str) -> Result<(), String> {
        if level.is_empty() {
            return Ok(());
        }
        let row = effort_support_for(provider)
            .ok_or_else(|| format!("provider {provider:?} does not support effort"))?;
        if !valid_effort_level_shape(level) {
            return Err("invalid effort value".into());
        }
        if row.accepts_any_level || row.levels.iter().any(|known| known == level) {
            return Ok(());
        }
        Err(format!(
            "invalid effort {level:?} for provider {provider:?}"
        ))
    }

    /// Like the source helper, argument construction does not validate the level.
    pub fn effort_args(provider: &str, level: &str) -> Vec<String> {
        if level.is_empty() {
            return Vec::new();
        }
        effort_support_for(provider)
            .map(|row| (row.args)(level))
            .unwrap_or_default()
    }

    pub fn model_args(model: &str) -> Vec<String> {
        if model.is_empty() {
            return Vec::new();
        }
        vec!["--model".into(), model.into()]
    }
}

/// Launch arguments for a permission mode, from `permissions.modes`: the entry
/// of that mode, else the `*` entry (with `{mode}` replaced). The second value
/// is the mode that was applied (empty when no argument was added).
pub fn permission_args(
    modes: Option<&BTreeMap<String, Vec<String>>>,
    mode: &str,
) -> (Vec<String>, String) {
    let values: Vec<String> = match modes {
        Some(modes) if !mode.is_empty() => modes
            .get(mode)
            .or_else(|| modes.get("*"))
            .map(|args| args.iter().map(|a| a.replace("{mode}", mode)).collect())
            .unwrap_or_default(),
        _ => vec![],
    };
    let applied = if values.is_empty() {
        String::new()
    } else {
        mode.into()
    };
    (values, applied)
}

/// Expand the shipped allowed-tools template without joining arguments.
pub fn allowed_tool_args(template: &[String], values: &[String]) -> Vec<String> {
    if values.is_empty() {
        return vec![];
    }
    let mut out = vec![];
    for entry in template {
        if entry == "{tools}" {
            out.extend(values.iter().cloned());
        } else if entry.contains("{tool}") {
            out.extend(values.iter().map(|v| entry.replace("{tool}", v)));
        } else {
            out.push(entry.clone());
        }
    }
    out
}
