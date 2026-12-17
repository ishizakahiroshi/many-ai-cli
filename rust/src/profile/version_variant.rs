//! Version variants of a provider's launch (`version_variants` in a definition).
//!
//! A CLI that changed between versions how it takes a model, an effort, its
//! model list or its login declares the other version in its definition, so no
//! code branches on a provider id. Which variant applies is read from the CLI's
//! own version line (the first non-empty line it prints for its version
//! arguments). An unknown version, a CLI that does not answer, or a line no
//! pattern matches keeps the definition as written (for OpenCode: v1).
//!
//! Cost: reading the version starts the CLI once (`<cli> --version`, at most
//! [`VERSION_TIMEOUT`]). The line is cached in the runtime's `tmp` folder
//! ([`CACHE_FILE`]), keyed by the path that was run (the `.cmd` shim when the
//! CLI is started through one), its size and its modification time, so a launch
//! of an unchanged CLI reads one small file and starts nothing. Installing or
//! upgrading the CLI rewrites that file, so its version is read again. Only a
//! provider that declares a variant is checked; every other launch pays nothing.
use crate::proto::provider::{
    LaunchDefinition, ModelEnvDefinition, ModelListDefinition, VariantWithholdDefinition,
    VersionVariantDefinition,
};
use std::{
    collections::BTreeMap,
    future::Future,
    path::{Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};

/// How long the version command may run before the launch goes on as written.
pub const VERSION_TIMEOUT: Duration = Duration::from_secs(8);
/// How much of the version command's output is read.
pub const VERSION_OUTPUT_CAP: usize = 16 * 1024;
/// The cache file in the runtime's `tmp` folder.
pub const CACHE_FILE: &str = "cli-version-variants.json";
const CACHE_READ_CAP: usize = 64 * 1024;
const CACHE_ENTRIES: usize = 32;
const VERSION_LINE_LIMIT: usize = 200;
/// A version pattern longer than this is refused (validation) and never compiled.
pub const PATTERN_LIMIT: usize = 200;

/// The first non-empty line of a version command's output, trimmed. Empty when
/// there is none (the version is then unknown).
pub fn version_line(output: &[u8]) -> String {
    let text = String::from_utf8_lossy(output);
    let line = text
        .split('\n')
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    line.chars().take(VERSION_LINE_LIMIT).collect()
}

fn pattern(source: &str) -> Option<regex::Regex> {
    if source.is_empty() || source.len() > PATTERN_LIMIT {
        return None;
    }
    regex::RegexBuilder::new(source)
        .size_limit(1 << 16)
        .dfa_size_limit(1 << 16)
        .build()
        .ok()
}

/// Whether `source` is a version pattern the Hub can use.
pub fn valid_pattern(source: &str) -> bool {
    pattern(source).is_some()
}

/// The variant that applies to a CLI whose version line is `version`: the first
/// one whose pattern matches it. `None` (the definition as written) when the
/// version is unknown or nothing matches.
pub fn select<'a>(
    variants: &'a [VersionVariantDefinition],
    version: Option<&str>,
) -> Option<&'a VersionVariantDefinition> {
    let line = version.map(str::trim).filter(|line| !line.is_empty())?;
    variants
        .iter()
        .find(|variant| pattern(&variant.version_pattern).is_some_and(|re| re.is_match(line)))
}

/// Whether a version line names an old major version (0 or 1, as `1.19.5` or
/// `opencode v1.19.5`): the definition as written is the one for it. A line
/// that names no version, or a newer one that no variant matches, is not.
pub fn names_an_old_version(version: &str) -> bool {
    let line = version.trim();
    let word = line.split_whitespace().last().unwrap_or("");
    let number = word.strip_prefix(['v', 'V']).unwrap_or(word);
    let Some((major, rest)) = number.split_once('.') else {
        return false;
    };
    rest.starts_with(|c: char| c.is_ascii_digit())
        && !major.is_empty()
        && major.chars().all(|c| c.is_ascii_digit())
        && major.parse::<u32>().is_ok_and(|major| major <= 1)
}

