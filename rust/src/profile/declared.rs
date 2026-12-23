//! Declarative values of the seven built-in providers and the rule that merges
//! them with a provider's own definition.
//!
//! The embedded manifests (`assets/provider/manifests`) are fixed by the Go
//! oracle: their canonical hash feeds the registry revision, so they must not
//! grow. The values that the code used to hard-code per provider (usage page,
//! login arguments, config directory variable, ...) therefore live in separate
//! files (`assets/provider/declarations`) that have the same shape as a
//! definition but carry only the declarative sections. A user definition wins
//! field by field; a section it does not write falls back to the built-in one.
use crate::proto::provider::*;
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock, RwLock};

/// Where the running process reads the current provider registry from. The Hub
/// and the wrapper install one at startup; until then (and in unit tests) the
/// built-in declarations alone answer.
pub type RegistrySource =
    Arc<dyn Fn() -> Option<Arc<crate::profile::registry::Registry>> + Send + Sync>;
static SOURCE: RwLock<Option<RegistrySource>> = RwLock::new(None);

pub fn install_registry_source(source: RegistrySource) {
    *SOURCE.write().unwrap_or_else(|e| e.into_inner()) = Some(source);
}

#[cfg(test)]
thread_local! {
    static TEST_REGISTRY: std::cell::RefCell<Option<Arc<crate::profile::registry::Registry>>> =
        const { std::cell::RefCell::new(None) };
}

/// Test only: lookups on this thread see the installed registry until the guard
/// drops (the process-wide source is shared by parallel tests, so it is not used).
#[cfg(test)]
pub struct TestRegistryGuard;
#[cfg(test)]
impl Drop for TestRegistryGuard {
    fn drop(&mut self) {
        TEST_REGISTRY.with(|r| *r.borrow_mut() = None);
    }
}
#[cfg(test)]
pub fn install_test_registry(registry: crate::profile::registry::Registry) -> TestRegistryGuard {
    TEST_REGISTRY.with(|r| *r.borrow_mut() = Some(Arc::new(registry)));
    TestRegistryGuard
}

/// Why an automated path may not use a provider reached over ACP.
pub const ACP_HUMAN_ONLY: &str = "this AI is reached over ACP and is driven by a person only; an automated path (child, relay, routine, board, automatic approval or retry, usage polling, another session) cannot use it";

/// Why an automated path may not use a terminal provider declared
/// `human_only`.
pub const HUMAN_ONLY: &str = "this AI is declared human_only and is driven by a person only; an automated path (child, relay, routine, board, handoff, automatic approval or retry, input from the Hub, another session) cannot use it";

/// Why a start without the signed-in dashboard's proof may not open a session
/// of a terminal provider declared `human_only`.
pub const HUMAN_ONLY_DASHBOARD: &str = "this AI is declared human_only and starts only from the signed-in dashboard; a request that carries only the Hub token, or a terminal that runs `many-ai-cli wrap` directly, cannot start it";

/// Known arguments that make an AI CLI approve every tool call on its own: the
/// full-access arguments of the bundled providers (Claude Code's
/// `--dangerously-skip-permissions`, Codex's
/// `--dangerously-bypass-approvals-and-sandbox`, Copilot's `--allow-all` and
/// `--allow-all-tools`, Cursor Agent's `--force`, OpenCode's `--auto`, which
/// runs any command a deny rule does not name, and Command Code's `--yolo`).
/// For an ACP provider (`acp::spawn`), a person answers the permission requests
/// over ACP, so a launch whose arguments carry such a flag is refused. A
/// terminal provider declared `human_only` starts interactively from the
/// dashboard and may use its own permission modes (including
/// `bypassPermissions`) when chosen by the person.
pub const AUTO_APPROVE_ARGS: &[&str] = &[
    "--dangerously-skip-permissions",
    "--dangerously-bypass-approvals-and-sandbox",
    "--allow-all",
    "--allow-all-tools",
    "--force",
    "--auto",
    "--yolo",
];

/// Mode flags of the bundled providers that approve every tool call when they
/// take this value (as the next argument or `flag=value`): the
/// `bypassPermissions` permission mode (Claude Code, Grok) and Codex's
/// full-access sandbox.
pub const AUTO_APPROVE_MODES: &[(&str, &str)] = &[
    ("--permission-mode", "bypassPermissions"),
    ("--sandbox", "danger-full-access"),
];

/// Why an ACP launch stops when its arguments carry one of [`AUTO_APPROVE_ARGS`].
pub const HUMAN_ONLY_AUTO_APPROVE: &str = "this AI is driven by a person only and a person answers its permission prompts; a launch argument that approves every tool call on its own (such as --dangerously-skip-permissions) cannot be passed to it";

/// Why the Hub (or `provider test`) does not run the executable of a provider
/// that only a person drives on its own: no version read, model list, update
/// or test run. Only the person's own session starts it.
pub const HUMAN_ONLY_NOT_RUN: &str = "not run: only a person starts this AI (it is reached over ACP or declared human_only), so the Hub does not run it on its own";

/// The first of [`AUTO_APPROVE_ARGS`] that `args` carry, written alone or as
/// `flag=value`, or the flag of one of [`AUTO_APPROVE_MODES`] followed by its
/// value (the next argument, or `flag=value`).
pub fn auto_approve_arg<S: AsRef<str>>(args: &[S]) -> Option<&'static str> {
    args.iter().enumerate().find_map(|(at, arg)| {
        let arg = arg.as_ref();
        let (flag, value) = match arg.split_once('=') {
            Some((flag, value)) => (flag, Some(value)),
            None => (arg, None),
        };
        if let Some(found) = AUTO_APPROVE_ARGS.iter().copied().find(|f| *f == flag) {
            return Some(found);
        }
        let value = value.or_else(|| args.get(at + 1).map(AsRef::as_ref))?;
        AUTO_APPROVE_MODES
            .iter()
            .find(|(f, v)| *f == flag && value.trim().eq_ignore_ascii_case(v))
            .map(|(f, _)| *f)
    })
}

/// [`auto_approve_arg`] over launch arguments that may hold a whole command
/// line a shim was wrapped into (`"agent.cmd" --acp --yolo` after `cmd.exe /c`)
/// or pass a flag on as a value (`--agent-args=--yolo`): every word of every
/// argument, split at spaces, `=` and `,`, counts as an argument of its own,
/// with quotes and `cmd.exe`'s `^` escapes removed. A flag is found inside such
/// a line, but not inside another word.
pub fn auto_approve_in_command_line<S: AsRef<str>>(args: &[S]) -> Option<&'static str> {
    let words: Vec<String> = args
        .iter()
        .flat_map(|arg| {
            arg.as_ref()
                .split(|c: char| c.is_whitespace() || c == '=' || c == ',')
                .map(|word| word.replace('^', "").trim_matches(['"', '\'']).to_owned())
                .collect::<Vec<_>>()
        })
        .filter(|word| !word.is_empty())
        .collect();
    auto_approve_arg(&words)
}

/// `Some(HUMAN_ONLY_AUTO_APPROVE)` when `def` is reached over ACP and the
/// arguments of its launch carry one of [`AUTO_APPROVE_ARGS`]: the definition's
/// own `launch.args` / `model_args` / `effort_args`, and `added` (the rest of
/// the effective arguments). Terminal `human_only` providers start only from
/// the signed-in dashboard and may pass permission flags chosen by the person.
pub fn human_only_launch_refusal<S: AsRef<str>>(
    def: &Definition,
    added: &[S],
) -> Option<&'static str> {
    if !connects_over_acp(def) {
        return None;
    }
    let declared = def
        .launch
        .as_ref()
        .map(|l| {
            l.args
                .iter()
                .chain(&l.model_args)
                .chain(&l.effort_args)
                .map(String::as_str)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    (auto_approve_arg(&declared).is_some() || auto_approve_arg(added).is_some())
        .then_some(HUMAN_ONLY_AUTO_APPROVE)
}

/// Whether `id` is declared `connection: acp` in the running registry (the
/// connection only: such a provider is never a terminal session).
pub fn is_acp(id: &str) -> bool {
    with_declared(id, connects_over_acp).unwrap_or(false)
}

/// Whether only a person may drive `id`: it is reached over ACP, or it is a
/// terminal provider declared `human_only`.
pub fn is_human_only(id: &str) -> bool {
    with_declared(id, |d| !automation_allowed(d)).unwrap_or(false)
}

/// Whether `id` is a terminal provider declared `human_only` (not ACP): its
/// sessions start only from the signed-in dashboard.
pub fn is_human_only_terminal(id: &str) -> bool {
    with_declared(id, |d| d.human_only && !connects_over_acp(d)).unwrap_or(false)
}

/// `Some(ACP_HUMAN_ONLY)` when `id` is reached over ACP.
pub fn acp_refusal(id: &str) -> Option<&'static str> {
    is_acp(id).then_some(ACP_HUMAN_ONLY)
}

/// `Some(reason)` when an automated path must refuse `id` (see
/// [`human_only_reason`]).
pub fn automation_refusal(id: &str) -> Option<&'static str> {
    with_declared(id, human_only_reason).flatten()
}

fn current_registry() -> Option<Arc<crate::profile::registry::Registry>> {
    #[cfg(test)]
    if let Some(r) = TEST_REGISTRY.with(|r| r.borrow().clone()) {
        return Some(r);
    }
    let source = SOURCE.read().unwrap_or_else(|e| e.into_inner()).clone()?;
    source()
}

/// The seven built-ins as the registry would resolve them (manifest plus
/// declaration), for a process that has no registry installed yet.
fn builtin_cached() -> &'static BTreeMap<String, Definition> {
    static CACHE: OnceLock<BTreeMap<String, Definition>> = OnceLock::new();
    CACHE.get_or_init(|| {
        let declared = builtin_declarations();
        crate::profile::registry::embedded_definitions()
            .unwrap_or_default()
            .iter()
            .map(|manifest| {
                (
                    manifest.id.clone(),
                    resolve(manifest, declared.get(&manifest.id)),
                )
            })
            .collect()
    })
}

/// The resolved declarations of a built-in provider, whatever the running
/// registry holds. For code that must give the same answer in every process.
pub fn builtin(id: &str) -> Option<Definition> {
    builtin_cached().get(id).cloned()
}

/// The declarations that apply to a launch of `provider`: its own definition
/// (when one is at hand) with the built-in declaration filling what it leaves
/// out, or the built-in declaration alone.
pub fn resolved_for(provider: &str, definition: Option<&Definition>) -> Option<Definition> {
    let builtin = builtin(provider);
    match definition {
        Some(def) => Some(resolve(def, builtin.as_ref())),
        None => builtin,
    }
}

/// Launch arguments for a permission mode, from `permissions.modes`: the entry
/// of that mode, else the `*` entry (with `{mode}` replaced). The second value
/// is the mode that was applied (empty when no argument was added).
pub fn permission_args(def: Option<&Definition>, mode: &str) -> (Vec<String>, String) {
    let modes = def.and_then(|d| d.permissions.as_ref()).map(|p| &p.modes);
    crate::core_provider_launch::permission_args(modes, mode)
}

