use super::{SeedNotice, check_path, default_dir, env_value, invalid, links};
use crate::{
    config::{Resource, RuntimePaths, SubscriptionProfile},
    files::safe_fs::Dir,
    profile::{
        persistence::seed_codex,
        seed::{
            SeedError, SettingsFormat, SyncOptions, codex_policy, fill_toml_gaps,
            merge_toml_preferences,
        },
    },
};
use serde::Serialize;
use serde_json::value::RawValue;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Read},
    path::{Path, PathBuf},
};
use toml_edit::DocumentMut;
const LIMIT: usize = 8 * 1024 * 1024;
const CLAUDE_STATE: &[&str] = &[
    "autoMode",
    "modelSettings",
    "tui",
    "theme",
    "effortLevel",
    "skipDangerousModePermissionPrompt",
    "skipAutoPermissionPrompt",
    "skipWorkflowUsageWarning",
    "agentPushNotifEnabled",
    "voice",
    "voiceEnabled",
    "autoUpdatesChannel",
    "switchModelsOnFlag",
];
#[derive(Clone, Copy)]
enum Kind {
    Mirror,
    Directory,
    ClaudeState,
    Json,
    Toml,
    Codex,
}
struct Entry {
    source: PathBuf,
    dest: &'static str,
    kind: Kind,
}
fn entries(
    paths: &RuntimePaths,
    home: &Path,
    hub_cwd: &Path,
    environment: &[String],
    provider: &str,
) -> io::Result<Vec<Entry>> {
    // An AI CLI the person added: nothing is known about its files, so a new
    // profile starts empty and nothing of the person's settings is copied.
    if provider == "opencode" || !crate::proto::provider::BUILTIN_PROVIDER_IDS.contains(&provider) {
        return Ok(vec![]);
    }
    let base = default_dir(paths, home, hub_cwd, environment, provider)?;
    let specs: &[(&str, Kind)] = match provider {
        "claude" => &[
            ("CLAUDE.md", Kind::Mirror),
            ("settings.json", Kind::Json),
            ("commands", Kind::Directory),
            ("skills", Kind::Directory),
            ("agents", Kind::Directory),
        ],
        "codex" => &[
            ("AGENTS.md", Kind::Mirror),
            ("config.toml", Kind::Codex),
            ("prompts", Kind::Directory),
        ],
        "grok" => &[
            ("AGENTS.md", Kind::Mirror),
            ("config.toml", Kind::Toml),
            ("skills", Kind::Directory),
        ],
        _ => return Err(invalid("unsupported profile seeding")),
    };
    let mut entries = specs
        .iter()
        .map(|(dest, kind)| Entry {
            source: base.join(dest),
            dest,
            kind: *kind,
        })
        .collect::<Vec<_>>();
    if provider == "claude" {
        let explicit = env_value(environment, "CLAUDE_CONFIG_DIR")
            .unwrap_or("")
            .trim();
        let source = if !explicit.is_empty()
            && !super::clean(Path::new(explicit))
                .starts_with(paths.resource(Resource::Subscriptions))
        {
            base.join(".claude.json")
        } else {
            home.join(".claude.json")
        };
        entries.push(Entry {
            source,
            dest: ".claude.json",
            kind: Kind::ClaudeState,
        });
    }
    Ok(entries)
}
pub struct DiagnosticEntry {
    pub(super) format: Option<SettingsFormat>,
    pub(crate) trial_root: Option<PathBuf>,
    pub source: PathBuf,
    pub dest: &'static str,
    pub label: String,
    pub mirror: bool,
    pub sync_owned: Option<BTreeSet<String>>,
}
impl DiagnosticEntry {
    /// Trial reads retain a no-follow directory handle for every component.
    /// Production diagnostics retain the source vendor configuration link semantics.
    pub fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let Some(root) = &self.trial_root else {
            return read(path);
        };
        read_under_trial_root(root, path)
    }
}

fn read_under_trial_root(root: &Path, path: &Path) -> io::Result<Vec<u8>> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| invalid("diagnostic path escapes trial root"))?;
    let mut dir = Dir::open(root)?;
    let parts = relative.components().collect::<Vec<_>>();
    for part in parts.iter().take(parts.len().saturating_sub(1)) {
        let std::path::Component::Normal(name) = part else {
            return Err(invalid("invalid diagnostic path"));
        };
        dir = dir.child_dir(
            name.to_str()
                .ok_or_else(|| invalid("invalid diagnostic path"))?,
            false,
        )?;
    }
    let Some(std::path::Component::Normal(name)) = parts.last() else {
        return Err(invalid("invalid diagnostic file"));
    };
    let data = dir.read(
        name.to_str()
            .ok_or_else(|| invalid("invalid diagnostic file"))?,
        LIMIT + 1,
    )?;
    if data.len() > LIMIT {
        return Err(invalid("diagnostic file exceeds size limit"));
    }
    Ok(data)
}

