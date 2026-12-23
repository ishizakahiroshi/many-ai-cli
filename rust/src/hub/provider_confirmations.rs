//! Adding or removing an AI CLI that a caller holding only the Hub token asks
//! for (the `many-ai-cli provider add` / `remove` commands, or an AI in a
//! session that read the token) is not applied. The Hub keeps the request as a
//! pending confirmation and tells the open dashboards; the person sees what
//! would run (the id, the command, every argument, candidate executable and
//! environment variable the definition carries, with the ones that approve tool
//! calls on their own marked as dangerous) and approves or denies it. The
//! approval counts only when it carries the dashboard's proof
//! (`VerifiedUiOrigin`); the stored request is then applied exactly as it was
//! asked. A denial, or no answer within [`LIFETIME`], applies nothing.
//!
//! This is its own small store rather than the child-spawn confirmation path
//! (`terminal/session/confirmations.rs`): that one is bound to a parent
//! session, an admission reservation and a resolved child request, none of
//! which a registry change has. The ids here are random and never reused.
//!
//! Routes (under the provider prefix; `confirmations` cannot be created as a
//! provider id):
//! `GET /api/providers/confirmations` (the pending ones, for the dashboard),
//! `GET /api/providers/confirmations/<id>` (the CLI polls the state),
//! `POST /api/providers/confirmations/<id>/approve` and `/deny` (the
//! dashboard's proof is required). A provider that already has the id
//! `confirmations` keeps its edit and delete (`PATCH`, `DELETE` on the exact
//! path); only its read-only views are shadowed by these routes.
//!
//! The dialog is built from the whole definition, not from a list of fields
//! somebody remembered: [`COVERED`] names every field that can carry a command,
//! an argument or an environment variable, and [`INERT`] every other text
//! field. A definition with a text field in neither list is refused (422, the
//! field is named) instead of being shown incompletely, and a test walks the
//! schema so that a new field cannot be added without being classified.
use super::{
    http::{Request, Response, decode_json},
    provider_routes,
};
use crate::{
    config::RuntimePaths,
    profile::{
        declared::AUTO_APPROVE_ARGS,
        registry::default_adapters,
        store::{ProviderRegistryStore, StoreError, is_builtin, validate_user_id},
        validation::validate_definition,
    },
    proto::{core::VerifiedUiOrigin, provider::Definition},
};
use serde_json::{Value, json};
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

/// How long a request waits for the person. The CLI waits a little longer than
/// this, so it hears "expired" rather than giving up first.
pub const LIFETIME: Duration = Duration::from_secs(120);
/// The most requests that may wait at once. A caller holding only the token
/// cannot queue more (an identical request is the same entry, not a new one).
pub const MAX_PENDING: usize = 8;
/// Answered entries stay readable for the CLI that is polling for them.
const KEEP_ANSWERED: usize = 16;
const PREFIX: &str = "/api/providers/confirmations";