/// Launch arguments for an allowed tool list, from
/// `permissions.allowed_tools_args` (see [`PermissionsDefinition`]).
pub fn allowed_tool_args(def: Option<&Definition>, values: &[String]) -> Vec<String> {
    let template = def
        .and_then(|d| d.permissions.as_ref())
        .map(|p| p.allowed_tools_args.as_slice())
        .unwrap_or_default();
    crate::core_provider_launch::allowed_tool_args(template, values)
}

/// The environment variable that moves a built-in provider's config directory.
/// Folder trust stays limited to the built-ins, so this never reads a
/// registered provider's declaration (subscription profiles use
/// [`subscription_config_dir_env`]).
pub fn builtin_config_dir_env(provider: &str) -> Option<String> {
    builtin(provider)
        .and_then(|d| d.launch)
        .map(|l| l.config_dir_env)
        .filter(|e| !e.is_empty())
}

/// The environment variable a subscription profile of `provider` moves: a
/// built-in's own, or for an AI CLI the person added, the one its definition
/// names (`launch.config_dir_env`). Companies differ in whether they allow
/// more than one account, so the person decides for an added AI CLI, and the
/// settings screen says the risk is theirs. A built-in never takes the name
/// from an override, so its profiles keep the variable it ships with. Like
/// the built-ins, only the folder moves: no credential is read or carried.
pub fn subscription_config_dir_env(provider: &str) -> Option<String> {
    if crate::proto::provider::BUILTIN_PROVIDER_IDS.contains(&provider) {
        return builtin_config_dir_env(provider);
    }
    registered_config_dir_env(provider)
}

/// The variable a registered (not built-in) AI CLI declares for its config
/// directory, read from the running registry. `None` for a built-in, `shell`,
/// an unknown id, or a definition that names none.
pub fn registered_config_dir_env(provider: &str) -> Option<String> {
    if crate::proto::provider::BUILTIN_PROVIDER_IDS.contains(&provider) || provider == "shell" {
        return None;
    }
    current_registry()
        .and_then(|r| {
            r.declared_ref(provider)
                .and_then(|d| d.launch.as_ref())
                .map(|l| l.config_dir_env.clone())
        })
        .filter(|e| !e.is_empty())
}

/// Whether some version of a built-in provider declares how a session of a
/// subscription profile is kept from the person's own skills and global
/// instructions (`version_variants[].withhold`). Like the profiles themselves,
/// limited to the built-ins.
pub fn builtin_withholds(provider: &str) -> bool {
    builtin(provider).is_some_and(|d| d.version_variants.iter().any(|v| v.withhold.is_some()))
}

/// The slash command source a built-in provider ships with.
pub fn builtin_slash_source(id: &str) -> String {
    builtin(id)
        .and_then(|d| d.slash_commands)
        .map(|s| s.source)
        .unwrap_or_default()
}

/// The resolved declarations of `id` from the running registry, or (before a
/// registry is installed, or when it does not know `id`) from the built-in
/// declarations. `None` for an id nobody declares.
pub fn declared(id: &str) -> Option<Definition> {
    if let Some(def) = current_registry().and_then(|r| r.declared(id)) {
        return Some(def);
    }
    builtin_cached().get(id).cloned()
}

/// Reads the declarations of `id` without copying them (a hot path such as a
/// keystroke). `None` for an id nobody declares.
pub fn with_declared<R>(id: &str, read: impl FnOnce(&Definition) -> R) -> Option<R> {
    if let Some(registry) = current_registry()
        && let Some(def) = registry.declared_ref(id)
    {
        return Some(read(def));
    }
    builtin_cached().get(id).map(read)
}

/// The arguments that open conversation `id` of `provider` again
/// (`launch.resume_args` with the id filled in). `None` when the provider
/// declares none or the id could pass as an option or a path.
pub fn resume_args(provider: &str, id: &str) -> Option<Vec<String>> {
    with_declared(provider, |d| {
        crate::core_provider_launch::resume_args(d.launch.as_ref(), id)
    })
    .flatten()
}

/// Whether `provider` declares how to open one of its earlier conversations.
pub fn declares_resume(provider: &str) -> bool {
    with_declared(provider, |d| {
        d.launch.as_ref().is_some_and(|l| !l.resume_args.is_empty())
    })
    .unwrap_or(false)
}

/// Whether the CLI drops a quickly pasted body, so the Enter waits longer
/// (`input.slow_paste`).
pub fn slow_paste(id: &str) -> bool {
    with_declared(id, |d| d.input.as_ref().is_some_and(|i| i.slow_paste)).unwrap_or(false)
}

/// The project-root file the Hub keeps its marker rules in while a session of
/// `id` runs (`instructions.rules_file`). `None` when the provider declares
/// none, when the name is not a plain Markdown file name, or when the provider
/// is reached over ACP (its sessions have no terminal that shows a marker). A
/// `human_only` terminal provider keeps it: the file is read by the CLI, it is
/// not input the Hub types.
pub fn project_rules_file(id: &str) -> Option<String> {
    with_declared(id, |d| {
        let name = d.instructions.as_ref()?.rules_file.as_str();
        (!connects_over_acp(d) && crate::profile::validation::rules_file_name(name))
            .then(|| name.to_owned())
    })
    .flatten()
}

/// Every provider the running registry knows, built-ins first; the seven
/// built-ins alone when no registry is installed.
pub fn declared_all() -> Vec<Definition> {
    if let Some(registry) = current_registry() {
        let list = registry.declared_list();
        if !list.is_empty() {
            return list;
        }
    }
    BUILTIN_PROVIDER_IDS
        .iter()
        .filter_map(|id| builtin_cached().get(*id).cloned())
        .collect()
}

/// One JSON object: provider id -> a partial definition that carries only the
/// declarative sections.
const BUILTIN_DECLARATIONS: &[u8] = include_bytes!("../../assets/provider/declarations.json");

/// The declarations of the built-in providers, keyed by provider id. An entry
/// that does not parse is skipped (the unit test below makes that a failure at
/// test time, never at run time).
pub fn builtin_declarations() -> BTreeMap<String, Definition> {
    let Ok(serde_json::Value::Object(entries)) =
        serde_json::from_slice::<serde_json::Value>(BUILTIN_DECLARATIONS)
    else {
        return BTreeMap::new();
    };
    entries
        .into_iter()
        .filter_map(|(id, value)| {
            let bytes = serde_json::to_vec(&value).ok()?;
            crate::proto::decode_wire::<Definition>(&bytes)
                .ok()
                .map(|def| (id, def))
        })
        .collect()
}

/// `launch.permission_args` (a registered AI CLI's approval-mode map, shipped
/// in 0.11.1) is the older spelling of `permissions.modes`. Fold it in, so
/// every reader sees one permission declaration: a mode it maps becomes a
/// `permissions.modes` entry (an entry the definition already writes wins),
/// and without `permissions.choices` the picker offers `default` and the mapped
/// modes in their usual order.
fn fold_launch_permission_args(out: &mut Definition) {
    let Some(map) = out
        .launch
        .as_ref()
        .map(|launch| launch.permission_args.clone())
        .filter(|map| !map.is_empty())
    else {
        return;
    };
    let permissions = out.permissions.get_or_insert_with(Default::default);
    for (mode, args) in map {
        permissions.modes.entry(mode).or_insert(args);
    }
    if permissions.choices.is_empty() {
        permissions.choices = std::iter::once("default")
            .chain(
                crate::profile::validation::PERMISSION_ARG_MODES
                    .iter()
                    .copied()
                    .filter(|mode| permissions.modes.contains_key(*mode)),
            )
            .map(str::to_owned)
            .collect();
    }
}

/// `capabilities.slash_suggestion_popup` (a CLI whose "/" popup takes the first
/// Enter) asks for the same submit as `input.slash_submit: paste`; fold it in so
/// the screen reads one declaration. A written `slash_submit` wins.
fn fold_slash_suggestion_popup(out: &mut Definition) {
    if !out
        .capabilities
        .get("slash_suggestion_popup")
        .copied()
        .unwrap_or(false)
    {
        return;
    }
    let input = out.input.get_or_insert_with(Default::default);
    if input.slash_submit.is_empty() {
        input.slash_submit = "paste".into();
    }
}

/// What the Hub knows about a CLI a person added, by the program it starts:
/// how to open one of its earlier conversations. Data, keyed by executable name.
const EXECUTABLE_DECLARATIONS: &[u8] =
    include_bytes!("../../assets/provider/executable-declarations.json");

#[derive(serde::Deserialize)]
struct ExecutableDeclaration {
    resume_args: Vec<String>,
    resume_source: String,
}

/// Gives an added terminal CLI the way to continue a conversation when its own
/// definition says nothing about it, so a definition written before the Hub
/// knew works without being edited.
fn fill_by_executable(out: &mut Definition) {
    if connects_over_acp(out) {
        return;
    }
    let Some(launch) = out.launch.as_mut() else {
        return;
    };
    if !launch.resume_args.is_empty() || !launch.resume_source.is_empty() {
        return;
    }
    static KNOWN: OnceLock<BTreeMap<String, ExecutableDeclaration>> = OnceLock::new();
    let known =
        KNOWN.get_or_init(|| serde_json::from_slice(EXECUTABLE_DECLARATIONS).unwrap_or_default());
    let name = launch
        .executable
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let name = [".exe", ".cmd", ".bat"]
        .iter()
        .find_map(|ext| name.strip_suffix(ext))
        .unwrap_or(&name);
    if let Some(found) = known.get(name) {
        launch.resume_args = found.resume_args.clone();
        launch.resume_source = found.resume_source.clone();
    }
}

fn pick<T: Clone>(own: &Option<T>, fallback: &Option<T>) -> Option<T> {
    own.clone().or_else(|| fallback.clone())
}