fn read_checked(paths: &RuntimePaths, path: &Path) -> io::Result<Vec<u8>> {
    check_path(paths, path)?;
    if paths.is_trial() {
        read_under_trial_root(paths.root(), path)
    } else {
        read(path)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct BrowserCapability {
    pub status: String,
    pub declared: String,
    pub detail: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct SkillsCapability {
    pub status: String,
    pub linked: bool,
    pub count: usize,
    pub withheld: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct McpCapability {
    pub supported: bool,
    pub count: usize,
    pub active_count: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct SeedDriftCapability {
    pub status: String,
    pub added: Vec<String>,
    pub changed: Vec<String>,
    pub policy_missing: Vec<String>,
    pub pending_files: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ProfileCapabilities {
    pub provider: String,
    pub id: String,
    pub exists: bool,
    pub browser: BrowserCapability,
    pub skills: SkillsCapability,
    pub mcp: McpCapability,
    pub seed: SeedDriftCapability,
}

fn is_link_or_junction(path: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }
    false
}

fn count_skills_in_dir(paths: &RuntimePaths, root: &Path, remaining: usize) -> usize {
    if remaining == 0 || !root.is_dir() || check_path(paths, root).is_err() {
        return 0;
    }
    const MAX_DEPTH: usize = 4;
    const MAX_VISITED: usize = 4000;
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    let mut found = 0usize;
    let mut visited = 0usize;
    while let Some((dir, depth)) = stack.pop() {
        if found >= remaining || visited >= MAX_VISITED {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            visited += 1;
            if found >= remaining || visited >= MAX_VISITED {
                break;
            }
            let path = entry.path();
            if paths.is_trial() && check_path(paths, &path).is_err() {
                continue;
            }
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            if meta.is_file() {
                if entry
                    .file_name()
                    .to_str()
                    .is_some_and(|n| n.eq_ignore_ascii_case("SKILL.md"))
                {
                    found += 1;
                }
            } else if meta.is_dir() && depth < MAX_DEPTH {
                stack.push((path, depth + 1));
            }
        }
    }
    found
}

fn inspect_toml_mcp(data: &[u8]) -> (usize, usize, bool) {
    let Ok(text) = std::str::from_utf8(data) else {
        return (0, 0, false);
    };
    let Ok(doc) = text.parse::<DocumentMut>() else {
        return (0, 0, false);
    };
    let Some(table) = doc.get("mcp_servers").and_then(|v| v.as_table_like()) else {
        return (0, 0, false);
    };
    let mut count = 0usize;
    let mut active = 0usize;
    let mut has_node_repl = false;
    for (name, item) in table.iter() {
        count += 1;
        let enabled = item
            .as_table_like()
            .and_then(|t| t.get("enabled"))
            .and_then(|v| v.as_bool())
            != Some(false);
        if enabled {
            active += 1;
            if name == "node_repl" {
                has_node_repl = true;
            }
        }
    }
    (count, active, has_node_repl)
}

/// Read-only capability inspection for a single subscription profile.
/// Never reads vendor credential/auth files or MCP server secrets (`env`,
/// `headers`, `args`, `command`, `url`), and never writes or creates files.
pub fn profile_capabilities(
    paths: &RuntimePaths,
    home: &Path,
    hub_cwd: &Path,
    environment: &[String],
    provider: &str,
    profile: &SubscriptionProfile,
) -> io::Result<ProfileCapabilities> {
    let id = crate::config::normalize_subscription_id(&profile.id);
    let profile_path =
        crate::config::resolve_subscription_profile_dir(paths, provider, profile, Some(home))
            .map_err(|_| invalid("invalid subscription profile directory"))?;
    check_path(paths, &profile_path)?;
    let exists = profile_path.is_dir();
    let declared = match profile.browser_use {
        Some(true) => "yes",
        Some(false) => "no",
        None => "",
    }
    .to_owned();
    let withheld = profile.withholds_user_context();
    let diag_entries = diagnostic_entries(paths, home, hub_cwd, environment, provider, profile)
        .unwrap_or_default();
    let format = diag_entries.iter().find_map(|e| e.format);

    let mut browser = BrowserCapability {
        status: "na".into(),
        declared,
        detail: Vec::new(),
    };
    let mut mcp = McpCapability::default();

    if exists {
        match format {
            Some(SettingsFormat::Claude) => {
                // Only inspect boolean Chrome flags and top-level mcpServers key count.
                let state_path = diag_entries
                    .iter()
                    .find(|e| e.format.is_none() && e.dest.ends_with(".json"))
                    .map(|e| profile_path.join(e.dest));
                let mut chrome_default = false;
                let mut chrome_onboarded = false;
                let mut mcp_count = 0usize;
                if let Some(state_path) = state_path
                    && let Ok(bytes) = read_checked(paths, &state_path)
                    && let Ok(obj) =
                        serde_json::from_slice::<BTreeMap<String, Box<RawValue>>>(&bytes)
                {
                    if let Some(raw) = obj.get("claudeInChromeDefaultEnabled") {
                        chrome_default = raw.get() == "true";
                    }
                    if let Some(raw) = obj.get("hasCompletedClaudeInChromeOnboarding") {
                        chrome_onboarded = raw.get() == "true";
                    }
                    if let Some(raw) = obj.get("mcpServers")
                        && let Ok(servers) =
                            serde_json::from_str::<BTreeMap<String, Box<RawValue>>>(raw.get())
                    {
                        mcp_count = servers.len();
                    }
                }
                if chrome_default {
                    browser.detail.push("claudeInChromeDefaultEnabled".into());
                }
                if chrome_onboarded {
                    browser
                        .detail
                        .push("hasCompletedClaudeInChromeOnboarding".into());
                }
                browser.status = if chrome_default && chrome_onboarded {
                    "ready".into()
                } else if chrome_default || chrome_onboarded {
                    "partial".into()
                } else {
                    "missing".into()
                };
                mcp = McpCapability {
                    supported: true,
                    count: mcp_count,
                    active_count: mcp_count,
                };
            }
            Some(SettingsFormat::Codex) => {
                let toml_path = profile_path.join("config.toml");
                let (count, active_count, has_node_repl) = read_checked(paths, &toml_path)
                    .map(|bytes| inspect_toml_mcp(&bytes))
                    .unwrap_or((0, 0, false));
                mcp = McpCapability {
                    supported: true,
                    count,
                    active_count,
                };
                let bundled = default_dir(paths, home, hub_cwd, environment, provider)
                    .ok()
                    .map(|dir| dir.join(".tmp").join("bundled-marketplaces"))
                    .filter(|path| check_path(paths, path).is_ok());
                let info = match bundled {
                    Some(ref path) => super::codex_browser::inspect_status(path, &profile_path),
                    None => super::codex_browser::inspect_status(Path::new(""), &profile_path),
                };
                if info.installing {
                    browser.status = "installing".into();
                    browser.detail = info.missing;
                } else if info.missing.is_empty()
                    && (info.link_present || !info.installed.is_empty())
                {
                    browser.status = "ready".into();
                    browser.detail = info.installed;
                    if has_node_repl {
                        browser.detail.push("node_repl".into());
                    }
                } else if !info.installed.is_empty() || info.link_present || has_node_repl {
                    browser.status = "partial".into();
                    browser.detail = info.missing;
                } else if !info.default_marketplace {
                    browser.status = "na".into();
                } else if info.failed {
                    browser.status = "missing".into();
                    browser.detail.push("install_failed".into());
                } else {
                    browser.status = "missing".into();
                    browser.detail = info.missing;
                }
            }
            Some(SettingsFormat::Grok) => {
                let toml_path = profile_path.join("config.toml");
                let (count, active_count, _) = read_checked(paths, &toml_path)
                    .map(|bytes| inspect_toml_mcp(&bytes))
                    .unwrap_or((0, 0, false));
                mcp = McpCapability {
                    supported: true,
                    count,
                    active_count,
                };
            }
            None => {
                let candidate_a = profile_path.join("config/opencode/opencode.json");
                let candidate_b = profile_path.join("opencode.json");
                let config_file = if candidate_a.is_file() {
                    Some(candidate_a)
                } else if candidate_b.is_file() {
                    Some(candidate_b)
                } else {
                    None
                };
                if let Some(path) = config_file {
                    let mut count = 0usize;
                    let mut active_count = 0usize;
                    if let Ok(bytes) = read_checked(paths, &path)
                        && let Ok(obj) =
                            serde_json::from_slice::<BTreeMap<String, Box<RawValue>>>(&bytes)
                        && let Some(raw) = obj.get("mcp")
                        && let Ok(servers) =
                            serde_json::from_str::<BTreeMap<String, Box<RawValue>>>(raw.get())
                    {
                        for entry in servers.values() {
                            count += 1;
                            let enabled = serde_json::from_str::<BTreeMap<String, Box<RawValue>>>(
                                entry.get(),
                            )
                            .ok()
                            .and_then(|fields| fields.get("enabled").map(|v| v.get() != "false"))
                            .unwrap_or(true);
                            if enabled {
                                active_count += 1;
                            }
                        }
                    }
                    mcp = McpCapability {
                        supported: true,
                        count,
                        active_count,
                    };
                } else if profile_path.join("config/opencode").is_dir() {
                    mcp = McpCapability {
                        supported: true,
                        count: 0,
                        active_count: 0,
                    };
                }
            }
        }
    }

    let skills = if !exists {
        SkillsCapability {
            status: "na".into(),
            linked: false,
            count: 0,
            withheld,
        }
    } else {
        let primary_dirs = [
            profile_path.join("skills"),
            profile_path.join("config/opencode/skills"),
        ];
        let linked = primary_dirs.iter().any(|dir| is_link_or_junction(dir));
        let mut count = 0usize;
        const CAP: usize = 500;
        for dir in primary_dirs
            .iter()
            .chain(std::iter::once(&profile_path.join("plugins/cache")))
        {
            if count >= CAP {
                break;
            }
            count += count_skills_in_dir(paths, dir, CAP - count);
        }
        let status = if withheld {
            "withheld"
        } else if count > 0 || linked {
            "ready"
        } else {
            "empty"
        }
        .to_owned();
        SkillsCapability {
            status,
            linked,
            count,
            withheld,
        }
    };

    let seed = if diag_entries.is_empty() {
        SeedDriftCapability {
            status: "na".into(),
            ..Default::default()
        }
    } else {
        let dest_dir = exists.then(|| Dir::open(&profile_path).ok()).flatten();
        let mut policy_missing = policy(
            paths,
            home,
            hub_cwd,
            environment,
            provider,
            dest_dir.as_ref(),
            profile,
            false,
        )
        .unwrap_or_default();
        let mut added = Vec::new();
        let mut changed = Vec::new();
        let mut pending_files = Vec::new();
        let mut had_error = false;
        for entry in &diag_entries {
            if std::fs::symlink_metadata(&entry.source).is_err() {
                continue;
            }
            let dest = profile_path.join(entry.dest);
            if std::fs::symlink_metadata(&dest).is_err() {
                pending_files.push(entry.dest.to_owned());
                continue;
            }
            if entry.sync_owned.is_some() {
                match sync_drift(entry, &dest) {
                    Ok((a, c)) => {
                        added.extend(a);
                        changed.extend(c);
                    }
                    Err(error)
                        if error.get_ref().and_then(|e| e.downcast_ref::<SeedError>())
                            == Some(&SeedError::LocalPolicyRequired) => {}
                    Err(_) => had_error = true,
                }
            }
        }
        added.sort();
        added.dedup();
        changed.sort();
        changed.dedup();
        policy_missing.sort();
        policy_missing.dedup();
        pending_files.sort();
        pending_files.dedup();
        let status = if !policy_missing.is_empty() {
            "policy_missing"
        } else if had_error {
            "error"
        } else if !added.is_empty() || !changed.is_empty() {
            "drifted"
        } else if !pending_files.is_empty() {
            "pending"
        } else {
            "clean"
        }
        .to_owned();
        SeedDriftCapability {
            status,
            added,
            changed,
            policy_missing,
            pending_files,
        }
    };

    Ok(ProfileCapabilities {
        provider: provider.to_owned(),
        id,
        exists,
        browser,
        skills,
        mcp,
        seed,
    })
}
pub fn diagnostic_entries(
    paths: &RuntimePaths,
    home: &Path,
    cwd: &Path,
    environment: &[String],
    provider: &str,
    profile: &SubscriptionProfile,
) -> io::Result<Vec<DiagnosticEntry>> {
    entries(paths, home, cwd, environment, provider)?
        .into_iter()
        .map(|entry| {
            check_path(paths, &entry.source)?;
            let label = match (provider, entry.dest) {
                (_, "CLAUDE.md") => "共通ルール（CLAUDE.md）",
                (_, "AGENTS.md") => "共通ルール（AGENTS.md）",
                (_, "settings.json") => "ユーザー設定（settings.json・起動時に既定と同期）",
                ("codex", "config.toml") => {
                    "設定（config.toml・起動時に既定と同期。信頼済みフォルダ等は profile が持つ）"
                }
                ("grok", "config.toml") => {
                    "設定（config.toml・起動時に既定と同期。画面の切替は profile が持つ）"
                }
                (_, "commands") => "スラッシュコマンド（commands/）",
                (_, "skills") => "スキル（skills/）",
                (_, "agents") => "サブエージェント（agents/）",
                (_, "prompts") => "カスタム スラッシュコマンド（prompts/）",
                (_, ".claude.json") => "ブラウザ操作の既定（.claude.json の名指しキーのみ）",
                _ => entry.dest,
            };
            let sync_owned = if profile.settings_sync == Some(false) {
                None
            } else {
                match entry.kind {
                    Kind::Json => Some(owned(profile, CLAUDE_STATE)),
                    Kind::Toml => Some(owned(profile, &["cli", "ui"])),
                    Kind::Codex => Some(owned(profile, crate::profile::seed::CODEX_STATE_KEYS)),
                    _ => None,
                }
            };
            Ok(DiagnosticEntry {
                format: match entry.kind {
                    Kind::Codex => Some(SettingsFormat::Codex),
                    Kind::Toml => Some(SettingsFormat::Grok),
                    Kind::Json => Some(SettingsFormat::Claude),
                    _ => None,
                },
                trial_root: paths.is_trial().then(|| paths.root().to_path_buf()),
                source: entry.source,
                dest: entry.dest,
                label: label.into(),
                mirror: matches!(entry.kind, Kind::Mirror),
                sync_owned,
            })
        })
        .collect()
}
pub fn sync_drift(
    entry: &DiagnosticEntry,
    destination: &Path,
) -> io::Result<(Vec<String>, Vec<String>)> {
    let Some(owned) = &entry.sync_owned else {
        return Ok((vec![], vec![]));
    };
    let defaults = entry.read(&entry.source)?;
    let current = entry.read(destination)?;
    let (mut added, mut changed) = (vec![], vec![]);
    if entry.dest.ends_with(".toml") {
        let parse = |data: &[u8]| {
            std::str::from_utf8(data)
                .ok()
                .and_then(|v| v.parse::<DocumentMut>().ok())
                .ok_or_else(|| invalid("settings is not a TOML document"))
        };
        let Some(format) = entry.format else {
            return Ok((added, changed));
        };
        let source = parse(&defaults)?;
        let defaults = format.toml_defaults(&source);
        let current = parse(&current)?;
        format
            .check_toml_policy(&source, &current, &defaults, |key| owned.contains(key))
            .map_err(io::Error::other)?;
        for (key, value) in defaults.iter() {
            if owned.contains(key) {
                continue;
            }
            match current.get(key) {
                None => added.push(key.into()),
                Some(old) if !crate::profile::seed::same_preference(key, old, value) => {
                    changed.push(key.into())
                }
                _ => {}
            }
        }
    } else {
        let parse = |data: &[u8]| {
            serde_json::from_slice::<Option<BTreeMap<String, Box<RawValue>>>>(data)
                .map(|v| v.unwrap_or_default())
                .map_err(|_| invalid("settings is not a JSON object"))
        };
        let current = parse(&current)?;
        let defaults = claude_defaults(&defaults, &current, |key| owned.contains(key))?;
        for (key, value) in defaults {
            match current.get(&key) {
                None => added.push(key),
                Some(old)
                    if serde_json::from_str::<serde_json::Value>(old.get())
                        .ok()
                        .as_ref()
                        != Some(&value) =>
                {
                    changed.push(key)
                }
                _ => {}
            }
        }
    }
    added.sort();
    changed.sort();
    Ok((added, changed))
}
fn json_names(prefix: String, value: &serde_json::Value, out: &mut Vec<String>) {
    match value.as_object().filter(|fields| !fields.is_empty()) {
        Some(fields) => {
            for (key, child) in fields {
                json_names(format!("{prefix}.{key}"), child, out);
            }
        }
        None => out.push(prefix),
    }
}
fn merge_required(current: &mut serde_json::Value, required: &serde_json::Value) {
    match (current.as_object_mut(), required.as_object()) {
        // Extra profile-local members stay; required ones take the default's value.
        (Some(current), Some(required)) => {
            for (key, value) in required {
                current.insert(key.clone(), value.clone());
            }
        }
        _ => *current = required.clone(),
    }
}
/// Compares the profile's settings file with the default one and returns the
/// names of the required settings it lacks. With `write`, copies exactly those
/// settings: only a person who has seen the names asks for that.
#[allow(clippy::too_many_arguments)]
pub(super) fn policy(
    paths: &RuntimePaths,
    home: &Path,
    hub_cwd: &Path,
    environment: &[String],
    provider: &str,
    destination: Option<&Dir>,
    profile: &SubscriptionProfile,
    write: bool,
) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in entries(paths, home, hub_cwd, environment, provider)? {
        if !matches!(entry.kind, Kind::Json | Kind::Toml | Kind::Codex) {
            continue;
        }
        check_path(paths, &entry.source)?;
        match std::fs::symlink_metadata(&entry.source) {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        }
        let source = read(&entry.source)?;
        let existing = match destination.map(|dir| dir.read(entry.dest, LIMIT + 1)) {
            Some(Ok(data)) if data.len() > LIMIT => {
                return Err(invalid("profile settings exceeds size limit"));
            }
            Some(Ok(data)) => Some(data),
            Some(Err(error)) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => None,
        };
        let sync = profile.settings_sync != Some(false);
        let data = match entry.kind {
            Kind::Json => {
                type Object = BTreeMap<String, Box<RawValue>>;
                let mut current = match &existing {
                    Some(data) => serde_json::from_slice::<Option<Object>>(data)
                        .map_err(|_| invalid("profile settings is not a JSON object"))?
                        .unwrap_or_default(),
                    None => Object::new(),
                };
                let owned = owned(profile, CLAUDE_STATE);
                let (defaults, gaps) = claude_policy(&source, &current, |key| {
                    existing.is_some() && (!sync || owned.contains(key))
                })?;
                for (key, value) in &gaps {
                    json_names(key.clone(), value, &mut names);
                }
                if !write || gaps.is_empty() {
                    continue;
                }
                let encode = |value: &serde_json::Value| {
                    serde_json::value::to_raw_value(value)
                        .map_err(|_| invalid("cannot encode profile setting"))
                };
                if existing.is_none() {
                    for (key, value) in &defaults {
                        current.insert(key.clone(), encode(value)?);
                    }
                }
                for (key, required) in &gaps {
                    let mut value = current
                        .get(key)
                        .and_then(|raw| serde_json::from_str(raw.get()).ok())
                        .unwrap_or(serde_json::Value::Null);
                    merge_required(&mut value, required);
                    current.insert(key.clone(), encode(&value)?);
                }
                let mut bytes = serde_json::to_vec_pretty(&current)
                    .map_err(|_| invalid("cannot encode profile settings"))?;
                bytes.push(b'\n');
                bytes
            }
            Kind::Codex | Kind::Toml => {
                let source = std::str::from_utf8(&source)
                    .map_err(|_| invalid("default settings is not UTF-8"))?;
                let current = existing
                    .as_deref()
                    .map(std::str::from_utf8)
                    .transpose()
                    .map_err(|_| invalid("profile settings is not UTF-8"))?;
                let (gaps, mut document) = if matches!(entry.kind, Kind::Codex) {
                    let options = SyncOptions {
                        enabled: sync,
                        profile_owned_keys: profile.profile_owned_keys.clone(),
                        default_wins_keys: profile.default_wins_keys.clone(),
                    };
                    codex_policy(source, current, &options).map_err(io::Error::other)?
                } else {
                    let parse = |data: &str| {
                        data.parse::<DocumentMut>()
                            .map_err(|_| invalid("settings is not a TOML document"))
                    };
                    let source = parse(source)?;
                    let defaults = SettingsFormat::Grok.toml_defaults(&source);
                    let document = parse(current.unwrap_or(""))?;
                    let owned = owned(profile, &["cli", "ui"]);
                    let gaps = SettingsFormat::Grok.toml_policy_gaps(
                        &source,
                        &document,
                        &defaults,
                        |key| current.is_some() && (!sync || owned.contains(key)),
                    );
                    let base = if current.is_some() {
                        document
                    } else {
                        defaults
                    };
                    (gaps, base)
                };
                names.extend(gaps.iter().flat_map(|gap| gap.names()));
                if !write || gaps.is_empty() {
                    continue;
                }
                fill_toml_gaps(&mut document, &gaps);
                document.to_string().into_bytes()
            }
            _ => continue,
        };
        let Some(destination) = destination else {
            return Err(invalid("profile directory is missing"));
        };
        if existing.is_some() {
            destination.replace(entry.dest, &data, 0o600)?;
        } else {
            destination.create_new(entry.dest, &data, 0o600)?;
        }
    }
    names.sort();
    names.dedup();
    Ok(names)
}

// Both callers hand over the launcher's fields one by one; a parameter struct
// would only rename them.
#[allow(clippy::too_many_arguments)]
pub(super) fn run(
    paths: &RuntimePaths,
    home: &Path,
    hub_cwd: &Path,
    environment: &[String],
    provider: &str,
    destination: &Dir,
    profile: &SubscriptionProfile,
    codex_plugin_installer: &std::sync::Arc<super::codex_browser::Installer>,
    login: bool,
) -> io::Result<SeedNotice> {
    let mut notice = SeedNotice::default();
    for entry in entries(paths, home, hub_cwd, environment, provider)? {
        check_path(paths, &entry.source)?;
        match std::fs::symlink_metadata(&entry.source) {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        }
        let exists = destination.metadata(entry.dest).is_ok()
            || std::fs::symlink_metadata(destination.path().join(entry.dest)).is_ok();
        if exists && !matches!(entry.kind, Kind::Json | Kind::Toml | Kind::Codex) {
            continue;
        }
        let result = apply(&entry, destination, profile, exists);
        match result {
            Ok(None) => {}
            // A login runs only the vendor's login command, no tools, so a
            // missing safety setting must not stop it. Nothing is written.
            Err(error)
                if login
                    && error.get_ref().and_then(|e| e.downcast_ref::<SeedError>())
                        == Some(&SeedError::LocalPolicyRequired) =>
            {
                notice.failed.push(entry.dest.into());
            }
            Ok(Some((degraded, changed))) => {
                if exists {
                    notice.synced.extend(changed);
                } else {
                    notice.applied.push(entry.dest.into());
                    if degraded {
                        notice.degraded.push(entry.dest.into());
                    }
                }
            }
            // A missing implementation is different from Go's ordinary per-file
            // seed I/O failure. Do not pretend an unsupported seed succeeded.
            Err(error)
                if error.kind() == io::ErrorKind::Unsupported
                    || matches!(entry.kind, Kind::Json | Kind::Codex | Kind::Toml) =>
            {
                return Err(error);
            }
            Err(_) => notice.failed.push(entry.dest.into()),
        }
    }
    if provider == "codex" {
        #[cfg(windows)]
        super::codex_browser_runtime::repair_profile(destination, &mut notice);
        // Codex Desktop's browser plugins live only in the default home.
        let bundled = default_dir(paths, home, hub_cwd, environment, provider)?
            .join(".tmp")
            .join("bundled-marketplaces");
        if check_path(paths, &bundled).is_ok() {
            super::codex_browser::ensure(
                &bundled,
                destination.path(),
                environment,
                hub_cwd,
                codex_plugin_installer,
                &mut notice,
            );
        }
    }
    Ok(notice)
}
fn read(path: &Path) -> io::Result<Vec<u8>> {
    let file = std::fs::File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(invalid("seed source is not a regular file"));
    }
    let mut data = vec![];
    file.take((LIMIT + 1) as u64).read_to_end(&mut data)?;
    if data.len() > LIMIT {
        return Err(invalid("seed source exceeds size limit"));
    }
    Ok(data)
}
fn owned(profile: &SubscriptionProfile, defaults: &[&str]) -> BTreeSet<String> {
    let wins: BTreeSet<_> = profile.default_wins_keys.iter().map(|s| s.trim()).collect();
    defaults
        .iter()
        .copied()
        .chain(profile.profile_owned_keys.iter().map(String::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty() && !wins.contains(s))
        .map(str::to_owned)
        .collect()
}
fn apply(
    entry: &Entry,
    destination: &Dir,
    profile: &SubscriptionProfile,
    exists: bool,
) -> io::Result<Option<(bool, Vec<String>)>> {
    let target = destination.path().join(entry.dest);
    match entry.kind {
        Kind::Directory => {
            links::directory(&entry.source, &target)?;
        }
        Kind::Mirror => {
            if std::fs::symlink_metadata(&entry.source)?
                .file_type()
                .is_symlink()
            {
                match entry
                    .source
                    .canonicalize()
                    .and_then(|source| links::file(&source, &target))
                {
                    Ok(()) => return Ok(Some((false, vec![]))),
                    Err(_) => {
                        destination.create_new(entry.dest, &read(&entry.source)?, 0o600)?;
                        return Ok(Some((true, vec![])));
                    }
                }
            }
            destination.create_new(entry.dest, &read(&entry.source)?, 0o600)?;
        }
        Kind::Codex => {
            let options = SyncOptions {
                enabled: profile.settings_sync.unwrap_or(true),
                profile_owned_keys: profile.profile_owned_keys.clone(),
                default_wins_keys: profile.default_wins_keys.clone(),
            };
            let result = seed_codex(&entry.source, destination, &options)?;
            return Ok(Some((false, result.changed_keys)));
        }
        Kind::ClaudeState => {
            let data = read(&entry.source)?;
            let Ok(mut root) = serde_json::from_slice::<BTreeMap<String, Box<RawValue>>>(&data)
            else {
                return Ok(None);
            };
            root.retain(|key, value| {
                matches!(
                    key.as_str(),
                    "claudeInChromeDefaultEnabled" | "hasCompletedClaudeInChromeOnboarding"
                ) && matches!(value.get(), "true" | "false")
            });
            if root.is_empty() {
                return Ok(None);
            }
            let mut bytes = serde_json::to_vec_pretty(&root)
                .map_err(|_| invalid("cannot encode named seed settings"))?;
            bytes.push(b'\n');
            destination.create_new(entry.dest, &bytes, 0o600)?;
        }
        Kind::Json | Kind::Toml => {
            let source = read(&entry.source)?;
            let existing = if exists {
                destination.read(entry.dest, LIMIT + 1)?
            } else if matches!(entry.kind, Kind::Json) {
                b"{}".to_vec()
            } else {
                vec![]
            };
            if existing.len() > LIMIT {
                return Err(invalid("profile settings exceeds size limit"));
            }
            let profile_owned = if !exists {
                BTreeSet::new()
            } else if matches!(entry.kind, Kind::Json) {
                owned(profile, CLAUDE_STATE)
            } else {
                owned(profile, &["cli", "ui"])
            };
            let (data, changed) = if matches!(entry.kind, Kind::Json) {
                merge_json(
                    &source,
                    &existing,
                    &profile_owned,
                    !exists || profile.settings_sync != Some(false),
                )?
            } else {
                merge_toml(
                    &source,
                    &existing,
                    &profile_owned,
                    !exists || profile.settings_sync != Some(false),
                )?
            };
            if !exists {
                destination.create_new(entry.dest, &data, 0o600)?;
            } else if !changed.is_empty() {
                destination.replace(entry.dest, &data, 0o600)?;
            }
            return Ok(Some((false, changed)));
        }
    }
    Ok(Some((false, vec![])))
}
fn claude_defaults(
    data: &[u8],
    existing: &BTreeMap<String, Box<RawValue>>,
    keep_local: impl Fn(&str) -> bool,
) -> io::Result<BTreeMap<String, serde_json::Value>> {
    let (defaults, gaps) = claude_policy(data, existing, keep_local)?;
    if gaps.is_empty() {
        Ok(defaults)
    } else {
        Err(io::Error::other(SeedError::LocalPolicyRequired))
    }
}
type JsonSettings = BTreeMap<String, serde_json::Value>;
/// The portable preferences, and every required setting the profile lacks.
fn claude_policy(
    data: &[u8],
    existing: &BTreeMap<String, Box<RawValue>>,
    keep_local: impl Fn(&str) -> bool,
) -> io::Result<(JsonSettings, JsonSettings)> {
    let mut gaps = BTreeMap::new();
    let input = serde_json::from_slice::<Option<BTreeMap<String, Box<RawValue>>>>(data)
        .map_err(|_| invalid("default settings is not a JSON object"))?
        .unwrap_or_default();
    let required_local = || io::Error::other(SeedError::LocalPolicyRequired);
    let mut defaults = BTreeMap::new();
    for (key, raw) in input {
        use serde_json::Value;
        let value = || serde_json::from_str::<Value>(raw.get()).map_err(|_| required_local());
        if matches!(raw.get().as_bytes().first(), Some(b'"' | b't' | b'f')) {
            let value = value()?;
            if value
                .as_str()
                .is_some_and(|s| SettingsFormat::Claude.permits_string(&key, s))
                || value.is_boolean() && SettingsFormat::Claude.permits_bool(&key)
            {
                defaults.insert(key, value);
                continue;
            }
        }
        let mut required = match key.as_str() {
            "permissions"
            | "hooks"
            | "sandbox"
            | "allowedMcpServers"
            | "deniedMcpServers"
            | "blockedMarketplaces"
            | "strictKnownMarketplaces"
            | "allowManagedHooksOnly"
            | "allowManagedPermissionRulesOnly"
            | "allowManagedMcpServersOnly"
            | "disableAllHooks"
            | "disableBypassPermissionsMode"
            | "disableAutoMode" => value()?,
            _ => continue,
        };
        let mut portable = false;
        match key.as_str() {
            "permissions" => {
                let rules = required.as_object_mut().ok_or_else(required_local)?;
                // Omitting a grant cannot broaden the new profile's permissions.
                rules.remove("allow");
                rules.remove("additionalDirectories");
                if rules.is_empty() {
                    continue;
                }
                portable = rules.iter().all(|(k, v)| match k.as_str() {
                    "disableBypassPermissionsMode" | "disableAutoMode" => {
                        v.as_str() == Some("disable")
                    }
                    "defaultMode" => matches!(
                        v.as_str(),
                        Some("default" | "plan" | "acceptEdits" | "dontAsk" | "auto")
                    ),
                    "blockWritesOutsideWorkingDirectories" => v.is_boolean(),
                    "ask" | "deny" => v.as_array().is_some_and(|a| {
                        a.iter().all(|v| {
                            matches!(
                                v.as_str(),
                                Some(
                                    "Read"
                                        | "Write"
                                        | "Edit"
                                        | "Bash"
                                        | "WebFetch"
                                        | "WebSearch"
                                        | "Glob"
                                        | "Grep"
                                        | "NotebookEdit"
                                        | "Agent"
                                        | "Task"
                                        | "Skill"
                                )
                            )
                        })
                    }),
                    _ => false,
                });
            }
            "sandbox" => {
                portable = required.as_object().is_some_and(|fields| {
                    fields.iter().all(|(k, v)| {
                        matches!(
                            k.as_str(),
                            "enabled"
                                | "autoAllowBashIfSandboxed"
                                | "allowUnsandboxedCommands"
                                | "failIfUnavailable"
                        ) && v.is_boolean()
                    })
                });
            }
            "hooks" => {
                let hooks = required.as_object_mut().ok_or_else(required_local)?;
                hooks.retain(|event, _| {
                    matches!(
                        event.as_str(),
                        "PreToolUse" | "PermissionRequest" | "UserPromptSubmit"
                    )
                });
                if hooks.is_empty() {
                    continue;
                }
            }
            _ => {}
        }
        if let Some(local) = existing.get(&key) {
            let local: Value = serde_json::from_str(local.get()).map_err(|_| required_local())?;
            let matches = match key.as_str() {
                // Allow additional profile-local controls; every required member
                // must still match before permitting a launch.
                "permissions" | "hooks" => required
                    .as_object()
                    .is_some_and(|fields| fields.iter().all(|(k, v)| local.get(k) == Some(v))),
                _ => local == required,
            };
            if !matches {
                gaps.insert(key, required);
            }
        } else if portable {
            defaults.insert(key, required);
        } else {
            gaps.insert(key, required);
        }
    }
    for (key, value) in &defaults {
        if keep_local(key)
            && matches!(
                key.as_str(),
                "permissions"
                    | "sandbox"
                    | "disableBypassPermissionsMode"
                    | "disableAutoMode"
                    | "allowManagedHooksOnly"
                    | "allowManagedPermissionRulesOnly"
                    | "allowManagedMcpServersOnly"
                    | "disableAllHooks"
            )
            && !existing.get(key).is_some_and(|raw| {
                serde_json::from_str::<serde_json::Value>(raw.get())
                    .ok()
                    .as_ref()
                    == Some(value)
            })
        {
            gaps.insert(key.clone(), value.clone());
        }
    }
    defaults.retain(|key, _| !keep_local(key));
    Ok((defaults, gaps))
}
fn merge_json(
    defaults: &[u8],
    existing: &[u8],
    owned: &BTreeSet<String>,
    sync: bool,
) -> io::Result<(Vec<u8>, Vec<String>)> {
    type Object = BTreeMap<String, Box<RawValue>>;
    let mut profile = serde_json::from_slice::<Option<Object>>(existing)
        .map_err(|_| invalid("profile settings is not a JSON object"))?
        .unwrap_or_default();
    let defaults = claude_defaults(defaults, &profile, |key| !sync || owned.contains(key))?;
    let mut changed = vec![];
    for (key, value) in defaults {
        // Compare parsed values, while retaining each raw value for writes.
        let same = profile.get(&key).is_some_and(|old| {
            serde_json::from_str::<serde_json::Value>(old.get())
                .ok()
                .as_ref()
                == Some(&value)
        });
        if !same {
            profile.insert(
                key.clone(),
                serde_json::value::to_raw_value(&value)
                    .map_err(|_| invalid("cannot encode profile setting"))?,
            );
            changed.push(key);
        }
    }
    let mut bytes = serde_json::to_vec_pretty(&profile)
        .map_err(|_| invalid("cannot encode profile settings"))?;
    bytes.push(b'\n');
    Ok((bytes, changed))
}
fn merge_toml(
    defaults: &[u8],
    existing: &[u8],
    owned: &BTreeSet<String>,
    sync: bool,
) -> io::Result<(Vec<u8>, Vec<String>)> {
    let parse = |data: &[u8]| {
        std::str::from_utf8(data)
            .ok()
            .and_then(|s| s.parse::<DocumentMut>().ok())
            .ok_or_else(|| invalid("settings is not a TOML document"))
    };
    let source = parse(defaults)?;
    let defaults = SettingsFormat::Grok.toml_defaults(&source);
    let mut profile = parse(existing)?;
    SettingsFormat::Grok
        .check_toml_policy(&source, &profile, &defaults, |k| !sync || owned.contains(k))
        .map_err(io::Error::other)?;
    let changed = if sync {
        merge_toml_preferences(&defaults, &mut profile, owned)
    } else {
        Vec::new()
    };
    Ok((profile.to_string().into_bytes(), changed))
}