enum State {
    Pending,
    /// Approved and being applied. It still reads as pending to the CLI that
    /// polls, is never pruned, and never expires, until the change is finished.
    Applying,
    /// Applied: the status and body the registry answered.
    Applied(u16, Vec<u8>),
    Denied,
    Expired,
}
struct Entry {
    id: String,
    request: Request,
    summary: Value,
    created: Instant,
    state: State,
}
/// Why a request could not be queued.
#[derive(Debug, PartialEq, Eq)]
enum Refused {
    Full,
    /// No random id could be made (the system's random source failed).
    NoRandom,
}
pub struct ProviderConfirmations {
    entries: Mutex<Vec<Entry>>,
    lifetime: Duration,
    random: fn() -> Option<String>,
}
impl Default for ProviderConfirmations {
    fn default() -> Self {
        Self::new(LIFETIME)
    }
}
/// What a request ended in, beyond its own answer: the request that was
/// applied after an approval (so the router can announce the change), or the id
/// of a confirmation that just started waiting (so it can tell the screens).
/// `pending` is set only for a new entry, never for a repeat of one that is
/// already waiting: the screens were told once.
pub struct Outcome {
    pub response: Response,
    pub applied: Option<(Request, Response)>,
    pub pending: Option<String>,
}
impl Outcome {
    fn plain(response: Response) -> Self {
        Self {
            response,
            applied: None,
            pending: None,
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}
fn system_random_id() -> Option<String> {
    let mut bytes = [0u8; 12];
    getrandom::fill(&mut bytes).ok()?;
    Some(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

impl ProviderConfirmations {
    pub fn new(lifetime: Duration) -> Self {
        Self {
            entries: Mutex::new(vec![]),
            lifetime,
            random: system_random_id,
        }
    }
    #[cfg(test)]
    fn with_random(mut self, random: fn() -> Option<String>) -> Self {
        self.random = random;
        self
    }
    fn expire(&self, entries: &mut Vec<Entry>) {
        for entry in entries.iter_mut() {
            if matches!(entry.state, State::Pending) && entry.created.elapsed() >= self.lifetime {
                entry.state = State::Expired;
            }
        }
        // Answered entries are kept only for the CLI polling for them. One
        // being applied is never dropped.
        let answered = entries
            .iter()
            .filter(|e| !matches!(e.state, State::Pending | State::Applying))
            .count();
        let mut drop_more = answered.saturating_sub(KEEP_ANSWERED);
        entries.retain(|e| {
            if drop_more > 0 && !matches!(e.state, State::Pending | State::Applying) {
                drop_more -= 1;
                false
            } else {
                true
            }
        });
    }
    /// A request that waits for the person: its id, and whether it is a new
    /// entry (`false` for a repeat of one that is already waiting).
    fn submit(&self, request: &Request, summary: Value) -> Result<(String, bool), Refused> {
        let mut entries = lock(&self.entries);
        self.expire(&mut entries);
        // The same request asked again (a CLI retried) is the same entry.
        if let Some(same) = entries.iter().find(|e| {
            matches!(e.state, State::Pending)
                && e.request.method == request.method
                && e.request.path == request.path
                && e.request.query == request.query
                && e.request.body == request.body
        }) {
            return Ok((same.id.clone(), false));
        }
        let pending = entries
            .iter()
            .filter(|e| matches!(e.state, State::Pending))
            .count();
        if pending >= MAX_PENDING {
            return Err(Refused::Full);
        }
        let id = (self.random)().ok_or(Refused::NoRandom)?;
        entries.push(Entry {
            id: id.clone(),
            request: request.clone(),
            summary,
            created: Instant::now(),
            state: State::Pending,
        });
        Ok((id, true))
    }
    fn view(&self, entry: &Entry) -> Value {
        let left = self
            .lifetime
            .saturating_sub(entry.created.elapsed())
            .as_secs();
        match &entry.state {
            // While it is being applied the CLI is told it is still waiting.
            State::Pending | State::Applying => json!({
                "ok": true, "state": "pending", "id": entry.id,
                "summary": entry.summary, "expires_in_seconds": left,
            }),
            State::Applied(status, body) => json!({
                "ok": true, "state": "applied", "id": entry.id, "summary": entry.summary,
                "status": status,
                "result": serde_json::from_slice::<Value>(body).unwrap_or(Value::Null),
            }),
            State::Denied => json!({
                "ok": true, "state": "denied", "id": entry.id, "summary": entry.summary,
            }),
            State::Expired => json!({
                "ok": true, "state": "expired", "id": entry.id, "summary": entry.summary,
            }),
        }
    }
    fn pending_views(&self) -> Vec<Value> {
        let mut entries = lock(&self.entries);
        self.expire(&mut entries);
        entries
            .iter()
            .filter(|e| matches!(e.state, State::Pending))
            .map(|e| self.view(e))
            .collect()
    }
    fn state_view(&self, id: &str) -> Option<Value> {
        let mut entries = lock(&self.entries);
        self.expire(&mut entries);
        entries.iter().find(|e| e.id == id).map(|e| self.view(e))
    }
    /// The request to answer, taken out of the waiting ones so that it can be
    /// answered only once. `None` when it is not waiting any more. It stays
    /// `Applying` until `finish`.
    fn take_pending(&self, id: &str) -> Option<Request> {
        let mut entries = lock(&self.entries);
        self.expire(&mut entries);
        let entry = entries
            .iter_mut()
            .find(|e| e.id == id && matches!(e.state, State::Pending))?;
        entry.state = State::Applying;
        Some(entry.request.clone())
    }
    fn finish(&self, id: &str, state: State) {
        if let Some(entry) = lock(&self.entries).iter_mut().find(|e| e.id == id) {
            entry.state = state;
        }
    }
}

/// Whether the request is one this module answers.
pub fn is_confirmation_route(path: &str) -> bool {
    path == PREFIX || path.starts_with("/api/providers/confirmations/")
}
/// The methods the confirmation routes take, for the router's method guard.
/// The exact path also takes `PATCH` and `DELETE`: they belong to a provider
/// that already has the id `confirmations`.
pub fn methods(path: &str) -> &'static [&'static str] {
    if path.ends_with("/approve") || path.ends_with("/deny") {
        &["POST"]
    } else if path == PREFIX {
        &["GET", "PATCH", "DELETE"]
    } else {
        &["GET"]
    }
}

// ---- What the dialog shows -------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Group {
    /// A program the Hub or a wrapper would run.
    Command,
    /// An argument of such a program.
    Args,
    /// An environment variable name, or `NAME=value`.
    Env,
}
/// Every field that can carry a command, an argument or an environment
/// variable, by path (`[]` an array element, `*` any key of a map). All of them
/// are shown, and the arguments are checked for danger.
const COVERED: &[(&str, Group)] = &[
    ("launch.executable", Group::Command),
    ("launch.executable_candidates[]", Group::Command),
    ("launch.args[]", Group::Args),
    ("launch.model_args[]", Group::Args),
    ("launch.effort_args[]", Group::Args),
    ("launch.permission_args.*[]", Group::Args),
    ("launch.allowed_env[]", Group::Env),
    ("launch.config_dir_env", Group::Env),
    ("launch.headless.args[]", Group::Args),
    ("launch.resume_args[]", Group::Args),
    ("models.list.args[]", Group::Args),
    ("models.list.refresh_args[]", Group::Args),
    ("update.executable", Group::Command),
    ("update.args[]", Group::Args),
    ("update.version_args[]", Group::Args),
    ("permissions.modes.*[]", Group::Args),
    ("permissions.allowed_tools_args[]", Group::Args),
    ("login.args[]", Group::Args),
    ("version_variants[].launch.model_args[]", Group::Args),
    ("version_variants[].launch.effort_args[]", Group::Args),
    ("version_variants[].launch.model_env.name", Group::Env),
    ("version_variants[].launch.model_env.args[]", Group::Args),
    (
        "version_variants[].launch.model_env.args_unless[]",
        Group::Args,
    ),
    ("version_variants[].models.list.args[]", Group::Args),
    ("version_variants[].models.list.refresh_args[]", Group::Args),
    ("version_variants[].login.args[]", Group::Args),
    ("version_variants[].profile.dirs[].env", Group::Env),
    ("version_variants[].status.args[]", Group::Args),
    ("version_variants[].withhold.env.*", Group::Env),
    ("version_variants[].withhold.config_env.name", Group::Env),
    (
        "version_variants[].withhold.config_env.append[].*",
        Group::Env,
    ),
    ("version_variants[].withhold.restart_args[]", Group::Args),
    ("version_variants[].withhold.args[]", Group::Args),
    ("version_variants[].withhold.args_unless[]", Group::Args),
];
/// Every other text field of a definition: names, labels, patterns, file and
/// folder names that are read, never run. A text field in neither list makes
/// the definition unshowable, so it is refused.
const INERT: &[&str] = &[
    "id",
    "display_name",
    "description",
    "launch.effort_levels[]",
    "launch.resume_source",
    "launch.headless.format",
    "launch.headless.prompt_via",
    "models.items[].id",
    "models.items[].label",
    "models.source",
    "models.change_pattern",
    "adapters.launch",
    "adapters.approval",
    "adapters.transcript",
    "adapters.usage",
    "adapters.subscription",
    "adapters.permissions",
    "adapters.subagents",
    "presentation.icon_text",
    "presentation.color",
    "presentation.letter",
    "presentation.label",
    "presentation.long_label",
    "approval_pattern_source",
    "source.origin",
    "source.version",
    "source.digest",
    "source.revision",
    "connection",
    "slash_commands.source",
    "slash_commands.items[].cmd",
    "slash_commands.items[].desc",
    "slash_commands.skill_prefix",
    "permissions.choices[]",
    "links.usage_url",
    "input.interrupt_key",
    "input.attach_format",
    "input.slash_submit",
    "routines.completion_mode",
    "screen.ready_markers[]",
    "screen.startup_blockers[]",
    "screen.composer_prefix",
    "screen.composer_end_markers[]",
    "transcript.root",
    "transcript.file",
    "transcript.file_fallback",
    "transcript.extension",
    "transcript.find[]",
    "transcript.id_format",
    "transcript.label",
    "transcript.dir_label",
    "transcript.unavailable_reason",
    "transcript.not_found_reason",
    "transcript.meta.kind_key",
    "transcript.meta.kind_value",
    "transcript.meta.cwd_key",
    "transcript.meta.time_key",
    "transcript.index.file",
    "transcript.index.table",
    "transcript.index.id_column",
    "transcript.index.cwd_column",
    "transcript.index.time_column",
    "transcript.index.time_unit",
    "transcript.reader.format",
    "transcript.reader.messages",
    "transcript.reader.role_key",
    "transcript.reader.text_key",
    "transcript.reader.time_key",
    "transcript.reader.roles.*",
    "approval.style",
    "approval.line_extras[]",
    "approval.keys[].keys[]",
    "approval.keys[].send",
    "approval.bracket_keys[].keys[]",
    "approval.bracket_keys[].send",
    "approval.buttons[].line_all[]",
    "approval.buttons[].start_line",
    "approval.buttons[].labels[]",
    "approval.hint_phrases[]",
    "approval.not_approval_phrases[]",
    "approval.suppress_screens[].all[]",
    "approval.suppress_screens[].any[]",
    "instructions.rules_file",
    "version_variants[].name",
    "version_variants[].version_pattern",
    "version_variants[].launch.model_effort",
    "version_variants[].launch.model_env.json_key",
    "version_variants[].profile.dirs[].dir",
    "version_variants[].profile.dirs[].folder",
    "version_variants[].profile.service.dir",
    "version_variants[].profile.service.folder",
    "version_variants[].profile.service.file",
    "version_variants[].profile.service.port_field",
    "version_variants[].profile.service.secret_field",
    "version_variants[].status.logged_out_phrases[]",
    "version_variants[].status.error_phrases[]",
    "version_variants[].withhold.config_env.json_key",
];

fn segments(pattern: &str) -> Vec<String> {
    pattern
        .replace("[]", ".[]")
        .split('.')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}
fn matches_pattern(path: &[String], pattern: &str) -> bool {
    let pattern = segments(pattern);
    pattern.len() == path.len()
        && pattern
            .iter()
            .zip(path)
            .all(|(want, got)| want == "*" || want == got)
}
fn group_of(path: &[String]) -> Option<Group> {
    COVERED
        .iter()
        .find(|(pattern, _)| matches_pattern(path, pattern))
        .map(|(_, group)| *group)
}
fn is_inert(path: &[String]) -> bool {
    INERT.iter().any(|pattern| matches_pattern(path, pattern))
}

/// One text value of a definition and where it sits.
struct Leaf {
    /// The path with array positions as `[]` (what `COVERED` and `INERT` match).
    norm: Vec<String>,
    /// The path as written, with positions (`version_variants[0].launch…`).
    shown: String,
    /// The last key of the path (the name of a map entry).
    key: String,
    text: String,
}
fn leaves(value: &Value, norm: &mut Vec<String>, shown: &mut String, out: &mut Vec<Leaf>) {
    match value {
        Value::String(text) => {
            let key = norm
                .iter()
                .rev()
                .find(|seg| seg.as_str() != "[]")
                .cloned()
                .unwrap_or_default();
            out.push(Leaf {
                norm: norm.clone(),
                shown: shown.clone(),
                key,
                text: text.clone(),
            });
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                norm.push("[]".into());
                let len = shown.len();
                shown.push_str(&format!("[{index}]"));
                leaves(item, norm, shown, out);
                shown.truncate(len);
                norm.pop();
            }
        }
        Value::Object(map) => {
            for (key, item) in map {
                norm.push(key.clone());
                let len = shown.len();
                if !shown.is_empty() {
                    shown.push('.');
                }
                shown.push_str(key);
                leaves(item, norm, shown, out);
                shown.truncate(len);
                norm.pop();
            }
        }
        _ => {}
    }
}
fn all_leaves(value: &Value) -> Vec<Leaf> {
    let mut out = vec![];
    leaves(value, &mut vec![], &mut String::new(), &mut out);
    out
}
/// The first text field of the definition that is neither shown nor known to be
/// inert. Such a definition is refused: the dialog could not show what it does.
pub fn first_unclassified(value: &Value) -> Option<String> {
    all_leaves(value)
        .into_iter()
        .find(|leaf| group_of(&leaf.norm).is_none() && !is_inert(&leaf.norm))
        .map(|leaf| leaf.shown)
}

/// Flags that make an AI CLI approve every tool call, or run without a sandbox,
/// on its own, that the dialog marks besides the bundled providers' own
/// ([`AUTO_APPROVE_ARGS`], where those live).
const BYPASS_FLAGS: &[&str] = &["--full-auto", "--always-approve", "--auto-approve"];
/// Flags whose next argument (or `=value`) chooses a permission or approval
/// mode.
const MODE_FLAGS: &[&str] = &[
    "--permission-mode",
    "--approval-mode",
    "--ask-for-approval",
    "--sandbox",
    "--mode",
    "-a",
    "-s",
];
/// Mode values that mean "no confirmation".
const BYPASS_VALUES: &[&str] = &[
    "bypasspermissions",
    "bypass",
    "yolo",
    "full-auto",
    "danger-full-access",
    "never",
];
fn bypass_flag(flag: &str) -> bool {
    let flag = flag.to_ascii_lowercase();
    BYPASS_FLAGS.iter().any(|f| *f == flag)
        || AUTO_APPROVE_ARGS
            .iter()
            .any(|f| f.eq_ignore_ascii_case(&flag))
}
fn bypass_value(value: &str) -> bool {
    let value = value
        .trim_matches(|c| c == '"' || c == '\'')
        .to_ascii_lowercase();
    BYPASS_VALUES.iter().any(|v| *v == value)
}
fn mode_flag(flag: &str) -> bool {
    let flag = flag.to_ascii_lowercase();
    MODE_FLAGS.iter().any(|f| *f == flag)
}
/// Whether one argument approves everything on its own: a bypass flag, alone or
/// as `flag=value`, or a mode flag written as `flag=value` with a bypass value.
fn single_bypass(arg: &str) -> bool {
    match arg.split_once('=') {
        Some((flag, value)) => bypass_flag(flag) || (mode_flag(flag) && bypass_value(value)),
        None => bypass_flag(arg),
    }
}
/// Which arguments of a list are dangerous. A mode flag followed by a bypass
/// value is read as a pair: both the flag and the value are marked.
fn mark_args(values: &[String]) -> Vec<bool> {
    let mut marks: Vec<bool> = values.iter().map(|v| single_bypass(v)).collect();
    for index in 1..values.len() {
        if mode_flag(&values[index - 1]) && bypass_value(&values[index]) {
            marks[index - 1] = true;
            marks[index] = true;
        }
    }
    marks
}
/// Whether any argument of a launch definition approves everything on its own.
/// The one function the relay dialog and the provider dialog share.
pub fn args_bypass(values: &[String]) -> bool {
    mark_args(values).iter().any(|marked| *marked)
}
/// A mode or permission-argument key whose name itself means bypass.
fn name_means_bypass(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [
        "bypass",
        "yolo",
        "dangerous",
        "full-auto",
        "full_auto",
        "fullauto",
    ]
    .iter()
    .any(|word| name.contains(word))
}

/// What the dialog shows for an added AI CLI: every command, executable
/// candidate, argument and environment variable of the definition, each
/// argument checked for danger, and each permission mode marked when its name
/// means bypass or it is not among the declared choices. `Err` names a text
/// field that the dialog does not know how to show.
pub fn summarize_add(def: &Definition) -> Result<Value, String> {
    let value = serde_json::to_value(def).map_err(|e| e.to_string())?;
    if let Some(field) = first_unclassified(&value) {
        return Err(field);
    }
    let choices: Vec<&str> = def
        .permissions
        .as_ref()
        .map(|p| p.choices.iter().map(String::as_str).collect())
        .unwrap_or_default();
    // Group the covered values by the field they belong to, in the order met.
    struct Field {
        path: String,
        group: Group,
        pattern_key: Option<String>,
        modes: bool,
        values: Vec<String>,
    }
    let mut fields: Vec<Field> = vec![];
    for leaf in all_leaves(&value) {
        let Some(group) = group_of(&leaf.norm) else {
            continue;
        };
        // A map of environment values (`NAME: value`) is one field, its
        // entries shown as `NAME=value`; a map of argument lists keeps one
        // field per key, and the key is the mode's name.
        let map_entry = leaf.norm.last().map(String::as_str) != Some("[]")
            && COVERED.iter().any(|(p, _)| {
                p.ends_with(".*") && matches_pattern(&leaf.norm, p) && group == Group::Env
            });
        let (path, text) = if map_entry {
            let parent = leaf
                .shown
                .rsplit_once('.')
                .map(|(parent, _)| parent.to_owned())
                .unwrap_or_default();
            (parent, format!("{}={}", leaf.key, leaf.text))
        } else {
            let path = match leaf.shown.rfind('[') {
                Some(at) if leaf.norm.last().map(String::as_str) == Some("[]") => {
                    leaf.shown[..at].to_owned()
                }
                _ => leaf.shown.clone(),
            };
            (path, leaf.text.clone())
        };
        let modes = leaf
            .norm
            .first()
            .zip(leaf.norm.get(1))
            .is_some_and(|(a, b)| a == "permissions" && b == "modes");
        let pattern_key = (matches_pattern(&leaf.norm, "permissions.modes.*[]")
            || matches_pattern(&leaf.norm, "launch.permission_args.*[]"))
        .then(|| leaf.norm[2].clone());
        match fields.iter_mut().find(|f| f.path == path) {
            Some(field) => field.values.push(text),
            None => fields.push(Field {
                path,
                group,
                pattern_key,
                modes,
                values: vec![text],
            }),
        }
    }
    let mut out = vec![];
    let mut any_danger = false;
    for field in &fields {
        let marks = if field.group == Group::Args {
            mark_args(&field.values)
        } else {
            vec![false; field.values.len()]
        };
        let name_dangerous = field.pattern_key.as_deref().is_some_and(name_means_bypass);
        // A mode the screen would not offer. `default` is always offered.
        let not_in_choices = field.modes
            && field
                .pattern_key
                .as_deref()
                .is_some_and(|name| name != "default" && !choices.contains(&name));
        let dangerous = marks.iter().any(|m| *m) || name_dangerous || not_in_choices;
        any_danger |= dangerous;
        out.push(json!({
            "path": field.path,
            "group": match field.group {
                Group::Command => "command",
                Group::Args => "args",
                Group::Env => "env",
            },
            "items": field.values.iter().zip(&marks)
                .map(|(text, dangerous)| json!({"text": text, "dangerous": dangerous}))
                .collect::<Vec<_>>(),
            "name": field.pattern_key,
            "name_dangerous": name_dangerous,
            "not_in_choices": not_in_choices,
            "dangerous": dangerous,
        }));
    }
    out.sort_by(|a, b| {
        let key = |v: &Value| {
            let path = v["path"].as_str().unwrap_or("").to_owned();
            (path != "launch.executable", path)
        };
        key(a).cmp(&key(b))
    });
    Ok(json!({
        "kind": "add",
        "id": def.id,
        "display_name": def.display_name,
        "command": def.launch.as_ref().map(|l| l.executable.as_str()).unwrap_or(""),
        "fields": out,
        "human_only": def.human_only,
        // Shown as a warning of its own: approving lets the Hub open this AI
        // for board work with no person at the screen.
        "unattended_board_runs": def.unattended_board_runs,
        "dangerous": any_danger,
    }))
}
fn summarize_remove(id: &str, display_name: &str, command: &str) -> Value {
    json!({
        "kind": "remove",
        "id": id,
        "display_name": display_name,
        "command": command,
        "fields": [],
        "human_only": false,
        "unattended_board_runs": false,
        "dangerous": false,
    })
}

/// A copy of the request without the Hub token in its query: the stored
/// request is applied later, by the approval, which carries its own proof.
fn without_token(request: &Request) -> Request {
    let query = request
        .query
        .split('&')
        .filter(|pair| !pair.is_empty() && !pair.starts_with("token="))
        .collect::<Vec<_>>()
        .join("&");
    Request {
        query,
        headers: vec![],
        ..request.clone()
    }
}
fn remove_target(request: &Request) -> Option<&str> {
    let id = request.path.strip_prefix("/api/providers/")?;
    (request.method == "DELETE" && !id.is_empty() && !id.contains('/')).then_some(id)
}

/// The provider routes with the confirmation step in front of them. `ui` is
/// `Some` only when the router verified the dashboard's proof.
pub fn handle(
    request: &Request,
    confirmations: &ProviderConfirmations,
    store: &ProviderRegistryStore,
    paths: &RuntimePaths,
    ui: Option<&VerifiedUiOrigin>,
    command_found: &dyn Fn(&str) -> bool,
    warning: &dyn Fn(&'static str, &str, &StoreError),
) -> Option<Outcome> {
    // The exact path with another method than GET is a provider that already
    // has the id `confirmations`: it is edited and deleted like any other.
    let provider_named_confirmations = request.path == PREFIX && request.method != "GET";
    if is_confirmation_route(&request.path) && !provider_named_confirmations {
        return Some(confirmation_route(
            request,
            confirmations,
            store,
            paths,
            ui,
            command_found,
            warning,
        ));
    }
    if ui.is_none() {
        if request.method == "POST" && request.path == "/api/providers" {
            return Some(ask_to_add(request, confirmations, paths));
        }
        if let Some(id) = remove_target(request)
            && id != "validate"
            && !is_builtin(id)
        {
            return Some(ask_to_remove(request, id, confirmations, store));
        }
    }
    provider_routes::handle(request, store, paths, ui, command_found, warning).map(Outcome::plain)
}

fn queued(confirmations: &ProviderConfirmations, request: &Request, summary: Value) -> Outcome {
    match confirmations.submit(&without_token(request), summary) {
        Ok((id, fresh)) => Outcome {
            response: Response::json(
                202,
                &json!({
                    "ok": false, "state": "pending", "pending_confirmation": id,
                    "expires_in_seconds": confirmations.lifetime.as_secs(),
                    "detail": "waiting for the person to confirm on the dashboard",
                }),
            ),
            applied: None,
            // Told to the screens once; a repeat does not reopen the dialog.
            pending: fresh.then_some(id),
        },
        Err(Refused::Full) => Outcome::plain(Response::error(
            429,
            "too_many_pending_confirmations",
            "too many changes are already waiting for the person's confirmation",
        )),
        Err(Refused::NoRandom) => Outcome::plain(Response::error(
            503,
            "confirmation_unavailable",
            "the system's random source is unavailable, so no confirmation can be made",
        )),
    }
}
fn ask_to_add(
    request: &Request,
    confirmations: &ProviderConfirmations,
    paths: &RuntimePaths,
) -> Outcome {
    let definition: Definition = match decode_json(request) {
        Ok(definition) => definition,
        Err(response) => return Outcome::plain(response),
    };
    if is_builtin(&definition.id) || definition.id == "shell" || definition.id == "confirmations" {
        return Outcome::plain(Response::error(
            409,
            "provider_id_reserved",
            "provider id is reserved",
        ));
    }
    // An invalid definition is refused now; it is never shown for approval.
    if let Some(diagnostic) =
        provider_routes::source_diagnostic(&definition.approval_pattern_source, paths)
    {
        return Outcome::plain(Response::error(
            422,
            "invalid_approval_pattern_source",
            &format!("approval_pattern_source: {}", diagnostic.message),
        ));
    }
    if let Err(error) = validate_user_id(&definition.id) {
        return Outcome::plain(Response::error(422, "invalid_provider", &error.to_string()));
    }
    match validate_definition(&request.body, &default_adapters()) {
        Err(error) => {
            return Outcome::plain(Response::error(422, "invalid_provider", &error));
        }
        Ok((_, diagnostics)) => {
            if let Some(first) = diagnostics.iter().find(|d| d.is_error()) {
                return Outcome::plain(Response::error(
                    422,
                    "invalid_provider",
                    &format!("{}: {}", first.field, first.message),
                ));
            }
        }
    }
    match summarize_add(&definition) {
        Ok(summary) => queued(confirmations, request, summary),
        Err(field) => Outcome::plain(Response::error(
            422,
            "provider_field_not_shown",
            &format!(
                "the definition has a field the confirmation cannot show ({field}), so it is not queued"
            ),
        )),
    }
}
fn ask_to_remove(
    request: &Request,
    id: &str,
    confirmations: &ProviderConfirmations,
    store: &ProviderRegistryStore,
) -> Outcome {
    let found = store
        .snapshot()
        .ok()
        .and_then(|snapshot| snapshot.registry.lookup(id));
    let Some(found) = found else {
        return Outcome::plain(Response::error(
            404,
            "provider_not_found",
            "provider not found",
        ));
    };
    let command = found
        .definition
        .launch
        .as_ref()
        .map(|l| l.executable.clone())
        .unwrap_or_default();
    queued(
        confirmations,
        request,
        summarize_remove(id, &found.definition.display_name, &command),
    )
}

fn confirmation_route(
    request: &Request,
    confirmations: &ProviderConfirmations,
    store: &ProviderRegistryStore,
    paths: &RuntimePaths,
    ui: Option<&VerifiedUiOrigin>,
    command_found: &dyn Fn(&str) -> bool,
    warning: &dyn Fn(&'static str, &str, &StoreError),
) -> Outcome {
    let rest = request.path.strip_prefix(PREFIX).unwrap_or("");
    let parts: Vec<&str> = rest.split('/').filter(|p| !p.is_empty()).collect();
    match (request.method.as_str(), parts.as_slice()) {
        ("GET", []) => Outcome::plain(
            Response::json(
                200,
                &json!({"ok": true, "pending": confirmations.pending_views()}),
            )
            .no_store(),
        ),
        ("GET", [id]) => Outcome::plain(match confirmations.state_view(id) {
            Some(view) => Response::json(200, &view).no_store(),
            None => Response::error(404, "not_found", "no such confirmation"),
        }),
        ("POST", [id, action @ ("approve" | "deny")]) => {
            // The person's answer comes from the dashboard, or it does not count.
            let Some(ui) = ui else {
                return Outcome::plain(Response::error(
                    403,
                    "ui_required",
                    "a change to the AI CLIs is confirmed only from the dashboard",
                ));
            };
            let Some(stored) = confirmations.take_pending(id) else {
                return Outcome::plain(Response::error(
                    404,
                    "not_pending",
                    "this confirmation is not waiting any more (answered or expired)",
                ));
            };
            if *action == "deny" {
                confirmations.finish(id, State::Denied);
                return Outcome::plain(Response::json(
                    200,
                    &json!({"ok": true, "state": "denied"}),
                ));
            }
            // Applied exactly as it was asked, with the approval's own proof.
            let applied =
                provider_routes::handle(&stored, store, paths, Some(ui), command_found, warning)
                    .unwrap_or_else(|| {
                        Response::error(501, "migration_unimplemented", "not implemented")
                    });
            confirmations.finish(id, State::Applied(applied.status, applied.body.clone()));
            Outcome {
                response: Response::json(
                    200,
                    &json!({
                        "ok": true, "state": "applied", "status": applied.status,
                        "result": serde_json::from_slice::<Value>(&applied.body)
                            .unwrap_or(Value::Null),
                    }),
                ),
                applied: Some((stored, applied)),
                pending: None,
            }
        }
        (_, []) | (_, [_]) | (_, [_, _]) => Outcome::plain(Response::error(
            405,
            "method_not_allowed",
            "method not allowed",
        )),
        _ => Outcome::plain(Response::error(404, "not_found", "not found")),
    }
}

#[cfg(test)]
#[path = "provider_confirmations/tests.rs"]
mod tests;