/// `def` with every declarative section that it leaves empty filled from
/// `builtin` (`connection`, `human_only`, `permissions`, `approval`, `instructions`,
/// `version_variants` and `models.list` always come from `builtin`, see below). The result is what
/// the rest of the Hub reads; `def` itself (and therefore the registry
/// revision) is never changed. `builtin` is given only for a built-in id.
pub fn resolve(def: &Definition, builtin: Option<&Definition>) -> Definition {
    let mut out = def.clone();
    fold_launch_permission_args(&mut out);
    fold_slash_suggestion_popup(&mut out);
    let Some(b) = builtin else {
        fill_by_executable(&mut out);
        return out;
    };
    // A built-in always connects the way it shipped (a PTY). An override that
    // turned it into an ACP agent would start another executable under the
    // built-in's name, and would also shut every automated path to it; the
    // same holds for `human_only`.
    out.connection = b.connection.clone();
    out.human_only = b.human_only;
    // Nor may an override let the Hub open a built-in for board work on its own.
    out.unattended_board_runs = b.unattended_board_runs;
    out.slash_commands = pick(&def.slash_commands, &b.slash_commands);
    out.login = pick(&def.login, &b.login);
    out.links = pick(&def.links, &b.links);
    out.input = pick(&def.input, &b.input);
    out.routines = pick(&def.routines, &b.routines);
    out.screen = pick(&def.screen, &b.screen);
    out.transcript = pick(&def.transcript, &b.transcript);
    // A built-in id keeps its shipped values for the sections that decide what
    // reaches the CLI or the project on a person's behalf: which flag a mode
    // turns into, which key an approval answer sends, and which file the Hub
    // writes its rules into. The Hub asks a person to confirm a built-in child
    // by the mode name alone, so an override or a distribution layer (both can
    // name a built-in id) must not change what that name means. These used to
    // be fixed in code before they were declared.
    out.permissions = b.permissions.clone();
    out.approval = b.approval.clone();
    out.instructions = b.instructions.clone();
    // Which arguments, environment, model list and login a version of the CLI
    // gets decides what reaches it on a person's behalf too.
    out.version_variants = b.version_variants.clone();
    if let (Some(launch), Some(bl)) = (out.launch.as_mut(), b.launch.as_ref()) {
        if launch.config_dir_env.is_empty() {
            launch.config_dir_env = bl.config_dir_env.clone();
        }
        // How a built-in opens an earlier conversation is what shipped: the
        // arguments reach the CLI when a person continues a stopped session.
        launch.resume_args = bl.resume_args.clone();
        launch.resume_source = bl.resume_source.clone();
    }
    // The command the Hub runs on its own to read the model list (the built-in
    // executable with `models.list` args, no session and no person in the loop)
    // is the shipped one only; it used to be fixed in code.
    let shipped_list = b.models.as_ref().and_then(|m| m.list.clone());
    if let Some(models) = out.models.as_mut() {
        models.list = shipped_list;
    }
    match (out.models.as_mut(), b.models.as_ref()) {
        (Some(models), Some(bm)) => {
            if models.context_limit == 0 {
                models.context_limit = bm.context_limit;
            }
            if models.change_pattern.is_empty() {
                models.change_pattern = bm.change_pattern.clone();
                models.change_effort_suffix = bm.change_effort_suffix;
            }
        }
        (None, Some(bm))
            if bm.list.is_some() || bm.context_limit != 0 || !bm.change_pattern.is_empty() =>
        {
            out.models = Some(ModelsDefinition {
                list: bm.list.clone(),
                context_limit: bm.context_limit,
                change_pattern: bm.change_pattern.clone(),
                change_effort_suffix: bm.change_effort_suffix,
                ..Default::default()
            });
        }
        _ => {}
    }
    match (out.presentation.as_mut(), b.presentation.as_ref()) {
        (Some(p), Some(bp)) => {
            if p.icon_text.is_empty() {
                p.icon_text = bp.icon_text.clone();
            }
            if p.color.is_empty() {
                p.color = bp.color.clone();
            }
            if p.letter.is_empty() {
                p.letter = bp.letter.clone();
            }
            if p.order == 0 {
                p.order = bp.order;
            }
            if p.handoff_order == 0 {
                p.handoff_order = bp.handoff_order;
            }
            if p.label.is_empty() {
                p.label = bp.label.clone();
            }
            if p.long_label.is_empty() {
                p.long_label = bp.long_label.clone();
            }
        }
        (None, Some(bp)) => out.presentation = Some(bp.clone()),
        _ => {}
    }
    out
}

/// Lists built-in provider fields that `desired` attempts to change away from
/// both the distributed `baseline` and the shipped resolved declaration.
/// Built-ins keep these fields fixed in `resolve()`, so saving overrides for
/// them would otherwise silently have no effect (A1 / #6).
pub fn builtin_locked_override_fields(
    desired: &Definition,
    baseline: &Definition,
) -> Vec<&'static str> {
    let resolved_shipped = resolve(baseline, builtin_declarations().get(&baseline.id));
    let mut locked = Vec::new();

    if desired.connection != baseline.connection
        && desired.connection != resolved_shipped.connection
    {
        locked.push("connection");
    }
    if desired.human_only != baseline.human_only
        && desired.human_only != resolved_shipped.human_only
    {
        locked.push("human_only");
    }
    if desired.permissions != baseline.permissions
        && desired.permissions != resolved_shipped.permissions
    {
        locked.push("permissions");
    }
    let desired_perm_args = desired
        .launch
        .as_ref()
        .map(|l| &l.permission_args)
        .filter(|m| !m.is_empty());
    let base_perm_args = baseline
        .launch
        .as_ref()
        .map(|l| &l.permission_args)
        .filter(|m| !m.is_empty());
    let shipped_perm_args = resolved_shipped
        .launch
        .as_ref()
        .map(|l| &l.permission_args)
        .filter(|m| !m.is_empty());
    if desired_perm_args != base_perm_args && desired_perm_args != shipped_perm_args {
        locked.push("launch.permission_args");
    }
    if desired.approval != baseline.approval && desired.approval != resolved_shipped.approval {
        locked.push("approval");
    }
    if desired.instructions != baseline.instructions
        && desired.instructions != resolved_shipped.instructions
    {
        locked.push("instructions");
    }
    if desired.version_variants != baseline.version_variants
        && desired.version_variants != resolved_shipped.version_variants
    {
        locked.push("version_variants");
    }
    let d_models = desired.models.as_ref();
    let b_models = baseline.models.as_ref();
    let s_models = resolved_shipped.models.as_ref();
    if d_models.and_then(|m| m.list.as_ref()) != b_models.and_then(|m| m.list.as_ref())
        && d_models.and_then(|m| m.list.as_ref()) != s_models.and_then(|m| m.list.as_ref())
    {
        locked.push("models.list");
    }
    let d_items = d_models.map(|m| m.items.as_slice()).unwrap_or(&[]);
    let b_items = b_models.map(|m| m.items.as_slice()).unwrap_or(&[]);
    let s_items = s_models.map(|m| m.items.as_slice()).unwrap_or(&[]);
    if d_items != b_items && d_items != s_items {
        locked.push("models.items");
    }
    let d_allow = d_models.is_some_and(|m| m.allow_custom);
    let b_allow = b_models.is_some_and(|m| m.allow_custom);
    let s_allow = s_models.is_some_and(|m| m.allow_custom);
    if d_allow != b_allow && d_allow != s_allow {
        locked.push("models.allow_custom");
    }
    let d_cfg_env = desired
        .launch
        .as_ref()
        .map(|l| l.config_dir_env.as_str())
        .unwrap_or("");
    let b_cfg_env = baseline
        .launch
        .as_ref()
        .map(|l| l.config_dir_env.as_str())
        .unwrap_or("");
    let s_cfg_env = resolved_shipped
        .launch
        .as_ref()
        .map(|l| l.config_dir_env.as_str())
        .unwrap_or("");
    if !d_cfg_env.is_empty() && d_cfg_env != b_cfg_env && d_cfg_env != s_cfg_env {
        locked.push("launch.config_dir_env");
    }
    let d_headless = desired.launch.as_ref().and_then(|l| l.headless.as_ref());
    let b_headless = baseline.launch.as_ref().and_then(|l| l.headless.as_ref());
    let s_headless = resolved_shipped
        .launch
        .as_ref()
        .and_then(|l| l.headless.as_ref());
    if d_headless != b_headless && d_headless != s_headless {
        locked.push("launch.headless");
    }
    locked
}

/// Whether a definition is reached over ACP (`connection: acp`). Such a
/// provider is never started as a terminal session.
pub fn connects_over_acp(def: &Definition) -> bool {
    matches!(def.connection.as_str(), "acp")
}

/// Why only a person may drive this provider: `ACP_HUMAN_ONLY` for one reached
/// over ACP, `HUMAN_ONLY` for a terminal provider declared `human_only`, else
/// `None`.
pub fn human_only_reason(def: &Definition) -> Option<&'static str> {
    if connects_over_acp(def) {
        Some(ACP_HUMAN_ONLY)
    } else if def.human_only {
        Some(HUMAN_ONLY)
    } else {
        None
    }
}

/// Whether a provider may be driven by an automated path (a child, a relay, a
/// routine, a board, a handoff, an automatic approval or retry, input from the
/// Hub). Only a PTY provider that is not declared `human_only` may.
pub fn automation_allowed(def: &Definition) -> bool {
    human_only_reason(def).is_none()
}

/// Why the Hub may not open a conversation of this provider for board work
/// with no person at the screen (`AcpSessions::open_for_board`).
pub const BOARD_RUN_NOT_MARKED: &str = "the Hub opens a conversation for board work with no person at the screen only for an AI reached over ACP that the person marked unattended_board_runs on the dashboard";

/// Why a marked provider is not opened for board work right now.
pub const BOARD_RUN_OFF: &str = "this AI is turned off or has no launch command";

/// `None` when the Hub may open a conversation of this provider for work the
/// board's owner handed over, with no person at the screen: an ACP provider
/// the person added and marked `unattended_board_runs`, not `human_only`,
/// enabled and with a launch command. This is the one exception to
/// [`ACP_HUMAN_ONLY`], and it covers only that opening and its first prompt:
/// [`human_only_reason`] and [`automation_refusal`] do not change, so every
/// other automated path keeps refusing the provider.
pub fn board_run_refusal(def: &Definition) -> Option<&'static str> {
    if !connects_over_acp(def)
        || !def.unattended_board_runs
        || def.human_only
        || BUILTIN_PROVIDER_IDS.contains(&def.id.as_str())
    {
        return Some(BOARD_RUN_NOT_MARKED);
    }
    if !def.enabled.unwrap_or(true) || def.launch.is_none() {
        return Some(BOARD_RUN_OFF);
    }
    None
}

/// [`board_run_refusal`] for `id` in the running registry; an id nobody
/// declares is refused.
pub fn board_run_refusal_for(id: &str) -> Option<&'static str> {
    with_declared(id, board_run_refusal).unwrap_or(Some(BOARD_RUN_NOT_MARKED))
}

/// The providers a session can be handed to: enabled PTY providers with a
/// `launch` definition that are not `human_only`, ordered by
/// `presentation.handoff_order` (0 = after the others, registry order kept
/// among equals).
pub fn handoff_candidates_of(defs: &[Definition]) -> Vec<String> {
    let mut list: Vec<(usize, &Definition)> = defs
        .iter()
        .enumerate()
        .filter(|(_, d)| d.enabled.unwrap_or(true) && d.launch.is_some() && automation_allowed(d))
        .collect();
    let rank = |d: &Definition| {
        d.presentation
            .as_ref()
            .map(|p| p.handoff_order)
            .filter(|o| *o > 0)
            .unwrap_or(i64::MAX)
    };
    list.sort_by_key(|(index, d)| (rank(d), *index));
    list.into_iter().map(|(_, d)| d.id.clone()).collect()
}

pub fn handoff_candidates() -> Vec<String> {
    handoff_candidates_of(&declared_all())
}

/// Whether a routine (scheduled run) may use this provider: an enabled PTY
/// provider that has a `launch` definition, is not `human_only`, and does not
/// opt out.
pub fn routines_allowed(def: &Definition) -> bool {
    automation_allowed(def)
        && def.enabled.unwrap_or(true)
        && def.launch.is_some()
        && def
            .routines
            .as_ref()
            .and_then(|r| r.enabled)
            .unwrap_or(true)
}