/// The login arguments of a variant, when it declares its own.
pub fn login_args(variant: &VersionVariantDefinition) -> Option<Vec<String>> {
    variant
        .login
        .as_ref()
        .map(|login| login.args.clone())
        .filter(|args| !args.is_empty())
}

/// The model list command of a variant, when it declares its own.
pub fn model_list(variant: &VersionVariantDefinition) -> Option<ModelListDefinition> {
    variant
        .models
        .as_ref()
        .and_then(|models| models.list.clone())
        .filter(|list| !list.args.is_empty())
}

/// The model and effort mapping of a launch after a variant: what the variant
/// writes, else the definition's own launch value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VariantLaunch {
    pub model_args: Vec<String>,
    pub effort_args: Vec<String>,
    pub effort_levels: Vec<String>,
    pub model_effort: String,
    pub model_env: Option<ModelEnv>,
}
/// An interactive launch's model in an environment variable (see
/// [`ModelEnvDefinition`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelEnv {
    pub name: String,
    pub json_key: String,
    /// Added to the launch when the model went in the variable.
    pub args: Vec<String>,
    /// The user's own arguments that keep `args` from being added.
    pub args_unless: Vec<String>,
}
pub fn launch(
    base: Option<&LaunchDefinition>,
    variant: &VersionVariantDefinition,
) -> VariantLaunch {
    let own = variant.launch.clone().unwrap_or_default();
    let base = base.cloned().unwrap_or_default();
    let pick = |own: Vec<String>, base: Vec<String>| if own.is_empty() { base } else { own };
    VariantLaunch {
        model_args: pick(own.model_args, base.model_args),
        effort_args: pick(own.effort_args, base.effort_args),
        effort_levels: base.effort_levels,
        model_effort: own.model_effort,
        model_env: own
            .model_env
            .filter(|env| !env.name.is_empty() && !env.json_key.is_empty())
            .map(
                |ModelEnvDefinition {
                     name,
                     json_key,
                     args,
                     args_unless,
                 }| ModelEnv {
                    name,
                    json_key,
                    args,
                    args_unless,
                },
            ),
    }
}

/// Whether the user's own arguments hold `flag`, as written or as
/// `<flag>=<value>`.
pub fn has_flag(user_args: &[String], flag: &str) -> bool {
    user_args.iter().any(|arg| {
        arg == flag
            || arg
                .strip_prefix(flag)
                .is_some_and(|rest| rest.starts_with('='))
    })
}

/// What one launch passes for its model and effort after a variant. The
/// diagnostics are reasons only, never a value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelDelivery {
    pub args: Vec<String>,
    /// `(name, value)` for the CLI's environment.
    pub env: Option<(String, String)>,
    pub effort_applied: bool,
    pub diagnostics: Vec<String>,
}

fn expand(args: &[String], key: &str, value: &str) -> Result<Vec<String>, String> {
    args.iter()
        .map(|arg| {
            let expanded = arg.replace(&format!("{{{key}}}"), value);
            if expanded.contains(['{', '}']) {
                Err("argv contains an unresolved placeholder".into())
            } else {
                Ok(expanded)
            }
        })
        .collect()
}

/// The model and effort of one launch. `user_args` are the arguments the user
/// gave the CLI (read only for the model variable's `args_unless`); `existing`
/// reads the value the CLI would otherwise inherit for an environment variable
/// name.
pub fn deliver(
    launch: &VariantLaunch,
    model: &str,
    effort: &str,
    headless: bool,
    user_args: &[String],
    existing: impl Fn(&str) -> Option<String>,
) -> ModelDelivery {
    let mut out = ModelDelivery::default();
    let effort = if effort.is_empty() {
        ""
    } else if !launch.effort_levels.is_empty() && !launch.effort_levels.iter().any(|l| l == effort)
    {
        out.diagnostics
            .push("effort ignored: not an effort level of this provider".into());
        ""
    } else {
        effort
    };
    let folded = !effort.is_empty() && !launch.model_effort.is_empty();
    if folded && model.is_empty() {
        out.diagnostics.push(
            "effort ignored: this CLI version takes the effort only together with a model".into(),
        );
    }
    let value = if model.is_empty() {
        String::new()
    } else if folded {
        launch
            .model_effort
            .replace("{model}", model)
            .replace("{effort}", effort)
    } else {
        model.to_owned()
    };
    let mut effort_args = Vec::new();
    if !effort.is_empty() && launch.model_effort.is_empty() {
        match expand(&launch.effort_args, "effort", effort) {
            Ok(args) if !args.is_empty() => effort_args = args,
            Ok(_) => out
                .diagnostics
                .push("effort ignored: provider definition has no effort mapping".into()),
            Err(reason) => out.diagnostics.push(format!("effort ignored: {reason}")),
        }
    }
    let model_applied = if value.is_empty() {
        false
    } else if let Some(env) = launch.model_env.as_ref().filter(|_| !headless) {
        match merge_model_env(existing(&env.name).as_deref(), &env.json_key, &value) {
            Ok(json) => {
                out.env = Some((env.name.clone(), json));
                // Some CLIs read the variable only with these (a server of the
                // session's own instead of one already running with the value
                // it started with), unless the user already chose how it runs.
                if !env.args_unless.iter().any(|flag| has_flag(user_args, flag)) {
                    out.args.extend(env.args.iter().cloned());
                }
                true
            }
            Err(reason) => {
                out.diagnostics.push(format!("model ignored: {reason}"));
                false
            }
        }
    } else if launch.model_args.is_empty() {
        out.diagnostics
            .push("model ignored: provider definition has no model mapping".into());
        false
    } else {
        match expand(&launch.model_args, "model", &value) {
            Ok(args) => {
                out.args.extend(args);
                true
            }
            Err(reason) => {
                out.diagnostics.push(format!("model ignored: {reason}"));
                false
            }
        }
    };
    if folded && !model.is_empty() && !model_applied {
        out.diagnostics
            .push("effort ignored: it goes with the model, which was not passed".into());
    }
    out.effort_applied = (folded && model_applied) || !effort_args.is_empty();
    out.args.extend(effort_args);
    out
}

/// The environment value that carries `value` as JSON key `key`. A value the
/// user already set is kept: a JSON object gets only that key replaced, and
/// anything else is not overridden (the error says so, without the value).
pub fn merge_model_env(existing: Option<&str>, key: &str, value: &str) -> Result<String, String> {
    let mut object = match existing.map(str::trim).filter(|v| !v.is_empty()) {
        None => serde_json::Map::new(),
        Some(text) => match serde_json::from_str::<serde_json::Value>(text) {
            Ok(serde_json::Value::Object(object)) => object,
            _ => {
                return Err(
                    "the environment variable that carries it is already set and is not a JSON object, so it was left as it is"
                        .into(),
                );
            }
        },
    };
    object.insert(key.to_owned(), serde_json::Value::String(value.to_owned()));
    serde_json::to_string(&serde_json::Value::Object(object))
        .map_err(|_| "the model could not be written as JSON".into())
}

/// What a session of a subscription profile that withholds the person's own
/// skills and global instructions gets from a version's `withhold`: its
/// variables, and its config entries added to the JSON object their variable
/// already carries (`existing` reads the value the provider would otherwise
/// get, the model value of this launch included). An error is a reason, never
/// a value: the entries cannot be added, and the session must not launch.
pub fn withhold_environment(
    withhold: &VariantWithholdDefinition,
    existing: impl Fn(&str) -> Option<String>,
) -> Result<Vec<(String, String)>, String> {
    let mut out: Vec<(String, String)> = withhold
        .env
        .iter()
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    if let Some(config) = &withhold.config_env {
        let value = append_config_env(
            existing(&config.name).as_deref(),
            &config.json_key,
            &config.append,
        )
        .map_err(|reason| format!("the environment variable {} {reason}", config.name))?;
        out.push((config.name.clone(), value));
    }
    Ok(out)
}