/// How a routine run is judged complete: `marker` (default) or `native_or_marker`.
pub fn completion_mode(def: &Definition) -> &str {
    match def.routines.as_ref().map(|r| r.completion_mode.as_str()) {
        Some(mode) if !mode.is_empty() => mode,
        _ => "marker",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::registry::{default_adapters, embedded_definitions};
    use crate::profile::validation::validate_definition;
    use crate::proto::provider::Layers;

    #[test]
    fn every_builtin_has_a_declaration_file_that_parses_and_validates() {
        let declared = builtin_declarations();
        for id in BUILTIN_PROVIDER_IDS {
            let def = declared
                .get(*id)
                .unwrap_or_else(|| panic!("declaration file of {id} missing or unparsable"));
            assert_eq!(def.id, *id);
        }
        assert_eq!(declared.len(), BUILTIN_PROVIDER_IDS.len());
    }

    #[test]
    fn a_declaration_merged_into_its_manifest_has_no_validation_error() {
        let declared = builtin_declarations();
        for manifest in embedded_definitions().unwrap() {
            let merged = resolve(&manifest, declared.get(&manifest.id));
            let raw = serde_json::to_vec(&merged).unwrap();
            let (_, diagnostics) = validate_definition(&raw, &default_adapters()).unwrap();
            let errors: Vec<_> = diagnostics
                .iter()
                .filter(|d| d.severity.as_str() == "error")
                .map(|d| format!("{}: {} {}", merged.id, d.field, d.message))
                .collect();
            assert!(errors.is_empty(), "{errors:?}");
        }
    }

    #[test]
    fn a_transcript_declaration_is_checked_before_a_definition_is_accepted() {
        let errors = |transcript: &str| -> Vec<String> {
            let raw = format!(
                r#"{{"schema_version":1,"id":"synthetic-tool","display_name":"Synthetic","launch":{{"executable":"synthetic"}},"transcript":{transcript}}}"#
            );
            let (_, diagnostics) =
                validate_definition(raw.as_bytes(), &default_adapters()).unwrap();
            diagnostics
                .iter()
                .filter(|d| d.severity.as_str() == "error")
                .map(|d| d.field.clone())
                .collect()
        };
        let good = r#"{"root":"{env:SYNTH_APPDATA}/t","find":["index"],"index":{"file":"{env:SYNTH_APPDATA}/s.db","table":"sessions","id_column":"id","cwd_column":"cwd","time_column":"at"},"reader":{"format":"json","messages":"steps","role_key":"source","text_key":"message","roles":{"user":"user"}}}"#;
        assert!(errors(good).is_empty(), "{:?}", errors(good));
        assert!(!errors(r#"{"root":"/absolute/t","find":["session_id"]}"#).is_empty());
        assert!(!errors(r#"{"root":"{home}/t"}"#).is_empty());
        assert!(!errors(r#"{"root":"{home}/t","find":["guess"]}"#).is_empty());
        assert!(!errors(r#"{"root":"{home}/t","find":["index"],"index":{"file":"{home}/s","table":"a b","id_column":"id","cwd_column":"c","time_column":"t"}}"#).is_empty());
        assert!(!errors(r#"{"root":"{home}/t","find":["session_id"],"reader":{"format":"json","messages":"m","role_key":"r","text_key":"t","roles":{"x":"system"}}}"#).is_empty());
        assert!(!errors(r#"{"file":"{home}/a.db","reader":{"format":"jsonl","role_key":"r","text_key":"t","roles":{"u":"user"}}}"#).is_empty());
        // A shared store with a known layout, and a default for an unset variable.
        let store = r#"{"file":"{env:SYNTH_DATA}/t/s.db","file_fallback":"{home}/.local/share/t/s.db","reader":{"format":"opencode_sqlite"}}"#;
        assert!(errors(store).is_empty(), "{:?}", errors(store));
        assert!(
            !errors(
                r#"{"root":"{home}/t","find":["session_id"],"reader":{"format":"opencode_sqlite"}}"#
            )
            .is_empty()
        );
        assert!(
            !errors(
                r#"{"file":"{home}/a.db","reader":{"format":"opencode_sqlite","role_key":"r"}}"#
            )
            .is_empty()
        );
        assert!(
            !errors(r#"{"root":"{home}/t","find":["session_id"],"file_fallback":"{home}/a.db"}"#)
                .is_empty()
        );
        assert!(!errors(r#"{"file":"{home}/a.db","file_fallback":"/absolute/a.db"}"#).is_empty());
    }

    #[test]
    fn an_approval_declaration_is_checked_before_a_definition_is_accepted() {
        let errors = |approval: &str| -> Vec<String> {
            let raw = format!(
                r#"{{"schema_version":1,"id":"synthetic-tool","display_name":"Synthetic","launch":{{"executable":"synthetic"}},"approval":{approval}}}"#
            );
            let (_, diagnostics) =
                validate_definition(raw.as_bytes(), &default_adapters()).unwrap();
            diagnostics
                .iter()
                .filter(|d| d.severity.as_str() == "error")
                .map(|d| d.field.clone())
                .collect()
        };
        let good = r#"{"line_extras":["key_lines"],"keys":[{"keys":["y"],"num":1},{"keys":["esc"],"num":2,"send":"\u001b"}],"hint_phrases":["needs approval"],"shortcut_kind":true}"#;
        assert!(errors(good).is_empty(), "{:?}", errors(good));
        assert!(!errors(r#"{"style":"wizard"}"#).is_empty());
        assert!(!errors(r#"{"style":"buttons"}"#).is_empty());
        assert!(!errors(r#"{"line_extras":["regex"]}"#).is_empty());
        assert!(!errors(r#"{"keys":[{"keys":[],"num":1}]}"#).is_empty());
        assert!(!errors(r#"{"keys":[{"keys":["(y)"],"num":1}]}"#).is_empty());
        assert!(!errors(r#"{"keys":[{"keys":["y"],"num":99}]}"#).is_empty());
        assert!(!errors(r#"{"buttons":[{"line_all":[],"labels":["a"]}]}"#).is_empty());
        assert!(!errors(r#"{"suppress_screens":[{}]}"#).is_empty());
    }

    #[test]
    fn declarations_never_touch_the_fixed_manifest_fields() {
        // The oracle revision hashes the manifests; a declaration must only add
        // the declarative sections and must not redefine the launch contract.
        for (id, def) in builtin_declarations() {
            assert!(
                def.launch.as_ref().is_none_or(|l| {
                    l.executable.is_empty()
                        && l.args.is_empty()
                        && l.model_args.is_empty()
                        && l.headless.is_none()
                }),
                "{id}: launch contract belongs to the manifest"
            );
            assert!(
                def.adapters == AdapterRefs::default(),
                "{id}: adapters belong to the manifest"
            );
        }
    }

    #[test]
    fn a_provider_own_section_wins_and_an_empty_one_falls_back() {
        let mut builtin = Definition {
            id: "x".into(),
            ..Default::default()
        };
        builtin.links = Some(LinksDefinition {
            usage_url: "https://example.com/builtin".into(),
        });
        builtin.login = Some(LoginDefinition {
            args: vec!["login".into()],
        });
        let mut own = Definition {
            id: "x".into(),
            ..Default::default()
        };
        own.links = Some(LinksDefinition {
            usage_url: "https://example.com/own".into(),
        });
        let merged = resolve(&own, Some(&builtin));
        assert_eq!(merged.links.unwrap().usage_url, "https://example.com/own");
        assert_eq!(merged.login.unwrap().args, vec!["login".to_owned()]);
        // The merge never edits the input, so the registry revision is stable.
        assert!(own.login.is_none());
    }

    #[test]
    fn only_a_pty_provider_may_be_automated() {
        let mut def = Definition::default();
        assert!(automation_allowed(&def));
        def.connection = "pty".into();
        assert!(automation_allowed(&def));
        def.connection = "acp".into();
        assert!(!automation_allowed(&def));
    }

    /// The two questions are separate: "reached over ACP" (never a terminal
    /// session) and "driven by a person only" (ACP, or a terminal provider
    /// declared `human_only`). Each keeps its own reason.
    #[test]
    fn a_human_only_terminal_provider_is_person_only_but_not_acp() {
        let mut def = Definition {
            id: "synthetic-person".into(),
            human_only: true,
            launch: Some(LaunchDefinition::default()),
            ..Default::default()
        };
        assert!(!connects_over_acp(&def));
        assert!(!automation_allowed(&def));
        assert_eq!(human_only_reason(&def), Some(HUMAN_ONLY));
        assert!(!routines_allowed(&def));
        assert!(!handoff_candidates_of(std::slice::from_ref(&def)).contains(&def.id));
        def.connection = "acp".into();
        assert!(connects_over_acp(&def));
        assert_eq!(human_only_reason(&def), Some(ACP_HUMAN_ONLY));
        def.connection = String::new();
        def.human_only = false;
        assert_eq!(human_only_reason(&def), None);
        assert!(routines_allowed(&def));
        assert!(!HUMAN_ONLY.contains("ACP") && !HUMAN_ONLY_DASHBOARD.contains("ACP"));
    }

    /// The id lookups read the running registry: a registered `human_only`
    /// terminal provider is person-only and keeps its project rules file; an
    /// ACP one is both; a plain registered one is neither.
    #[test]
    fn id_lookups_tell_a_human_only_terminal_provider_from_an_acp_one() {
        let definition = |id: &str| Definition {
            schema_version: 1,
            id: id.into(),
            display_name: "Synthetic".into(),
            launch: Some(LaunchDefinition {
                executable: format!("{id}-bin"),
                ..Default::default()
            }),
            instructions: Some(InstructionsDefinition {
                rules_file: "AGENTS.md".into(),
            }),
            ..Default::default()
        };
        let person = Definition {
            human_only: true,
            ..definition("synthetic-person")
        };
        let acp = Definition {
            connection: "acp".into(),
            ..definition("synthetic-acp")
        };
        let plain = definition("synthetic-plain");
        let _guard = install_test_registry(crate::profile::registry::Registry::build(
            Layers {
                embedded: Some(embedded_definitions().unwrap()),
                user: Some(vec![person, acp, plain]),
                ..Default::default()
            },
            &default_adapters(),
        ));
        assert!(is_human_only("synthetic-person") && !is_acp("synthetic-person"));
        assert!(is_human_only_terminal("synthetic-person"));
        assert_eq!(automation_refusal("synthetic-person"), Some(HUMAN_ONLY));
        assert_eq!(acp_refusal("synthetic-person"), None);
        assert_eq!(
            project_rules_file("synthetic-person").as_deref(),
            Some("AGENTS.md")
        );
        assert!(is_human_only("synthetic-acp") && is_acp("synthetic-acp"));
        assert!(!is_human_only_terminal("synthetic-acp"));
        assert_eq!(automation_refusal("synthetic-acp"), Some(ACP_HUMAN_ONLY));
        assert_eq!(acp_refusal("synthetic-acp"), Some(ACP_HUMAN_ONLY));
        assert_eq!(project_rules_file("synthetic-acp"), None);
        assert!(!is_human_only("synthetic-plain") && !is_acp("synthetic-plain"));
        assert_eq!(automation_refusal("synthetic-plain"), None);
        let candidates = handoff_candidates();
        assert!(candidates.contains(&"synthetic-plain".to_string()));
        assert!(!candidates.contains(&"synthetic-person".to_string()));
        assert!(!candidates.contains(&"synthetic-acp".to_string()));
    }

    /// `unattended_board_runs` opens one door only: the Hub may open the marked
    /// ACP provider for board work. Every other automated path still refuses it
    /// with the same reason as before, and nothing else can pass the door.
    #[test]
    fn the_board_run_mark_opens_only_the_board_door_of_a_marked_acp_provider() {
        let definition = |id: &str| Definition {
            schema_version: 1,
            id: id.into(),
            display_name: "Synthetic".into(),
            launch: Some(LaunchDefinition {
                executable: format!("{id}-bin"),
                ..Default::default()
            }),
            ..Default::default()
        };
        let marked = Definition {
            connection: "acp".into(),
            unattended_board_runs: true,
            ..definition("synthetic-board")
        };
        let unmarked = Definition {
            connection: "acp".into(),
            ..definition("synthetic-acp")
        };
        let terminal = Definition {
            unattended_board_runs: true,
            ..definition("synthetic-terminal")
        };
        let off = Definition {
            enabled: Some(false),
            ..marked.clone()
        };
        assert_eq!(board_run_refusal(&marked), None);
        assert_eq!(board_run_refusal(&unmarked), Some(BOARD_RUN_NOT_MARKED));
        assert_eq!(board_run_refusal(&terminal), Some(BOARD_RUN_NOT_MARKED));
        assert_eq!(board_run_refusal(&off), Some(BOARD_RUN_OFF));
        let person = Definition {
            human_only: true,
            ..marked.clone()
        };
        assert_eq!(board_run_refusal(&person), Some(BOARD_RUN_NOT_MARKED));
        let no_launch = Definition {
            launch: None,
            ..marked.clone()
        };
        assert_eq!(board_run_refusal(&no_launch), Some(BOARD_RUN_OFF));
        // The mark changes nothing for the other automated paths.
        assert_eq!(human_only_reason(&marked), Some(ACP_HUMAN_ONLY));
        assert!(!automation_allowed(&marked));
        assert!(!handoff_candidates_of(std::slice::from_ref(&marked)).contains(&marked.id));
        // A built-in id never carries it, even through an override.
        for id in BUILTIN_PROVIDER_IDS.iter().copied() {
            let builtin = builtin(id).unwrap();
            let own = Definition {
                connection: "acp".into(),
                unattended_board_runs: true,
                ..definition(id)
            };
            let merged = resolve(&own, Some(&builtin));
            assert!(!merged.unattended_board_runs, "{id}");
            assert_eq!(
                board_run_refusal(&merged),
                Some(BOARD_RUN_NOT_MARKED),
                "{id}"
            );
            assert_eq!(board_run_refusal(&own), Some(BOARD_RUN_NOT_MARKED), "{id}");
        }
        let _guard = install_test_registry(crate::profile::registry::Registry::build(
            Layers {
                embedded: Some(embedded_definitions().unwrap()),
                user: Some(vec![marked, unmarked]),
                ..Default::default()
            },
            &default_adapters(),
        ));
        assert_eq!(board_run_refusal_for("synthetic-board"), None);
        assert_eq!(automation_refusal("synthetic-board"), Some(ACP_HUMAN_ONLY));
        assert_eq!(acp_refusal("synthetic-board"), Some(ACP_HUMAN_ONLY));
        assert_eq!(
            board_run_refusal_for("synthetic-acp"),
            Some(BOARD_RUN_NOT_MARKED)
        );
        assert_eq!(
            board_run_refusal_for("no-such-provider"),
            Some(BOARD_RUN_NOT_MARKED)
        );
    }

    /// Subscription profiles: an added AI CLI has them once its definition
    /// names the variable for its config directory (the person's choice); one
    /// that names none has none, and a built-in keeps its shipped variable even
    /// when an override names another. Folder trust stays with the built-ins.
    #[test]
    fn an_added_ai_cli_names_its_profile_folder_variable() {
        let definition = |id: &str, env: &str| Definition {
            schema_version: 1,
            id: id.into(),
            display_name: "Synthetic".into(),
            launch: Some(LaunchDefinition {
                executable: format!("{id}-bin"),
                config_dir_env: env.into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let mut copilot = builtin("copilot").unwrap();
        copilot.launch.as_mut().unwrap().config_dir_env = "SYNTHETIC_COPILOT_HOME".into();
        let _guard = install_test_registry(crate::profile::registry::Registry::build(
            Layers {
                embedded: Some(embedded_definitions().unwrap()),
                user: Some(vec![
                    definition("synthetic-named", "SYNTHETIC_HOME"),
                    definition("synthetic-unnamed", ""),
                ]),
                overrides: Some(vec![copilot]),
                ..Default::default()
            },
            &default_adapters(),
        ));
        assert_eq!(
            subscription_config_dir_env("synthetic-named").as_deref(),
            Some("SYNTHETIC_HOME")
        );
        assert_eq!(
            registered_config_dir_env("synthetic-named").as_deref(),
            Some("SYNTHETIC_HOME")
        );
        assert!(builtin_config_dir_env("synthetic-named").is_none());
        assert!(subscription_config_dir_env("synthetic-unnamed").is_none());
        assert!(subscription_config_dir_env("synthetic-absent").is_none());
        assert!(subscription_config_dir_env("shell").is_none());
        assert!(subscription_config_dir_env("copilot").is_none());
        assert!(registered_config_dir_env("copilot").is_none());
        assert_eq!(
            subscription_config_dir_env("claude").as_deref(),
            Some("CLAUDE_CONFIG_DIR")
        );
    }

    /// A built-in keeps its shipped connection and is never turned person-only
    /// by an override (that would also shut every automated path to it).
    #[test]
    fn an_override_cannot_make_a_builtin_human_only() {
        for id in BUILTIN_PROVIDER_IDS {
            let shipped = builtin(id).unwrap();
            let own = Definition {
                human_only: true,
                ..shipped.clone()
            };
            assert!(!resolve(&own, Some(&shipped)).human_only, "{id}");
        }
    }

    #[test]
    fn a_human_only_definition_declares_nothing_that_runs_it_without_a_person() {
        let adapters = default_adapters();
        let base = r#"{"schema_version":1,"id":"synthetic-person","display_name":"Synthetic","human_only":true"#;
        let errors = |fragment: &str| -> Vec<String> {
            let raw = format!("{base}{fragment}}}");
            let (_, diagnostics) = validate_definition(raw.as_bytes(), &adapters).unwrap();
            diagnostics
                .iter()
                .filter(|d| d.severity.as_str() == "error")
                .map(|d| d.field.clone())
                .collect()
        };
        let good = [
            r#","launch":{"executable":"synthetic-person-bin","model_args":["--model","{model}"]}"#,
            r#","launch":{"executable":"synthetic-person-bin"},"routines":{"enabled":false}"#,
            r#","launch":{"executable":"synthetic-person-bin"},"permissions":{"choices":["default"]},"instructions":{"rules_file":"AGENTS.md"}"#,
            r#","launch":{"executable":"synthetic-person-bin","permission_args":{"auto":["--auto"]}}"#,
            r#","launch":{"executable":"synthetic-person-bin"},"permissions":{"modes":{"auto":["--mode","auto"],"bypassPermissions":["--dangerously-skip-permissions"]},"choices":["default","auto","bypassPermissions"]}"#,
            r#","launch":{"executable":"synthetic-person-bin"},"permissions":{"allowed_tools_args":["--allow","{tools}"]}"#,
        ];
        for fragment in good {
            assert!(
                errors(fragment).is_empty(),
                "{fragment}: {:?}",
                errors(fragment)
            );
        }
        let bad = [
            (
                r#","launch":{"executable":"synthetic-person-bin","headless":{"args":["-p"]}}"#,
                "launch.headless",
            ),
            (
                r#","launch":{"executable":"synthetic-person-bin"},"routines":{"enabled":true}"#,
                "routines",
            ),
            (
                r#","launch":{"executable":"synthetic-person-bin"},"routines":{"completion_mode":"marker"}"#,
                "routines",
            ),
        ];
        for (fragment, field) in bad {
            assert!(
                errors(fragment).iter().any(|f| f == field),
                "{fragment}: {:?}",
                errors(fragment)
            );
        }
        // Without `human_only`, the same declarations stay accepted.
        let raw = r#"{"schema_version":1,"id":"synthetic-plain","display_name":"Synthetic","launch":{"executable":"synthetic-plain-bin"},"permissions":{"modes":{"auto":["--mode","auto"]}},"routines":{"enabled":true}}"#;
        let (def, diagnostics) = validate_definition(raw.as_bytes(), &adapters).unwrap();
        assert!(
            diagnostics.iter().all(|d| d.severity.as_str() != "error"),
            "{:?}",
            diagnostics.iter().map(|d| &d.message).collect::<Vec<_>>()
        );
        assert!(!def.human_only);
        // The field reads back from a definition file.
        let raw = format!(r#"{base},"launch":{{"executable":"synthetic-person-bin"}}}}"#);
        let (def, _) = validate_definition(raw.as_bytes(), &adapters).unwrap();
        assert!(def.human_only && !automation_allowed(&def));
    }

    #[test]
    fn a_definition_without_declarations_serializes_as_before() {
        // No new key may appear for a definition that does not use them, or the
        // Go oracle hash of every existing definition would change.
        for manifest in embedded_definitions().unwrap() {
            let value = serde_json::to_value(&manifest).unwrap();
            let object = value.as_object().unwrap();
            for key in [
                "connection",
                "human_only",
                "unattended_board_runs",
                "slash_commands",
                "permissions",
                "login",
                "links",
                "input",
                "routines",
                "screen",
                "transcript",
                "approval",
                "instructions",
                "version_variants",
            ] {
                assert!(!object.contains_key(key), "{}: {key}", manifest.id);
            }
        }
    }

    /// The older spellings a registered definition may still carry (0.11.1's
    /// `launch.permission_args` and `capabilities.slash_suggestion_popup`) read
    /// as the same declarations as `permissions` and `input.slash_submit`.
    #[test]
    fn older_spellings_fold_into_the_declarations() {
        let raw = br#"{"schema_version":1,"id":"demo","display_name":"Demo","launch":{"executable":"demo","permission_args":{"bypassPermissions":["--yolo"],"acceptEdits":["--edits"]}},"capabilities":{"slash_suggestion_popup":true}}"#;
        let (def, diagnostics) = validate_definition(raw, &default_adapters()).unwrap();
        assert!(
            diagnostics.iter().all(|d| d.severity.as_str() != "error"),
            "{:?}",
            diagnostics.iter().map(|d| &d.message).collect::<Vec<_>>()
        );
        let resolved = resolve(&def, None);
        let permissions = resolved.permissions.clone().unwrap();
        assert_eq!(
            permissions.choices,
            ["default", "acceptEdits", "bypassPermissions"]
        );
        assert_eq!(
            permission_args(Some(&resolved), "bypassPermissions"),
            (vec!["--yolo".to_owned()], "bypassPermissions".to_owned())
        );
        assert!(permission_args(Some(&resolved), "plan").0.is_empty());
        assert_eq!(resolved.input.unwrap().slash_submit, "paste");
        // A written declaration wins over the older spelling.
        let raw = br#"{"schema_version":1,"id":"demo","display_name":"Demo","launch":{"executable":"demo","permission_args":{"auto":["--old"]}},"permissions":{"modes":{"auto":["--new"]},"choices":["default","auto"]},"input":{"slash_submit":"once"},"capabilities":{"slash_suggestion_popup":true}}"#;
        let (def, _) = validate_definition(raw, &default_adapters()).unwrap();
        let resolved = resolve(&def, None);
        assert_eq!(
            permission_args(Some(&resolved), "auto").0,
            ["--new".to_owned()]
        );
        assert_eq!(resolved.input.unwrap().slash_submit, "once");
    }

    #[test]
    fn bad_declarations_are_refused_for_new_input() {
        let adapters = default_adapters();
        let base = r#"{"schema_version":1,"id":"demo","display_name":"Demo","launch":{"executable":"demo"}"#;
        let bad = [
            r#","connection":"web""#,
            r#","links":{"usage_url":"http://example.com"}"#,
            r#","slash_commands":{"items":[{"cmd":"help"}]}"#,
            r#","input":{"interrupt_key":"f5"}"#,
            r#","permissions":{"modes":{"auto":["--a;b"]}}"#,
            r#","screen":{"ready_markers":[""]}"#,
            r#","routines":{"completion_mode":"x"}"#,
            r#","instructions":{"rules_file":"../AGENTS.md"}"#,
            r#","instructions":{"rules_file":"docs/AGENTS.md"}"#,
            r#","instructions":{"rules_file":"C:AGENTS.md"}"#,
            r#","instructions":{"rules_file":"AGENTS.txt"}"#,
            r#","instructions":{"rules_file":".md"}"#,
        ];
        for fragment in bad {
            let raw = format!("{base}{fragment}}}");
            let (_, diagnostics) = validate_definition(raw.as_bytes(), &adapters).unwrap();
            assert!(
                diagnostics.iter().any(|d| d.severity.as_str() == "error"),
                "accepted: {fragment}"
            );
        }
        let good = format!(
            "{base}{}",
            r#","connection":"acp","links":{"usage_url":"https://example.com/usage"},"slash_commands":{"items":[{"cmd":"/help","desc":"Help"}]},"input":{"interrupt_key":"ctrl-c"},"permissions":{"modes":{"auto":["--mode","auto"]},"allowed_tools_args":["--allow","{tools}"]},"routines":{"enabled":false},"instructions":{"rules_file":"AGENTS.md"}}"#
        );
        let (def, diagnostics) = validate_definition(good.as_bytes(), &adapters).unwrap();
        assert!(
            diagnostics.iter().all(|d| d.severity.as_str() != "error"),
            "{:?}",
            diagnostics.iter().map(|d| &d.message).collect::<Vec<_>>()
        );
        assert_eq!(def.connection, "acp");
        assert!(!automation_allowed(&def));
    }

    /// How a stopped session's conversation is opened again is declared, not
    /// written in code: Claude and Codex ship theirs, the other built-ins none,
    /// an override cannot change a built-in's, and an AI CLI the person added
    /// may declare its own (naming the conversation, never auto-approving).
    #[test]
    fn opening_an_earlier_conversation_is_declared_per_provider() {
        const ID: &str = "0a0b0c0d-0e0f-4a0b-8c0d-0e0f0a0b0c0d";
        let builtins = builtin_declarations();
        let args = |id: &str| {
            crate::core_provider_launch::resume_args(
                resolve(
                    &crate::profile::registry::embedded_definitions()
                        .unwrap()
                        .into_iter()
                        .find(|d| d.id == id)
                        .unwrap(),
                    builtins.get(id),
                )
                .launch
                .as_ref(),
                ID,
            )
        };
        assert_eq!(args("claude"), Some(vec!["--resume".into(), ID.into()]));
        assert_eq!(args("codex"), Some(vec!["resume".into(), ID.into()]));
        assert_eq!(args("opencode"), Some(vec!["--session".into(), ID.into()]));
        assert_eq!(args("grok"), Some(vec!["--resume".into(), ID.into()]));
        assert_eq!(args("copilot"), Some(vec![format!("--resume={ID}")]));
        assert_eq!(args("cursor-agent"), Some(vec![format!("--resume={ID}")]));
        assert_eq!(args("command-code"), None);
        assert!(!declares_resume("command-code"));
        assert!(declares_resume("claude") && declares_resume("codex"));
        // An added CLI known by its program gets the way to continue without
        // its definition saying so; one reached over ACP does not.
        let added = |executable: &str, connection: &str| {
            resolve(
                &Definition {
                    id: "synthetic-added".into(),
                    connection: connection.into(),
                    launch: Some(LaunchDefinition {
                        executable: executable.into(),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                None,
            )
            .launch
            .unwrap()
        };
        for executable in ["agy", "C:\\synthetic\\bin\\AGY.EXE"] {
            let launch = added(executable, "");
            assert_eq!(launch.resume_args, ["--conversation", "{session_id}"]);
            assert_eq!(launch.resume_source, "antigravity_summaries");
        }
        assert!(added("agy", "acp").resume_args.is_empty());
        assert!(added("synthetic-bin", "").resume_args.is_empty());
        assert_eq!(
            resume_args("claude", ID),
            Some(vec!["--resume".into(), ID.into()])
        );
        for bad in ["", "--continue", "../x", "a b"] {
            assert_eq!(resume_args("claude", bad), None, "{bad}");
        }
        // An override of a built-in keeps what shipped.
        let mut claude = builtins.get("claude").unwrap().clone();
        claude.launch.as_mut().unwrap().resume_args = vec!["--other".into()];
        let merged = resolve(&claude, builtins.get("claude"));
        assert_eq!(
            merged.launch.unwrap().resume_args,
            vec!["--resume".to_owned(), "{session_id}".into()]
        );
        // An added AI CLI declares its own; a bad declaration is refused.
        let adapters = default_adapters();
        let base = r#"{"schema_version":1,"id":"synthetic-resume","display_name":"Synthetic","launch":{"executable":"synthetic-bin""#;
        let (def, diagnostics) = validate_definition(
            format!(r#"{base},"resume_args":["--resume","{{session_id}}"]}}}}"#).as_bytes(),
            &adapters,
        )
        .unwrap();
        assert!(
            diagnostics.iter().all(|d| d.severity.as_str() != "error"),
            "{:?}",
            diagnostics.iter().map(|d| &d.message).collect::<Vec<_>>()
        );
        assert_eq!(
            crate::core_provider_launch::resume_args(def.launch.as_ref(), ID),
            Some(vec!["--resume".into(), ID.into()])
        );
        for bad in [
            r#"["--resume"]"#,
            r#"["--resume","{model}"]"#,
            r#"["--resume","{session_id}","--yolo"]"#,
            r#"["--resume","{session_id};x"]"#,
        ] {
            let raw = format!(r#"{base},"resume_args":{bad}}}}}"#);
            let (_, diagnostics) = validate_definition(raw.as_bytes(), &adapters).unwrap();
            assert!(
                diagnostics.iter().any(|d| d.severity.as_str() == "error"),
                "accepted: {bad}"
            );
        }
    }

    /// The sample ACP definition users add with `provider add --definition`.
    /// It goes through the same validation as a user-supplied file, is an ACP
    /// provider, and is never reachable from an automated path.
    #[test]
    fn the_acp_sample_definition_validates_and_is_person_only() {
        let raw = include_str!("../../../docs/samples/acp-agent-sample.json");
        let (def, diagnostics) = validate_definition(raw.as_bytes(), &default_adapters()).unwrap();
        assert!(
            diagnostics.iter().all(|d| d.severity.as_str() != "error"),
            "{:?}",
            diagnostics.iter().map(|d| &d.message).collect::<Vec<_>>()
        );
        assert_eq!(def.connection, "acp");
        let launch = def.launch.as_ref().expect("launch");
        assert_eq!(launch.executable, "agy");
        assert_eq!(launch.args, vec!["acp".to_string()]);
        assert!(
            launch.headless.is_none(),
            "an ACP sample has no headless mode"
        );
        assert!(!automation_allowed(&def));
        assert!(!BUILTIN_PROVIDER_IDS.contains(&def.id.as_str()));
    }

    /// The sample of an ACP agent marked for board work. It goes through the
    /// same validation as a user-supplied file, may be opened for board work,
    /// and stays out of every other automated path.
    #[test]
    fn the_board_agent_sample_validates_and_opens_only_the_board_door() {
        let raw = include_str!("../../../docs/samples/board-agent-acp-sample.json");
        let (def, diagnostics) = validate_definition(raw.as_bytes(), &default_adapters()).unwrap();
        assert!(
            diagnostics.iter().all(|d| d.severity.as_str() != "error"),
            "{:?}",
            diagnostics.iter().map(|d| &d.message).collect::<Vec<_>>()
        );
        assert!(connects_over_acp(&def) && def.unattended_board_runs);
        assert_eq!(board_run_refusal(&def), None);
        assert_eq!(human_only_reason(&def), Some(ACP_HUMAN_ONLY));
        assert!(!automation_allowed(&def));
        assert!(!BUILTIN_PROVIDER_IDS.contains(&def.id.as_str()));
        // The mark on anything but an ACP definition the person added is refused.
        for (raw, field) in [
            (
                r#"{"schema_version":1,"id":"board-terminal","display_name":"T","unattended_board_runs":true,"launch":{"executable":"t"}}"#,
                "unattended_board_runs",
            ),
            (
                r#"{"schema_version":1,"id":"board-person","display_name":"P","connection":"acp","human_only":true,"unattended_board_runs":true,"launch":{"executable":"p"}}"#,
                "unattended_board_runs",
            ),
        ] {
            let (_, diagnostics) =
                validate_definition(raw.as_bytes(), &default_adapters()).unwrap();
            assert!(
                diagnostics
                    .iter()
                    .any(|d| d.severity.as_str() == "error" && d.field == field),
                "{raw}"
            );
        }
    }

    /// The sample terminal definition of the same CLI (`agy` in a terminal
    /// session). It goes through the same validation as a user-supplied file,
    /// is a person-only terminal provider (not ACP), declares nothing that runs
    /// it without a person, and takes an id of its own next to the ACP sample.
    #[test]
    fn the_terminal_sample_definition_validates_and_is_person_only() {
        let raw = include_str!("../../../docs/samples/antigravity-terminal-sample.json");
        let (def, diagnostics) = validate_definition(raw.as_bytes(), &default_adapters()).unwrap();
        assert!(
            diagnostics.iter().all(|d| d.severity.as_str() != "error"),
            "{:?}",
            diagnostics.iter().map(|d| &d.message).collect::<Vec<_>>()
        );
        assert!(def.human_only && !connects_over_acp(&def));
        assert_eq!(human_only_reason(&def), Some(HUMAN_ONLY));
        assert!(!automation_allowed(&def) && !routines_allowed(&def));
        assert!(!handoff_candidates_of(std::slice::from_ref(&def)).contains(&def.id));
        let launch = def.launch.as_ref().expect("launch");
        assert_eq!(launch.executable, "agy");
        assert!(launch.args.is_empty());
        assert_eq!(launch.model_args, ["--model", "{model}"]);
        assert_eq!(launch.effort_args, ["--effort", "{effort}"]);
        assert_eq!(
            launch.effort_levels,
            ["low", "medium", "high", "xhigh", "max"]
        );
        assert!(launch.headless.is_none() && launch.permission_args.is_empty());
        // The person types the model name (`agy models` lists them); the
        // sample names none, so the dashboard's field takes any name.
        let models = def.models.as_ref().expect("models");
        assert!(models.allow_custom && models.items.is_empty() && models.list.is_none());
        let permissions = def.permissions.as_ref().expect("permissions");
        assert_eq!(
            permissions.choices,
            [
                "default",
                "plan",
                "acceptEdits",
                "auto",
                "bypassPermissions"
            ]
        );
        assert_eq!(permission_args(Some(&def), "plan").0, ["--mode", "plan"]);
        assert_eq!(
            permission_args(Some(&def), "acceptEdits").0,
            ["--mode", "accept-edits"]
        );
        assert_eq!(permission_args(Some(&def), "auto").0, ["--mode", "auto"]);
        assert_eq!(
            permission_args(Some(&def), "bypassPermissions").0,
            ["--dangerously-skip-permissions"]
        );
        assert!(def.routines.is_none());
        assert!(def.version_variants.is_empty());
        let update = def.update.as_ref().expect("opt-in dashboard update");
        assert_eq!(update.enabled, Some(false));
        assert_eq!(update.args, ["update"]);
        assert!(!crate::update::plan::dashboard_maintenance_enabled(&def));
        let mut opted_in = def.clone();
        opted_in.update.as_mut().unwrap().enabled = Some(true);
        assert!(crate::update::plan::dashboard_maintenance_enabled(
            &opted_in
        ));
        assert_eq!(human_only_reason(&opted_in), Some(HUMAN_ONLY));
        assert_eq!(
            def.instructions.as_ref().map(|i| i.rules_file.as_str()),
            Some("AGENTS.md")
        );
        assert_eq!(human_only_launch_refusal(&def, &[] as &[&str]), None);
        assert_eq!(
            human_only_launch_refusal(&def, &["--dangerously-skip-permissions"]),
            None
        );
        assert!(!BUILTIN_PROVIDER_IDS.contains(&def.id.as_str()));
        let acp: Definition =
            serde_json::from_str(include_str!("../../../docs/samples/acp-agent-sample.json"))
                .unwrap();
        assert_ne!(def.id, acp.id);
    }

    /// A flag that approves every tool call is found written alone or as
    /// `flag=value`, never inside another word; ACP launches refuse it, while
    /// terminal `human_only` and ordinary providers allow interactive mode
    /// choices chosen by the person.
    #[test]
    fn an_auto_approve_flag_refuses_only_an_acp_launch() {
        let flag = AUTO_APPROVE_ARGS[0];
        assert_eq!(auto_approve_arg(&["--model", "m", flag]), Some(flag));
        assert_eq!(auto_approve_arg(&[format!("{flag}=true")]), Some(flag));
        assert_eq!(auto_approve_arg(&[format!("{flag}x")]), None);
        assert_eq!(auto_approve_arg(&["--model", "m"]), None);
        let mut def = Definition {
            id: "synthetic-person".into(),
            connection: "acp".into(),
            launch: Some(LaunchDefinition {
                executable: "synthetic-person-bin".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(human_only_launch_refusal(&def, &[] as &[&str]), None);
        assert_eq!(
            human_only_launch_refusal(&def, &[flag]),
            Some(HUMAN_ONLY_AUTO_APPROVE)
        );
        def.launch.as_mut().unwrap().args = vec![format!("{flag}=1")];
        assert_eq!(
            human_only_launch_refusal(&def, &[] as &[&str]),
            Some(HUMAN_ONLY_AUTO_APPROVE)
        );
        def.connection.clear();
        def.human_only = true;
        assert_eq!(human_only_launch_refusal(&def, &[flag]), None);
        def.human_only = false;
        assert_eq!(human_only_launch_refusal(&def, &[flag]), None);
    }

    /// Audit 2026-12-18 M3: the full-access arguments every bundled provider
    /// passes count as auto-approve (the risk confirmation of an added AI CLI,
    /// its validation, the ACP refusal and the add dialog all read the same
    /// list), and their milder modes do not.
    #[test]
    fn every_bundled_full_access_argument_counts_as_auto_approve() {
        let mut declared = 0;
        for id in BUILTIN_PROVIDER_IDS {
            let def = builtin(id).unwrap();
            let (args, applied) = permission_args(Some(&def), "bypassPermissions");
            if applied.is_empty() {
                continue;
            }
            declared += 1;
            assert!(auto_approve_arg(&args).is_some(), "{id}: {args:?}");
            for mode in ["default", "plan", "acceptEdits", "dontAsk"] {
                let (args, _) = permission_args(Some(&def), mode);
                assert_eq!(auto_approve_arg(&args), None, "{id} {mode}: {args:?}");
            }
        }
        // Claude Code, Grok, Copilot, Cursor Agent, OpenCode, Command Code.
        assert_eq!(declared, 6);
        // Codex takes full access through its own flags (`wrapper/launch.rs`),
        // or the one that skips both.
        for args in [
            vec![
                "--sandbox",
                "danger-full-access",
                "--ask-for-approval",
                "never",
            ],
            vec!["--sandbox=danger-full-access"],
            vec!["--dangerously-bypass-approvals-and-sandbox"],
        ] {
            assert!(auto_approve_arg(&args).is_some(), "{args:?}");
        }
        assert_eq!(
            auto_approve_arg(&[
                "--sandbox",
                "workspace-write",
                "--ask-for-approval",
                "never"
            ]),
            None
        );
        // A flag is a whole argument, not part of another word or a value.
        for args in [
            vec!["--autopilot"],
            vec!["--auto-accept"],
            vec!["--force-color"],
            vec!["--allow-all-paths-x"],
            vec!["--model", "--yolo-model"],
            vec!["--permission-mode", "plan"],
            vec!["--permission-mode"],
        ] {
            assert_eq!(auto_approve_arg(&args), None, "{args:?}");
        }
        // Inside a command line a shim was wrapped into, word by word.
        assert_eq!(
            auto_approve_in_command_line(&["\"synthetic-agent.cmd\" --acp \"--yolo\""]),
            Some("--yolo")
        );
        assert_eq!(
            auto_approve_in_command_line(&[
                "synthetic-agent",
                "--permission-mode",
                "bypassPermissions"
            ]),
            Some("--permission-mode")
        );
        assert_eq!(
            auto_approve_in_command_line(&["\"synthetic-agent.cmd\" --acp --autopilot"]),
            None
        );
        for line in [
            "synthetic-agent --agent-args=--yolo",
            "synthetic-agent --args=--model,m,--force",
            "synthetic-agent ^--dangerously-skip-permissions",
            "synthetic-agent --permission-mode=bypassPermissions",
        ] {
            assert!(auto_approve_in_command_line(&[line]).is_some(), "{line}");
        }
        assert_eq!(
            auto_approve_in_command_line(&["synthetic-agent --model=auto --mode=plan"]),
            None
        );
    }

    /// The values of the per-provider tables that C2 removed from the code,
    /// copied here as they were.
    #[test]
    fn declared_values_equal_the_tables_the_code_used_to_hard_code() {
        // routine/validation.rs: only codex used `native_or_marker`.
        for id in BUILTIN_PROVIDER_IDS {
            let def = builtin(id).unwrap();
            assert!(routines_allowed(&def), "{id} must allow routines");
            let expected = if *id == "codex" {
                "native_or_marker"
            } else {
                "marker"
            };
            assert_eq!(completion_mode(&def), expected, "{id}");
        }
        // application/instruction_rules.rs: these four got the rules block in
        // the project's AGENTS.md; claude and codex keep their own files in
        // their config directory, and command-code got nothing.
        for id in BUILTIN_PROVIDER_IDS {
            let expected = matches!(*id, "copilot" | "cursor-agent" | "grok" | "opencode")
                .then(|| "AGENTS.md".to_string());
            assert_eq!(project_rules_file(id), expected, "{id}");
        }
        // slash_commands settings: one raw.githubusercontent URL per provider.
        for id in BUILTIN_PROVIDER_IDS {
            assert_eq!(
                builtin_slash_source(id),
                format!(
                    "https://raw.githubusercontent.com/ishizakahiroshi/many-ai-cli/main/resources/slash-commands/{id}.md"
                )
            );
        }
        assert_eq!(
            crate::config::SlashCmdSources::defaults().claude,
            builtin_slash_source("claude")
        );
        // slash_commands/skills.rs: codex skills start with `$`, the others `/`.
        for id in BUILTIN_PROVIDER_IDS {
            let prefix = builtin(id)
                .and_then(|d| d.slash_commands)
                .map(|s| s.skill_prefix)
                .unwrap_or_default();
            assert_eq!(prefix, if *id == "codex" { "$" } else { "" }, "{id}");
        }
        // hub/handoff_routes.rs: the order of the candidate list.
        assert_eq!(
            handoff_candidates_of(&declared_all()),
            [
                "claude",
                "codex",
                "grok",
                "copilot",
                "cursor-agent",
                "opencode",
                "command-code"
            ]
        );
    }

    #[test]
    fn a_registered_provider_is_routable_through_the_same_functions() {
        let mut def = Definition {
            id: "synthetic-cli".into(),
            launch: Some(LaunchDefinition::default()),
            ..Default::default()
        };
        assert!(routines_allowed(&def));
        assert_eq!(completion_mode(&def), "marker");
        def.routines = Some(RoutinesDefinition {
            enabled: None,
            completion_mode: "native_or_marker".into(),
        });
        assert_eq!(completion_mode(&def), "native_or_marker");
        let mut off = def.clone();
        off.routines = Some(RoutinesDefinition {
            enabled: Some(false),
            completion_mode: String::new(),
        });
        assert!(!routines_allowed(&off));
        let mut acp = def.clone();
        acp.connection = "acp".into();
        assert!(!routines_allowed(&acp));
        let mut disabled = def.clone();
        disabled.enabled = Some(false);
        assert!(!routines_allowed(&disabled));
        assert!(!routines_allowed(&Definition::default()), "no launch");
        // The handoff list: built-ins in their order, then the registered one;
        // an ACP provider is never offered.
        let mut all = declared_all();
        all.push(def);
        all.push(acp);
        let list = handoff_candidates_of(&all);
        assert_eq!(list.len(), 8);
        assert_eq!(list.last().unwrap(), "synthetic-cli");
    }

    /// The permission table of `wrapper/launch.rs` before C3, as it was.
    fn old_permission_args(provider: &str, mode: &str) -> (Vec<String>, String) {
        let strings = |v: &[&str]| -> Vec<String> { v.iter().map(|s| (*s).into()).collect() };
        let values = match (provider, mode) {
            ("claude" | "grok", "" | "default" | "bounded") => vec![],
            ("claude" | "grok", mode) => vec!["--permission-mode".into(), mode.into()],
            ("copilot", "bypassPermissions") => strings(&["--allow-all"]),
            ("copilot", "bounded") => strings(&["--no-ask-user"]),
            ("copilot", "auto") => strings(&["--autopilot"]),
            ("cursor-agent", "bypassPermissions") => strings(&["--force"]),
            ("cursor-agent", "auto") => strings(&["--auto-review"]),
            ("opencode", "bounded" | "bypassPermissions") => strings(&["--auto"]),
            ("command-code", "plan") => strings(&["--permission-mode", "plan"]),
            ("command-code", "acceptEdits" | "auto") => strings(&["--auto-accept"]),
            ("command-code", "bypassPermissions") => strings(&["--yolo"]),
            _ => vec![],
        };
        let declared = if values.is_empty() {
            String::new()
        } else {
            mode.into()
        };
        (values, declared)
    }

    #[test]
    fn launch_declarations_equal_the_tables_the_code_used_to_hard_code() {
        let modes = [
            "",
            "default",
            "bounded",
            "auto",
            "plan",
            "acceptEdits",
            "bypassPermissions",
            "dontAsk",
            "weird",
        ];
        for provider in BUILTIN_PROVIDER_IDS
            .iter()
            .chain(["shell", "synthetic"].iter())
        {
            for mode in modes {
                assert_eq!(
                    permission_args(builtin(provider).as_ref(), mode),
                    old_permission_args(provider, mode),
                    "{provider} {mode}"
                );
            }
        }
        // Allowed tools: claude `--allowedTools a b`, copilot `--allow-tool=a` each.
        let tools = vec!["Read".to_owned(), "Bash(git log *)".to_owned()];
        assert_eq!(
            allowed_tool_args(builtin("claude").as_ref(), &tools),
            ["--allowedTools", "Read", "Bash(git log *)"]
        );
        assert_eq!(
            allowed_tool_args(builtin("copilot").as_ref(), &tools),
            ["--allow-tool=Read", "--allow-tool=Bash(git log *)"]
        );
        for provider in ["codex", "grok", "opencode", "cursor-agent", "command-code"] {
            assert!(allowed_tool_args(builtin(provider).as_ref(), &tools).is_empty());
        }
        assert!(allowed_tool_args(builtin("claude").as_ref(), &[]).is_empty());
        // Login arguments and the config directory variable.
        let login = |id: &str| builtin(id).and_then(|d| d.login).map(|l| l.args);
        assert_eq!(login("claude"), Some(vec!["auth".into(), "login".into()]));
        assert_eq!(login("codex"), Some(vec!["login".into()]));
        assert_eq!(login("grok"), Some(vec!["login".into()]));
        assert_eq!(
            login("opencode"),
            Some(vec!["providers".into(), "login".into()])
        );
        for id in ["copilot", "cursor-agent", "command-code"] {
            assert_eq!(login(id), None, "{id}");
        }
        for (id, env) in [
            ("claude", Some("CLAUDE_CONFIG_DIR")),
            ("codex", Some("CODEX_HOME")),
            ("opencode", Some("XDG_DATA_HOME")),
            ("grok", Some("GROK_HOME")),
            ("copilot", None),
            ("cursor-agent", None),
            ("command-code", None),
        ] {
            assert_eq!(builtin_config_dir_env(id).as_deref(), env, "{id}");
        }
        // Model list commands (and their timeouts) of the native catalog.
        let list = |id: &str| builtin(id).and_then(|d| d.models).and_then(|m| m.list);
        let cursor = list("cursor-agent").unwrap();
        assert_eq!(
            (cursor.args, cursor.timeout_seconds),
            (vec!["--list-models".to_owned()], 15)
        );
        let grok = list("grok").unwrap();
        assert_eq!(
            (grok.args, grok.timeout_seconds),
            (vec!["models".to_owned()], 15)
        );
        let opencode = list("opencode").unwrap();
        assert_eq!(opencode.args, ["models", "opencode", "--verbose"]);
        assert_eq!(
            (opencode.timeout_seconds, opencode.refresh_args),
            (30, vec!["--refresh".to_owned()])
        );
        for id in ["claude", "codex", "copilot", "command-code"] {
            assert!(list(id).is_none(), "{id}");
        }
        // Input: only codex and opencode need the slow paste.
        for id in BUILTIN_PROVIDER_IDS {
            assert_eq!(slow_paste(id), matches!(*id, "codex" | "opencode"), "{id}");
        }
        assert!(!slow_paste("synthetic"));
        // web `shouldBypassCursorHideFilterForProvider`: grok and codex.
        // web `stopKeyForActiveSession`: grok is interrupted with Ctrl+C.
        for id in BUILTIN_PROVIDER_IDS {
            let input = builtin(id).and_then(|d| d.input).unwrap_or_default();
            assert_eq!(
                input.full_frame_cursor,
                matches!(*id, "grok" | "codex"),
                "{id}"
            );
            let expected = if *id == "grok" { "ctrl-c" } else { "" };
            assert_eq!(input.interrupt_key, expected, "{id}");
            // web `shouldSkipClearPrefix`: codex (and the shell, which is not a provider).
            assert_eq!(input.no_line_clear, *id == "codex", "{id}");
        }
        // Ready screens and the model change line.
        let marker = |id: &str| {
            builtin(id)
                .and_then(|d| d.screen)
                .map(|s| s.ready_markers)
                .unwrap_or_default()
        };
        assert_eq!(marker("claude"), ["shift+tab to cycle"]);
        assert_eq!(marker("codex"), ["Ask Codex to do anything"]);
        assert!(marker("grok").is_empty());
        let change = |id: &str| {
            builtin(id)
                .and_then(|d| d.models)
                .map(|m| (m.change_pattern, m.change_effort_suffix))
                .filter(|(pattern, _)| !pattern.is_empty())
        };
        assert_eq!(
            change("claude"),
            Some((
                r"Set model to (.+?)(?:\s*and\s*saved|[\x{276F}\x{23BF}\r\n]|$)".to_owned(),
                true
            ))
        );
        assert_eq!(
            change("codex"),
            Some((r"Model changed to ([^\r\n]+)".to_owned(), false))
        );
        assert_eq!(change("opencode"), None);
        // Attachments: claude `@path`, codex `@path` with slashes, the rest bare.
        let attach = |id: &str| {
            builtin(id)
                .and_then(|d| d.input)
                .map(|i| i.attach_format)
                .unwrap_or_default()
        };
        assert_eq!(attach("claude"), "at-path");
        assert_eq!(attach("codex"), "at-path-slash");
        for id in [
            "copilot",
            "cursor-agent",
            "opencode",
            "grok",
            "command-code",
        ] {
            assert_eq!(attach(id), "", "{id}");
        }
        // Display names come from the manifests (the launch used a fixed table).
        for (id, name) in [
            ("claude", "Claude"),
            ("codex", "Codex"),
            ("copilot", "GitHub Copilot"),
            ("cursor-agent", "Cursor Agent"),
            ("opencode", "OpenCode"),
            ("grok", "Grok Build"),
            ("command-code", "Command Code"),
        ] {
            assert_eq!(builtin(id).unwrap().display_name, name, "{id}");
        }
    }

    #[test]
    fn a_registered_provider_gets_its_launch_arguments_from_its_own_declaration() {
        let mut def = Definition {
            id: "synthetic-cli".into(),
            launch: Some(LaunchDefinition::default()),
            ..Default::default()
        };
        def.permissions = Some(PermissionsDefinition {
            modes: BTreeMap::from([
                ("auto".to_owned(), vec!["--yolo".to_owned()]),
                ("*".to_owned(), vec!["--mode={mode}".to_owned()]),
            ]),
            allowed_tools_args: vec!["--allow".into(), "{tools}".into(), "--each={tool}".into()],
            choices: vec![],
        });
        assert_eq!(
            permission_args(Some(&def), "auto"),
            (vec!["--yolo".to_owned()], "auto".to_owned())
        );
        assert_eq!(
            permission_args(Some(&def), "plan"),
            (vec!["--mode=plan".to_owned()], "plan".to_owned())
        );
        assert_eq!(permission_args(Some(&def), ""), (vec![], String::new()));
        assert_eq!(
            allowed_tool_args(Some(&def), &["a".into(), "b".into()]),
            ["--allow", "a", "b", "--each=a", "--each=b"]
        );
        // Nothing declared: no argument is invented.
        assert_eq!(permission_args(None, "auto"), (vec![], String::new()));
        assert_eq!(
            permission_args(Some(&Definition::default()), "auto"),
            (vec![], String::new())
        );
        // A launch resolves the definition's own section; an id with no built-in
        // declaration and no definition resolves to nothing.
        let resolved = resolved_for("synthetic-cli", Some(&def)).unwrap();
        assert!(resolved.permissions.is_some());
        assert!(resolved_for("synthetic-cli", None).is_none());
        assert!(builtin_config_dir_env("synthetic-cli").is_none());
    }

    /// The lists the screen used to hard-code (`web/src`), copied as they were.
    #[test]
    fn presentation_and_permission_choices_equal_what_the_screen_used_to_hard_code() {
        // spawn-approval-memory.ts PERMISSION_MODE_VALUES
        let choices = |id: &str| {
            builtin(id)
                .and_then(|d| d.permissions)
                .map(|p| p.choices)
                .unwrap_or_default()
        };
        let full = [
            "default",
            "plan",
            "acceptEdits",
            "auto",
            "bypassPermissions",
        ];
        assert_eq!(choices("claude"), full);
        assert_eq!(choices("grok"), full);
        assert_eq!(choices("copilot"), ["default", "auto", "bypassPermissions"]);
        assert_eq!(
            choices("cursor-agent"),
            ["default", "auto", "bypassPermissions"]
        );
        assert_eq!(
            choices("command-code"),
            ["default", "plan", "acceptEdits", "bypassPermissions"]
        );
        assert!(choices("codex").is_empty() && choices("opencode").is_empty());
        // provider-icon.ts letters (opencode `O` in every screen but one) and
        // session-list.ts order (ollama and lm-studio are screen-only entries at
        // 2 and 3); orchestration-roles.ts / chat-history.ts names.
        let rows = [
            ("claude", "C", 1, "Claude", "Claude Code"),
            ("codex", "X", 4, "Codex", "Codex CLI"),
            ("copilot", "P", 5, "Copilot", "GitHub Copilot"),
            ("opencode", "O", 6, "OpenCode", "OpenCode"),
            ("cursor-agent", "r", 7, "Cursor Agent", "Cursor Agent"),
            ("grok", "G", 8, "Grok Build", "Grok Build"),
            ("command-code", "M", 9, "Command Code", "Command Code"),
        ];
        for (id, letter, order, label, long_label) in rows {
            let p = builtin(id).unwrap().presentation.unwrap();
            assert_eq!(
                (
                    p.letter.as_str(),
                    p.order,
                    p.label.as_str(),
                    p.long_label.as_str()
                ),
                (letter, order, label, long_label),
                "{id}"
            );
        }
    }
}