/// The JSON object in `existing` (an empty one when unset) with `entries`
/// added to the end of its list at `key` (a new list when the key is missing
/// or null). Everything else the user set is kept. The error says why nothing
/// could be added, without the value.
pub fn append_config_env(
    existing: Option<&str>,
    key: &str,
    entries: &[BTreeMap<String, String>],
) -> Result<String, String> {
    use serde_json::Value;
    let mut object = match existing.map(str::trim).filter(|v| !v.is_empty()) {
        None => serde_json::Map::new(),
        Some(text) => match serde_json::from_str::<Value>(text) {
            Ok(Value::Object(object)) => object,
            _ => return Err("is already set and is not a JSON object".into()),
        },
    };
    let list = object
        .entry(key.to_owned())
        .or_insert_with(|| Value::Array(vec![]));
    if list.is_null() {
        *list = Value::Array(vec![]);
    }
    let Value::Array(items) = list else {
        return Err(format!(
            "already has {key:?} set to something other than a list"
        ));
    };
    items.extend(entries.iter().map(|entry| {
        Value::Object(
            entry
                .iter()
                .map(|(k, v)| (k.clone(), Value::String(v.clone())))
                .collect(),
        )
    }));
    serde_json::to_string(&Value::Object(object)).map_err(|_| "could not be written as JSON".into())
}

/// What identifies one installed executable for the cache.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Stamp {
    pub path: String,
    pub len: u64,
    pub modified_secs: u64,
    pub modified_nanos: u32,
}
/// `None` when the file cannot be read (the version is then read every time).
pub fn stamp(path: &Path) -> Option<Stamp> {
    let metadata = std::fs::metadata(path).ok()?;
    let modified = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some(Stamp {
        path: path.to_str()?.to_owned(),
        len: metadata.len(),
        modified_secs: modified.as_secs(),
        modified_nanos: modified.subsec_nanos(),
    })
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct CacheFile {
    #[serde(default)]
    entries: Vec<CacheEntry>,
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct CacheEntry {
    stamp: Stamp,
    version: String,
}

/// The version lines already read, in the runtime's `tmp` folder. Any problem
/// reading or writing it only means the version is read again.
pub struct VersionCache {
    dir: PathBuf,
}
impl VersionCache {
    pub fn new(paths: &crate::config::RuntimePaths) -> Self {
        Self::at(paths.resource(crate::config::Resource::Temporary))
    }
    pub fn at(dir: PathBuf) -> Self {
        Self { dir }
    }
    fn load(&self) -> CacheFile {
        crate::files::safe_fs::Dir::open(&self.dir)
            .and_then(|dir| dir.read(CACHE_FILE, CACHE_READ_CAP))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }
    pub fn lookup(&self, stamp: &Stamp) -> Option<String> {
        self.load()
            .entries
            .into_iter()
            .find(|entry| entry.stamp == *stamp)
            .map(|entry| entry.version)
    }
    pub fn store(&self, stamp: &Stamp, version: &str) {
        let mut file = self.load();
        file.entries.retain(|entry| entry.stamp.path != stamp.path);
        file.entries.push(CacheEntry {
            stamp: stamp.clone(),
            version: version.to_owned(),
        });
        let excess = file.entries.len().saturating_sub(CACHE_ENTRIES);
        file.entries.drain(..excess);
        let Ok(bytes) = serde_json::to_vec(&file) else {
            return;
        };
        if let Ok(dir) = crate::files::safe_fs::Dir::open_or_create_private_components(&self.dir) {
            let _ = dir.replace(CACHE_FILE, &bytes, 0o600);
        }
    }
}

/// The CLI's version line: from the cache when the executable is unchanged,
/// else from `run` (the version command's output, `None` when it failed), which
/// is then cached. `None` when the version cannot be read.
pub async fn detect<F, Fut>(
    cache: Option<&VersionCache>,
    stamp: Option<Stamp>,
    run: F,
) -> Option<String>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Option<Vec<u8>>>,
{
    if let (Some(cache), Some(stamp)) = (cache, stamp.as_ref())
        && let Some(hit) = cache.lookup(stamp)
    {
        return Some(hit);
    }
    let line = version_line(&run().await?);
    if line.is_empty() {
        return None;
    }
    if let (Some(cache), Some(stamp)) = (cache, stamp.as_ref()) {
        cache.store(stamp, &line);
    }
    Some(line)
}

#[cfg(test)]
mod tests;
