//! Fixed-Go child_permission.go: the same permission table drives disclosure
//! and launch preparation. Human confirmation preserves autonomous defaults;
//! direct verified UI launches use attended defaults when interactive.
use crate::{
    config::{self, Config, ConfigError, OrchestrationConfig},
    proto::{
        ChildApproval,
        core::{ChildSpawnRequest, ResolvedChildSpawn, VerifiedSpawnOrigin},
    },
};
use std::collections::BTreeMap;

/// The built-in children. The id list lives in one place (`proto::provider`);
/// a registered AI CLI joins through `RegisteredProviders`.
pub const ORCHESTRATION_PROVIDERS: &[&str] = crate::proto::provider::BUILTIN_PROVIDER_IDS;

/// AI CLIs registered by the user (providers.d, the Hub's registration API, or
/// config.yaml) that an orchestrate child may use besides the built-in seven.
/// A provider qualifies when the Hub's current registry has it enabled with a
/// `launch` definition; the flag says whether it also has `launch.headless`.
/// The default value holds no registered provider, so only built-ins are valid.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RegisteredProviders {
    headless: BTreeMap<String, bool>,
    /// Whether the definition maps `--model` (`launch.model_args`) / effort
    /// (`launch.effort_args`) to flags. Without a mapping the value would be
    /// carried into the session without ever reaching the CLI.
    takes_model: BTreeMap<String, bool>,
    takes_effort: BTreeMap<String, bool>,
    /// Providers driven by a person only (declared `connection: acp`, or a
    /// terminal provider declared `human_only`), with the reason an automated
    /// path gives: never a child, a relay role, a routine or the parent of
    /// either.
    human_only: BTreeMap<String, &'static str>,
    /// Whether the definition's own launch arguments contain a bypass flag (it then
    /// runs unattended whatever tier the Hub shows).
    launch_bypass: BTreeMap<String, bool>,
}

impl RegisteredProviders {
    pub fn from_registry(registry: &crate::profile::registry::Registry) -> Self {
        let mut headless = BTreeMap::new();
        let mut takes_model = BTreeMap::new();
        let mut takes_effort = BTreeMap::new();
        let mut human_only = BTreeMap::new();
        let mut launch_bypass = BTreeMap::new();
        for summary in registry.list() {
            // A provider that only a person drives (this is checked for the
            // built-in ids too, whatever a layer wrote).
            if let Some(reason) = registry
                .declared(&summary.id)
                .and_then(|d| crate::profile::declared::human_only_reason(&d))
            {
                human_only.insert(summary.id.clone(), reason);
                continue;
            }
            if summary.id == "shell" || ORCHESTRATION_PROVIDERS.contains(&summary.id.as_str()) {
                continue;
            }
            let Some(entry) = registry.lookup(&summary.id) else {
                continue;
            };
            if !entry.definition.enabled.unwrap_or(true) {
                continue;
            }
            let Some(launch) = entry.definition.launch.as_ref() else {
                continue;
            };
            takes_model.insert(summary.id.clone(), !launch.model_args.is_empty());
            takes_effort.insert(summary.id.clone(), !launch.effort_args.is_empty());
            let own: Vec<String> = launch
                .args
                .iter()
                .chain(launch.model_args.iter())
                .chain(launch.effort_args.iter())
                .cloned()
                .collect();
            launch_bypass.insert(
                summary.id.clone(),
                crate::hub::provider_confirmations::args_bypass(&own),
            );
            headless.insert(summary.id, launch.headless.is_some());
        }
        Self {
            headless,
            takes_model,
            takes_effort,
            human_only,
            launch_bypass,
        }
    }
    /// Whether a registered provider's own launch arguments bypass approvals.
    pub fn launch_bypass(&self, provider: &str) -> bool {
        self.launch_bypass.get(provider).copied().unwrap_or(false)
    }
    /// Whether only a person drives `provider` (reached over ACP, or a terminal
    /// provider declared `human_only`); no automation may use it.
    pub fn is_human_only(&self, provider: &str) -> bool {
        self.human_only.contains_key(provider)
    }
    /// The reason an automated path refuses `provider`, when only a person
    /// drives it (`declared::ACP_HUMAN_ONLY` or `declared::HUMAN_ONLY`).
    pub fn human_only_refusal(&self, provider: &str) -> Option<&'static str> {
        self.human_only.get(provider).copied()
    }
    /// A registered provider whose definition has no `model_args`.
    fn ignores_model(&self, provider: &str) -> bool {
        self.takes_model.get(provider) == Some(&false)
    }
    /// A registered provider whose definition has no effort mapping.
    fn ignores_effort(&self, provider: &str) -> bool {
        self.takes_effort.get(provider) == Some(&false)
    }
    /// Built-in seven, or a usable registered provider.
    pub fn is_valid(&self, provider: &str) -> bool {
        ORCHESTRATION_PROVIDERS.contains(&provider) || self.headless.contains_key(provider)
    }
    pub fn is_registered(&self, provider: &str) -> bool {
        self.headless.contains_key(provider)
    }
    /// Registered provider with a `launch.headless` definition.
    pub fn has_headless(&self, provider: &str) -> bool {
        self.headless.get(provider).copied().unwrap_or(false)
    }
    /// Whether `execution_mode: headless` can run for this provider: a built-in
    /// or config.yaml headless definition, or a registered `launch.headless`.
    pub fn headless_capable(&self, provider: &str, cfg: &Config) -> bool {
        self.has_headless(provider) || config::headless_def_for(provider, Some(cfg)).is_some()
    }
    /// Every id the Hub accepts for `--provider`, built-ins first.
    pub fn valid_ids(&self) -> Vec<String> {
        ORCHESTRATION_PROVIDERS
            .iter()
            .map(|id| (*id).to_owned())
            .chain(self.headless.keys().cloned())
            .collect()
    }
    pub fn valid_list(&self) -> String {
        self.valid_ids().join(", ")
    }
}

/// The 400 text for an unknown child provider. `quoted` is the already-quoted
/// requested id.
pub fn invalid_provider_message(quoted: &str, providers: &RegisteredProviders) -> String {
    format!(
        "invalid provider {quoted}; valid providers are: {}",
        providers.valid_list()
    )
}

#[derive(Clone, Copy)]
struct Fields {
    permission_mode: &'static str,
    sandbox: &'static str,
    ask_for_approval: &'static str,
    risk_confirmed: bool,
}
const EMPTY: Fields = Fields {
    permission_mode: "",
    sandbox: "",
    ask_for_approval: "",
    risk_confirmed: false,
};
const BYPASS: Fields = Fields {
    permission_mode: "bypassPermissions",
    risk_confirmed: true,
    ..EMPTY
};
struct Row {
    provider: &'static str,
    bounded: Option<Fields>,
    full: Fields,
}
const TABLE: &[Row] = &[
    Row {
        provider: "claude",
        bounded: Some(Fields {
            permission_mode: "dontAsk",
            risk_confirmed: true,
            ..EMPTY
        }),
        full: BYPASS,
    },
    Row {
        provider: "codex",
        bounded: Some(Fields {
            sandbox: "workspace-write",
            ask_for_approval: "never",
            risk_confirmed: true,
            ..EMPTY
        }),
        full: Fields {
            sandbox: "danger-full-access",
            ask_for_approval: "never",
            risk_confirmed: true,
            ..EMPTY
        },
    },
    Row {
        provider: "copilot",
        bounded: Some(Fields {
            permission_mode: config::PERMISSION_MODE_BOUNDED,
            risk_confirmed: true,
            ..EMPTY
        }),
        full: BYPASS,
    },
    // OpenCode's only unattended mode (--auto) runs any command its deny rules
    // do not name, so a bounded request is shown and run as full access, like
    // Grok (U49 follow-up, owner's decision B2).
    Row {
        provider: "opencode",
        bounded: None,
        full: BYPASS,
    },
    Row {
        provider: "grok",
        bounded: None,
        full: BYPASS,
    },
    Row {
        provider: "cursor-agent",
        bounded: None,
        full: BYPASS,
    },
    Row {
        provider: "command-code",
        bounded: None,
        full: BYPASS,
    },
    Row {
        provider: "shell",
        bounded: Some(EMPTY),
        full: EMPTY,
    },
];
const FALLBACK: Row = Row {
    provider: "",
    bounded: None,
    full: BYPASS,
};

/// Neither a built-in child provider nor the shell: a registered AI CLI.
pub(crate) fn is_registered_child_provider(provider: &str) -> bool {
    let provider = provider.trim();
    !provider.is_empty() && provider != "shell" && !ORCHESTRATION_PROVIDERS.contains(&provider)
}

fn launch_origin(origin: &VerifiedSpawnOrigin) -> &'static str {
    match origin {
        VerifiedSpawnOrigin::HumanUi(_) => config::LAUNCH_ORIGIN_UI,
        VerifiedSpawnOrigin::Autonomous | VerifiedSpawnOrigin::HumanConfirmation { .. } => {
            config::LAUNCH_ORIGIN_CONDUCTOR
        }
    }
}

pub fn resolve_permission(
    provider: &str,
    preset: &str,
    execution_mode: &str,
    origin: &VerifiedSpawnOrigin,
    cfg: &OrchestrationConfig,
) -> ChildApproval {
    resolve_permission_for_origin(provider, preset, execution_mode, launch_origin(origin), cfg)
}
fn resolve_permission_for_origin(
    provider: &str,
    preset: &str,
    execution_mode: &str,
    origin: &str,
    cfg: &OrchestrationConfig,
) -> ChildApproval {
    // A registered (non built-in) AI CLI gets no built-in permission flags,
    // exactly like a new session of it: nothing is attached and nothing is asked.
    if is_registered_child_provider(provider) {
        return ChildApproval {
            tier: config::PERMISSION_PRESET_ATTENDED.into(),
            ..Default::default()
        };
    }
    let requested = if !cfg.child_full_bypass_enabled() {
        config::PERMISSION_PRESET_ATTENDED.to_owned()
    } else if !preset.trim().is_empty() {
        preset.trim().to_owned()
    } else if origin == config::LAUNCH_ORIGIN_UI
        && execution_mode.trim() != config::EXECUTION_MODE_HEADLESS
    {
        config::PERMISSION_PRESET_ATTENDED.to_owned()
    } else {
        cfg.child_permission_default_tier()
    };
    permission_preset_approval(provider, &requested, cfg)
}
/// Ordinary UI requests explicitly select a preset. The source's direct table
/// lookup does not apply autonomous defaults or alter human risk confirmation.
pub fn permission_preset_approval(
    provider: &str,
    requested: &str,
    cfg: &OrchestrationConfig,
) -> ChildApproval {
    // A registered AI CLI is not in the table, so it would fall to `FALLBACK`
    // and a `bounded` request would become `bypassPermissions`. It gets no
    // built-in permission flags whatever the caller asked for.
    if is_registered_child_provider(provider) {
        return ChildApproval {
            tier: config::PERMISSION_PRESET_ATTENDED.into(),
            ..Default::default()
        };
    }
    let row = TABLE
        .iter()
        .find(|row| row.provider == provider.trim())
        .unwrap_or(&FALLBACK);
    let (fields, tier, fallback_from) = match requested.trim() {
        config::PERMISSION_PRESET_ATTENDED => (EMPTY, config::PERMISSION_PRESET_ATTENDED, ""),
        config::PERMISSION_PRESET_BOUNDED => match row.bounded {
            Some(fields) => (fields, config::PERMISSION_PRESET_BOUNDED, ""),
            None => (
                row.full,
                config::PERMISSION_PRESET_FULL,
                config::PERMISSION_PRESET_BOUNDED,
            ),
        },
        config::PERMISSION_PRESET_FULL => (row.full, config::PERMISSION_PRESET_FULL, ""),
        // A value the schema does not know never widens access (callers
        // validate it first; this is the last line of defence).
        _ => (EMPTY, config::PERMISSION_PRESET_ATTENDED, ""),
    };
    ChildApproval {
        permission_mode: fields.permission_mode.into(),
        sandbox: fields.sandbox.into(),
        ask_for_approval: fields.ask_for_approval.into(),
        risk_confirmed: fields.risk_confirmed,
        allowed_tools: if tier == config::PERMISSION_PRESET_BOUNDED {
            cfg.bounded_allowed_tools_for(provider)
        } else {
            Vec::new()
        },
        tier: tier.into(),
        fallback_from: fallback_from.into(),
    }
}

fn execution_mode(
    body: &ChildSpawnRequest,
    origin: &VerifiedSpawnOrigin,
    cfg: &Config,
    providers: &RegisteredProviders,
) -> Result<String, ConfigError> {
    execution_mode_for_origin(body, launch_origin(origin), cfg, providers)
}
fn execution_mode_for_origin(
    body: &ChildSpawnRequest,
    origin: &str,
    cfg: &Config,
    providers: &RegisteredProviders,
) -> Result<String, ConfigError> {
    let mut requested = config::normalize_execution_mode(&body.execution_mode);
    if requested.is_empty() {
        requested = cfg.orchestration.child_execution_mode_default();
    }
    config::resolve_execution_mode(
        &requested,
        providers.headless_capable(&body.provider, cfg),
        origin,
        false,
    )
}
fn fill_request(body: &mut ChildSpawnRequest, permission: &ChildApproval) {
    if body.permission_mode.is_empty() {
        body.permission_mode.clone_from(&permission.permission_mode);
    }
    if body.sandbox.is_empty() {
        body.sandbox.clone_from(&permission.sandbox);
    }
    if body.ask_for_approval.is_empty() {
        body.ask_for_approval
            .clone_from(&permission.ask_for_approval);
    }
    body.risk_confirmed |= permission.risk_confirmed;
}
/// `child_full_bypass: false` holds every child to the attended tier, and an
/// autonomous request cannot step around it by naming an approval mode itself
/// (audit U5-S1): built-in CLIs map `acceptEdits` / `auto` / `bounded` to their
/// own auto-approving flags. Only codex's restrictive values (a read-only
/// sandbox, an approval policy that asks) are kept, since they ask for no less
/// than attended. A person's request (direct or confirmed) keeps what it chose.
fn drop_requested_mode_when_children_are_attended(
    body: &mut ChildSpawnRequest,
    is_human: bool,
    cfg: &OrchestrationConfig,
) {
    if is_human || cfg.child_full_bypass_enabled() {
        return;
    }
    drop_widening_modes(body);
}
fn drop_widening_modes(body: &mut ChildSpawnRequest) {
    body.permission_mode.clear();
    if body.sandbox.trim() != "read-only" {
        body.sandbox.clear();
    }
    if !matches!(body.ask_for_approval.trim(), "untrusted" | "on-request") {
        body.ask_for_approval.clear();
    }
}
/// Orders the permission tiers: attended < bounded < full. A value the schema
/// does not know counts as the widest, so it never passes a ceiling check.
pub fn tier_rank(tier: &str) -> u8 {
    match tier.trim() {
        config::PERMISSION_PRESET_ATTENDED => 0,
        config::PERMISSION_PRESET_BOUNDED => 1,
        _ => 2,
    }
}
/// The widest tier a request that no person verified may ask for:
/// `child_permission_default`, or attended while `child_full_bypass` is off.
pub fn autonomous_tier_ceiling(cfg: &OrchestrationConfig) -> String {
    if cfg.child_full_bypass_enabled() {
        cfg.child_permission_default_tier()
    } else {
        config::PERMISSION_PRESET_ATTENDED.to_owned()
    }
}
/// A spawn-child request from a session's own credential (no verified person)
/// cannot widen what the Hub is configured to allow: a tier above the
/// ceiling is lowered to it, and the raw approval fields (`permission_mode`,
/// codex `sandbox` / `ask_for_approval`) it could use to step around the tier
/// are dropped except for codex's restrictive values. A registered AI CLI has
/// no tier table and keeps its own mode handling. A person's later decision in
/// the confirmation dialog can still raise the tier.
pub fn confine_autonomous_request(
    body: &mut ChildSpawnRequest,
    cfg: &OrchestrationConfig,
    ai_wrote_tier: bool,
) {
    if is_registered_child_provider(&body.provider) {
        return;
    }
    let ceiling = autonomous_tier_ceiling(cfg);
    let preset = body.permission_preset.trim();
    // Only a tier the AI wrote is lowered; one a person remembered for the role
    // ("next time too") was filled in by the Hub and is theirs.
    if ai_wrote_tier && !preset.is_empty() && tier_rank(preset) > tier_rank(&ceiling) {
        body.permission_preset = ceiling;
    }
    drop_widening_modes(body);
}
/// `child_full_bypass: false` holds a built-in child to the attended tier. A
/// registered CLI has no tier table, and its definition maps every approval
/// mode to flags of its own choosing, so the same setting starts it with no
/// mode at all rather than one the launch would refuse or never pass on.
fn drop_registered_mode_when_children_are_attended(
    body: &mut ChildSpawnRequest,
    cfg: &OrchestrationConfig,
) {
    if is_registered_child_provider(&body.provider) && !cfg.child_full_bypass_enabled() {
        body.permission_mode.clear();
    }
}
/// A registered CLI has no tier table, so `resolve_permission` never marks its
/// launch as risk-confirmed. Its approval mode is the one a person chose or saw
/// (the confirmation dialog shows the requested mode and can clear it with
/// `default`). That choice is the confirmation; without it a human who picked
/// bypassPermissions always hit "risk confirmation required" (a 500). An
/// autonomous request is never confirmed this way, and `child_full_bypass:
/// false` keeps refusing high-risk modes for children. The launch
/// ([`prepare_with`]) and the previews ([`preview_tiers`], and the dialog's
/// [`preview_tiers_for_confirmation`]) all ask this one function, so the
/// dialog never discloses a different confirmation.
fn registered_mode_is_human_confirmed(
    request: &ChildSpawnRequest,
    is_human: bool,
    cfg: &OrchestrationConfig,
) -> bool {
    is_registered_child_provider(&request.provider)
        && is_human
        && cfg.child_full_bypass_enabled()
        && !matches!(request.permission_mode.trim(), "" | "default")
}

/// The billing a request asks for (Issue #14), checked without reading the
/// private profiles: plan login (the default) carries no profile or budget;
/// API key billing needs a headless run of a provider that supports it, a
/// profile ID, a positive budget, the default route and no subscription login.
pub fn billing_selection(
    body: &ResolvedChildSpawn,
    cfg: &Config,
    providers: &RegisteredProviders,
) -> Result<config::headless_billing::ResolvedBilling, ConfigError> {
    let mode = execution_mode(body.request(), body.origin(), cfg, providers)?;
    billing_selection_for(body.request(), &mode)
}
fn billing_selection_for(
    request: &ChildSpawnRequest,
    execution_mode: &str,
) -> Result<config::headless_billing::ResolvedBilling, ConfigError> {
    let selected = config::headless_billing::validate_selection(
        &request.provider,
        execution_mode,
        &request.billing_mode,
        &request.billing_profile,
        request.max_budget_usd,
        &request.route,
    )
    .map_err(|error| ConfigError::invalid(error.to_string()))?;
    if selected.is_api() && !request.subscription_profile_id.trim().is_empty() {
        return Err(ConfigError::invalid(
            "API key billing cannot select a subscription profile",
        ));
    }
    Ok(selected)
}

/// Only server-resolved provenance can reach the actual launch preparation.
/// Configuration adds bounded tools through the internal grant field; request
/// JSON cannot manufacture that list or a folder-trust grant.
pub fn prepare(body: ResolvedChildSpawn, cfg: &Config) -> Result<ResolvedChildSpawn, ConfigError> {
    prepare_with(body, cfg, &RegisteredProviders::default())
}
/// Like [`prepare`], with the registered AI CLIs the Hub currently knows, so a
/// registered provider's own `launch.headless` counts for `execution_mode`.
pub fn prepare_with(
    mut body: ResolvedChildSpawn,
    cfg: &Config,
    providers: &RegisteredProviders,
) -> Result<ResolvedChildSpawn, ConfigError> {
    let mode = execution_mode(body.request(), body.origin(), cfg, providers)?;
    billing_selection_for(body.request(), &mode)?;
    body.request_mut().execution_mode = mode;
    // A registered CLI can only be told a model or an effort it has a flag for.
    // Otherwise the request would show a model in the session that never reached
    // the program.
    let provider = body.request().provider.trim().to_owned();
    if is_registered_child_provider(&provider) {
        if providers.ignores_model(&provider) {
            body.request_mut().model.clear();
        }
        if providers.ignores_effort(&provider) {
            body.request_mut().effort.clear();
        }
    }
    let permission = resolve_permission(
        &body.request().provider,
        &body.request().permission_preset,
        &body.request().execution_mode,
        body.origin(),
        &cfg.orchestration,
    );
    let is_human = body.origin().is_human();
    drop_requested_mode_when_children_are_attended(
        body.request_mut(),
        is_human,
        &cfg.orchestration,
    );
    fill_request(body.request_mut(), &permission);
    drop_registered_mode_when_children_are_attended(body.request_mut(), &cfg.orchestration);
    if registered_mode_is_human_confirmed(
        body.request(),
        body.origin().is_human(),
        &cfg.orchestration,
    ) {
        body.request_mut().risk_confirmed = true;
    }
    body.fill_allowed_tools_from_config(permission.allowed_tools);
    Ok(body)
}

/// Enumerates every provider/tier using the same table and ordering as
/// preparation, for the body's own verified origin (the dialog previews the
/// approved launch through [`preview_tiers_for_confirmation`]). Unsupported explicit headless requests remain visible here;
/// actual preparation returns the source error instead of silently downgrading.
/// `providers` must be the same registry reading the launch uses, so a
/// registered provider's own `launch.headless` counts here exactly as it does in
/// [`prepare_with`]; otherwise the dialog would approve a different mode.
pub fn preview_tiers(
    body: &ResolvedChildSpawn,
    cfg: &Config,
    providers: &RegisteredProviders,
) -> BTreeMap<String, BTreeMap<String, ChildApproval>> {
    preview_for(
        body.request(),
        launch_origin(body.origin()),
        body.origin().is_human(),
        body.grants().allowed_tools(),
        cfg,
        providers,
    )
}
/// The spawn confirmation dialog's disclosure. The pending request is the
/// autonomous one the AI sent, but the dialog shows what will start once a
/// person approves it: [`ResolvedChildSpawn::approve`] turns the origin into
/// `HumanConfirmation`, which [`launch_origin`] maps to the conductor origin
/// and which counts as human. Previewing with the request's own (autonomous)
/// origin hid the risk confirmation a registered provider's mode receives at
/// that launch. A launch that skips the dialog is never previewed here, so this
/// never shows an autonomous launch as confirmed.
pub fn preview_tiers_for_confirmation(
    body: &ResolvedChildSpawn,
    cfg: &Config,
    providers: &RegisteredProviders,
) -> BTreeMap<String, BTreeMap<String, ChildApproval>> {
    preview_for(
        body.request(),
        config::LAUNCH_ORIGIN_CONDUCTOR,
        true,
        body.grants().allowed_tools(),
        cfg,
        providers,
    )
}
/// Pure /api/info disclosure. This returns data, never a UI-origin capability
/// or a resolved launch request, and requires no WebSocket/auth proof minting.
pub fn preview_ui_tiers(cfg: &Config) -> BTreeMap<String, BTreeMap<String, ChildApproval>> {
    preview_for(
        &ChildSpawnRequest::default(),
        config::LAUNCH_ORIGIN_UI,
        true,
        &[],
        cfg,
        &RegisteredProviders::default(),
    )
}
/// `is_human` is the verified origin's [`VerifiedSpawnOrigin::is_human`]; the
/// `origin` string alone cannot tell a confirmed launch from an autonomous one.
fn preview_for(
    body: &ChildSpawnRequest,
    origin: &str,
    is_human: bool,
    allowed_tools: &[String],
    cfg: &Config,
    registered: &RegisteredProviders,
) -> BTreeMap<String, BTreeMap<String, ChildApproval>> {
    let mut providers: Vec<&str> = ORCHESTRATION_PROVIDERS.to_vec();
    let requested_provider = body.provider.trim();
    if !requested_provider.is_empty() && !providers.contains(&requested_provider) {
        providers.push(requested_provider);
    }
    let mut tiers = vec![String::new()];
    tiers.extend(config::known_permission_presets());
    let mut out: BTreeMap<String, BTreeMap<String, ChildApproval>> = BTreeMap::new();
    for tier in tiers {
        for provider in &providers {
            let mut request = body.clone();
            request.provider = (*provider).into();
            if !tier.is_empty() {
                request.permission_preset.clone_from(&tier);
            }
            request.execution_mode = execution_mode_for_origin(&request, origin, cfg, registered)
                .unwrap_or_else(|_| config::normalize_execution_mode(&body.execution_mode));
            let mut permission = resolve_permission_for_origin(
                provider,
                &request.permission_preset,
                &request.execution_mode,
                origin,
                &cfg.orchestration,
            );
            drop_requested_mode_when_children_are_attended(
                &mut request,
                is_human,
                &cfg.orchestration,
            );
            fill_request(&mut request, &permission);
            drop_registered_mode_when_children_are_attended(&mut request, &cfg.orchestration);
            if registered_mode_is_human_confirmed(&request, is_human, &cfg.orchestration) {
                request.risk_confirmed = true;
            }
            permission.permission_mode = request.permission_mode;
            permission.sandbox = request.sandbox;
            permission.ask_for_approval = request.ask_for_approval;
            permission.risk_confirmed = request.risk_confirmed;
            if !allowed_tools.is_empty() {
                permission.allowed_tools = allowed_tools.to_vec();
            }
            out.entry((*provider).into())
                .or_default()
                .insert(tier.clone(), permission);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::core::{
        AuthEpoch, InternalSpawnGrants, SpawnConfirmationId, SpawnConfirmationResponse,
        VerifiedConfirmationRequest, VerifiedUiOrigin,
    };

    fn proof() -> VerifiedUiOrigin {
        VerifiedUiOrigin::after_server_verification(AuthEpoch(7))
    }
    fn text<'a>(input: &'a serde_json::Value, field: &str) -> &'a str {
        input[field].as_str().unwrap_or_default()
    }
    fn request(input: &serde_json::Value) -> ResolvedChildSpawn {
        let body = ChildSpawnRequest {
            provider: text(input, "provider").into(),
            permission_preset: text(input, "preset").into(),
            execution_mode: text(input, "mode").into(),
            claimed_origin: text(input, "origin").into(),
            permission_mode: text(input, "permission_mode").into(),
            sandbox: text(input, "sandbox").into(),
            ask_for_approval: text(input, "ask_for_approval").into(),
            ..Default::default()
        };
        let tools: Vec<String> = input["existing_tools"]
            .as_array()
            .map(|tools| {
                tools
                    .iter()
                    .map(|tool| tool.as_str().unwrap().into())
                    .collect()
            })
            .unwrap_or_default();
        let mut resolved = ResolvedChildSpawn::from_request(
            body,
            (text(input, "origin") == "ui").then(proof),
            InternalSpawnGrants::from_config(tools),
        )
        .unwrap();
        if input["confirmed"].as_bool().unwrap_or(false) {
            resolved = resolved
                .approve(
                    &SpawnConfirmationResponse {
                        approved: true,
                        confirmation_id: SpawnConfirmationId("synthetic-confirmation".into()),
                        ..Default::default()
                    },
                    VerifiedConfirmationRequest::after_server_authentication(AuthEpoch(7)),
                )
                .unwrap();
        }
        resolved
    }
    #[test]
    fn child_permission_preparation_and_preview_match_fixed_go() {
        let corpus: Vec<serde_json::Value> = serde_json::from_str(include_str!(
            "../../tests/fixtures/core/orchestration/child-options-go-21d0bc7.json"
        ))
        .unwrap();
        assert_eq!(corpus.len(), 40);
        for case in corpus {
            let input = &case["input"];
            let name = text(input, "name");
            let cfg = Config {
                orchestration: OrchestrationConfig {
                    child_full_bypass: input["full_bypass"].as_bool(),
                    child_permission_default: text(input, "default_tier").into(),
                    child_execution_mode: text(input, "default_mode").into(),
                    bounded_allowed_tools: if input["tools"].is_null() {
                        BTreeMap::new()
                    } else {
                        serde_json::from_value(input["tools"].clone()).unwrap()
                    },
                    ..Default::default()
                },
                ..Default::default()
            };
            let body = request(input);
            let preview = preview_tiers(&body, &cfg, &RegisteredProviders::default());
            let prepared = prepare(body, &cfg);
            if let Some(expected) = case["error"].as_str() {
                match prepared {
                    Err(error) => assert_eq!(error.to_string(), expected, "{name}"),
                    Ok(_) => panic!("{name}: unsupported launch accepted"),
                }
                continue;
            }
            let prepared = prepared.unwrap();
            let body = prepared.request();
            assert_eq!(
                body.execution_mode,
                case["mode"].as_str().unwrap(),
                "{name}"
            );
            let mut actual = resolve_permission(
                &body.provider,
                &body.permission_preset,
                &body.execution_mode,
                prepared.origin(),
                &cfg.orchestration,
            );
            actual.permission_mode.clone_from(&body.permission_mode);
            actual.sandbox.clone_from(&body.sandbox);
            actual.ask_for_approval.clone_from(&body.ask_for_approval);
            actual.risk_confirmed = body.risk_confirmed;
            actual.allowed_tools = prepared.grants().allowed_tools().to_vec();
            // U49 changed the built-in bounded lists on purpose for Copilot and
            // where Claude Code has no sandbox (config's tests pin them). Where
            // it has one, Claude's list is still the Go version's, apart from
            // the `git commit` forms (below).
            let mut expected = case["approval"].clone();
            if input["tools"].is_null()
                && input["existing_tools"].as_array().is_none_or(Vec::is_empty)
                && expected["allowed_tools"].is_array()
            {
                let built_in = serde_json::to_value(
                    cfg.orchestration.bounded_allowed_tools_for(&body.provider),
                )
                .unwrap();
                if body.provider == "claude" && config::CLAUDE_SANDBOX {
                    // The one deliberate change since the Go version (2026-12-16,
                    // followups plan B): `git commit` only as `-m` / `-am`, so a
                    // bounded child cannot commit a message read from a file.
                    let go_with_commit_forms: Vec<serde_json::Value> = expected["allowed_tools"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .flat_map(|tool| {
                            if tool == "Bash(git commit *)" {
                                vec![
                                    "Bash(git commit -m *)".into(),
                                    "Bash(git commit -am *)".into(),
                                ]
                            } else {
                                vec![tool.clone()]
                            }
                        })
                        .collect();
                    assert_eq!(
                        serde_json::Value::Array(go_with_commit_forms),
                        built_in,
                        "unchanged {name}"
                    );
                }
                expected["allowed_tools"] = built_in;
            }
            // The owner's decision B2 (U49 follow-up): a bounded OpenCode child is
            // disclosed and run as full access, the way Go already treated Grok.
            if body.provider == "opencode" && expected["tier"] == config::PERMISSION_PRESET_BOUNDED
            {
                let full = serde_json::to_value(permission_preset_approval(
                    "opencode",
                    config::PERMISSION_PRESET_FULL,
                    &cfg.orchestration,
                ))
                .unwrap();
                assert_eq!(full["permission_mode"], "bypassPermissions", "{name}");
                expected = full;
                expected["fallback_from"] = config::PERMISSION_PRESET_BOUNDED.into();
            }
            // A registered AI CLI is not a built-in: no built-in permission flags
            // are attached or disclosed, whatever tier was asked for (the oracle
            // case records the old custom-provider fallback to bypass).
            if body.provider == "synthetic-custom" {
                expected = serde_json::json!({"tier": "attended"});
            }
            assert_eq!(
                serde_json::to_value(&actual).unwrap(),
                expected,
                "prepared {name}"
            );
            assert_eq!(
                serde_json::to_value(&preview[&body.provider][""]).unwrap(),
                expected,
                "disclosed {name}"
            );
        }
    }

    #[test]
    fn confirmation_does_not_reclassify_an_autonomous_launch_as_direct_ui() {
        let cfg = Config {
            orchestration: OrchestrationConfig {
                child_execution_mode: "auto".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let direct = prepare(
            request(&serde_json::json!({"provider":"claude","origin":"ui"})),
            &cfg,
        )
        .unwrap();
        assert_eq!(direct.request().execution_mode, "interactive");
        assert!(direct.request().permission_mode.is_empty());
        let confirmed = prepare(
            request(&serde_json::json!({"provider":"claude","confirmed":true})),
            &cfg,
        )
        .unwrap();
        assert_eq!(confirmed.request().execution_mode, "headless");
        assert_eq!(confirmed.request().permission_mode, "bypassPermissions");
        assert!(matches!(
            confirmed.origin(),
            VerifiedSpawnOrigin::HumanConfirmation { .. }
        ));
    }

    #[test]
    fn bounded_tool_fill_retains_human_folder_trust_and_prior_internal_tools() {
        for tools in [Vec::new(), vec!["Read".into()]] {
            let original = ResolvedChildSpawn::from_request(
                ChildSpawnRequest {
                    provider: "claude".into(),
                    permission_preset: "bounded".into(),
                    ..Default::default()
                },
                None,
                InternalSpawnGrants::from_config(tools.clone()),
            )
            .unwrap();
            let confirmed = original
                .approve(
                    &SpawnConfirmationResponse {
                        approved: true,
                        grant_folder_trust: Some(true),
                        confirmation_id: SpawnConfirmationId("synthetic-confirmation".into()),
                        ..Default::default()
                    },
                    VerifiedConfirmationRequest::after_server_authentication(AuthEpoch(7)),
                )
                .unwrap();
            let prepared = prepare(confirmed, &Config::default()).unwrap();
            assert!(prepared.grants().grant_folder_trust());
            if tools.is_empty() {
                // In the built-in list with or without Claude Code's sandbox.
                assert!(
                    prepared
                        .grants()
                        .allowed_tools()
                        .contains(&"Bash(git commit -m *)".into())
                );
            } else {
                assert_eq!(prepared.grants().allowed_tools(), tools);
            }
            let wire = serde_json::to_value(prepared.request()).unwrap();
            assert!(wire.get("allowed_tools").is_none());
            assert!(wire.get("grant_folder_trust").is_none());
        }
    }

    /// A registered AI CLI is not in the table: a preset for it (an ordinary
    /// start passes one straight in) must not fall to the full-access row.
    #[test]
    fn a_registered_provider_never_gets_full_access_from_a_preset() {
        let cfg = OrchestrationConfig::default();
        for preset in [
            config::PERMISSION_PRESET_BOUNDED,
            config::PERMISSION_PRESET_FULL,
            config::PERMISSION_PRESET_ATTENDED,
            "unknown",
        ] {
            let approval = permission_preset_approval("synthetic-custom", preset, &cfg);
            assert_eq!(
                approval.tier,
                config::PERMISSION_PRESET_ATTENDED,
                "{preset}"
            );
            assert!(approval.permission_mode.is_empty(), "{preset}");
            assert!(approval.sandbox.is_empty(), "{preset}");
            assert!(!approval.risk_confirmed, "{preset}");
            assert!(approval.allowed_tools.is_empty(), "{preset}");
        }
    }

    /// OpenCode's --auto runs any command a deny rule does not name, so a
    /// bounded request falls back to full access and says so, like Grok.
    #[test]
    fn audit_u49_opencode_bounded_is_disclosed_as_full_access() {
        let cfg = OrchestrationConfig::default();
        for provider in ["opencode", "grok"] {
            let approval =
                permission_preset_approval(provider, config::PERMISSION_PRESET_BOUNDED, &cfg);
            assert_eq!(approval.tier, config::PERMISSION_PRESET_FULL, "{provider}");
            assert_eq!(
                approval.fallback_from,
                config::PERMISSION_PRESET_BOUNDED,
                "{provider}"
            );
            assert_eq!(approval.permission_mode, "bypassPermissions", "{provider}");
            assert!(approval.allowed_tools.is_empty(), "{provider}");
        }
    }

    fn registry_with(
        definitions: Vec<crate::proto::provider::Definition>,
    ) -> crate::profile::registry::Registry {
        use crate::profile::registry::{Registry, default_adapters, embedded_definitions};
        use crate::proto::provider::Layers;
        Registry::build(
            Layers {
                embedded: Some(embedded_definitions().unwrap()),
                user: Some(definitions),
                ..Default::default()
            },
            &default_adapters(),
        )
    }
    fn user_definition(
        id: &str,
        headless: bool,
        enabled: bool,
    ) -> crate::proto::provider::Definition {
        use crate::proto::provider::{Definition, HeadlessDefinition, LaunchDefinition};
        Definition {
            schema_version: 1,
            id: id.into(),
            display_name: "Fixture Agent".into(),
            enabled: (!enabled).then_some(false),
            launch: Some(LaunchDefinition {
                executable: "fixture-agent-bin".into(),
                args: vec!["--base".into()],
                headless: headless.then(|| HeadlessDefinition {
                    args: vec!["-p".into()],
                    format: "text".into(),
                    prompt_via: "arg".into(),
                }),
                ..Default::default()
            }),
            ..Default::default()
        }
    }
    fn registered() -> RegisteredProviders {
        RegisteredProviders::from_registry(&registry_with(vec![
            user_definition("fixture-headless", true, true),
            user_definition("fixture-plain", false, true),
            user_definition("fixture-off", true, false),
        ]))
    }

    #[test]
    fn registered_providers_are_enabled_launchable_non_builtin_entries() {
        let providers = registered();
        assert!(providers.is_valid("claude"));
        assert!(providers.is_valid("fixture-headless"));
        assert!(providers.is_valid("fixture-plain"));
        assert!(!providers.is_valid("fixture-off"), "disabled");
        assert!(!providers.is_valid("fixture-unknown"));
        assert!(!providers.is_valid("shell"));
        assert!(!providers.is_valid(""));
        assert!(providers.has_headless("fixture-headless"));
        assert!(!providers.has_headless("fixture-plain"));
        // Built-ins are never listed twice.
        assert_eq!(
            providers.valid_list(),
            "claude, codex, copilot, cursor-agent, opencode, grok, command-code, fixture-headless, fixture-plain"
        );
        // No registry reading leaves exactly the built-ins.
        assert_eq!(
            RegisteredProviders::default().valid_ids(),
            ORCHESTRATION_PROVIDERS
        );
    }

    #[test]
    fn a_registered_child_keeps_only_the_model_and_effort_its_definition_maps_to_flags() {
        let mut flagged = user_definition("fixture-flags", true, true);
        let launch = flagged.launch.as_mut().unwrap();
        launch.model_args = vec!["--model".into(), "{model}".into()];
        launch.effort_args = vec!["--effort".into(), "{effort}".into()];
        let mut model_only = user_definition("fixture-model", true, true);
        model_only.launch.as_mut().unwrap().model_args = vec!["-m".into(), "{model}".into()];
        let providers = RegisteredProviders::from_registry(&registry_with(vec![
            flagged,
            model_only,
            user_definition("fixture-plain", false, true),
        ]));
        let cfg = Config::default();
        let prepared = |provider: &str| {
            let body = ChildSpawnRequest {
                provider: provider.into(),
                claimed_origin: "ui".into(),
                model: "synthetic-model".into(),
                effort: "high".into(),
                ..Default::default()
            };
            let resolved = ResolvedChildSpawn::from_request(
                body,
                Some(proof()),
                InternalSpawnGrants::from_config(vec![]),
            )
            .unwrap();
            let prepared = prepare_with(resolved, &cfg, &providers).unwrap();
            (
                prepared.request().model.clone(),
                prepared.request().effort.clone(),
            )
        };
        assert_eq!(
            prepared("fixture-flags"),
            ("synthetic-model".into(), "high".into())
        );
        assert_eq!(
            prepared("fixture-model"),
            ("synthetic-model".into(), String::new())
        );
        assert_eq!(prepared("fixture-plain"), (String::new(), String::new()));
        // Built-ins carry their own flags and are untouched.
        assert_eq!(
            prepared("claude"),
            ("synthetic-model".into(), "high".into())
        );
    }

    #[test]
    fn autonomous_request_json_cannot_claim_a_risk_confirmation() {
        let providers = registered();
        let cfg = Config::default();
        let prepared = |provider: &str, origin: &str| {
            let body = ChildSpawnRequest {
                provider: provider.into(),
                claimed_origin: origin.into(),
                permission_mode: "plan".into(),
                risk_confirmed: true,
                ..Default::default()
            };
            let resolved = ResolvedChildSpawn::from_request(
                body,
                (origin == "ui").then(proof),
                InternalSpawnGrants::from_config(vec![]),
            )
            .unwrap();
            prepare_with(resolved, &cfg, &providers)
                .unwrap()
                .request()
                .risk_confirmed
        };
        // A conductor's spawn request carries no proof, so its own
        // `risk_confirmed: true` is dropped before preparation.
        assert!(!prepared("fixture-plain", ""));
        // A person's request keeps the confirmation it was given.
        assert!(prepared("fixture-plain", "ui"));
    }

    #[test]
    fn unknown_provider_message_lists_built_ins_and_registered_ids() {
        let message = invalid_provider_message("\"nope\"", &registered());
        assert_eq!(
            message,
            "invalid provider \"nope\"; valid providers are: claude, codex, copilot, cursor-agent, opencode, grok, command-code, fixture-headless, fixture-plain"
        );
    }

    #[test]
    fn headless_child_of_a_registered_provider_needs_its_own_headless_definition() {
        let providers = registered();
        let cfg = Config::default();
        let headless = |provider: &str, mode: &str| {
            prepare_with(
                request(&serde_json::json!({"provider":provider,"mode":mode,"confirmed":true})),
                &cfg,
                &providers,
            )
        };
        let mode = |provider: &str, mode: &str| {
            headless(provider, mode)
                .unwrap()
                .request()
                .execution_mode
                .clone()
        };
        assert_eq!(mode("fixture-headless", "headless"), "headless");
        // auto becomes headless for an unattended child that can run headless,
        // and interactive for one that cannot.
        assert_eq!(mode("fixture-headless", "auto"), "headless");
        assert_eq!(mode("fixture-plain", "auto"), "interactive");
        let error = headless("fixture-plain", "headless")
            .err()
            .unwrap()
            .to_string();
        assert!(
            error.contains("headless is not supported for this provider"),
            "{error}"
        );
        // The plain prepare() knows no registry, so it keeps rejecting.
        assert!(
            prepare(
                request(&serde_json::json!({"provider":"fixture-headless","mode":"headless"})),
                &cfg,
            )
            .is_err()
        );
        // Built-ins are unchanged.
        assert_eq!(mode("claude", "headless"), "headless");
    }

    #[test]
    fn registered_child_gets_no_built_in_permission_fields() {
        let providers = registered();
        let cfg = Config::default();
        for preset in ["", "attended", "bounded", "full"] {
            let prepared = prepare_with(
                request(&serde_json::json!({"provider":"fixture-headless","mode":"headless","preset":preset,"confirmed":true})),
                &cfg,
                &providers,
            )
            .unwrap();
            let body = prepared.request();
            assert!(body.permission_mode.is_empty(), "{preset}");
            assert!(body.sandbox.is_empty(), "{preset}");
            assert!(body.ask_for_approval.is_empty(), "{preset}");
            assert!(!body.risk_confirmed, "{preset}");
            assert!(prepared.grants().allowed_tools().is_empty(), "{preset}");
        }
        // The confirmation dialog's table shows no flags for it either.
        let preview = preview_for(
            &ChildSpawnRequest {
                provider: "fixture-headless".into(),
                ..Default::default()
            },
            config::LAUNCH_ORIGIN_UI,
            true,
            &[],
            &cfg,
            &providers,
        );
        for approval in preview["fixture-headless"].values() {
            assert!(approval.permission_mode.is_empty());
            assert!(approval.sandbox.is_empty());
            assert!(!approval.risk_confirmed);
        }
    }

    /// pending devin-child (起動 500): a person confirmed a registered child's
    /// bypassPermissions, but nothing marked it risk-confirmed, so the launch
    /// always failed with "risk confirmation required".
    #[test]
    fn a_human_confirmed_registered_mode_is_the_risk_confirmation() {
        let providers = registered();
        let prepared = |input: serde_json::Value, cfg: &Config| {
            prepare_with(request(&input), cfg, &providers)
                .unwrap()
                .request()
                .risk_confirmed
        };
        let cfg = Config::default();
        // The AI asked for the mode; the person saw it in the dialog and approved.
        assert!(prepared(
            serde_json::json!({"provider":"fixture-plain","permission_mode":"bypassPermissions","confirmed":true}),
            &cfg,
        ));
        assert!(prepared(
            serde_json::json!({"provider":"fixture-plain","permission_mode":"acceptEdits","confirmed":true}),
            &cfg,
        ));
        // No mode, or the dialog's explicit "no flag", needs no confirmation.
        for mode in ["", "default"] {
            assert!(
                !prepared(
                    serde_json::json!({"provider":"fixture-plain","permission_mode":mode,"confirmed":true}),
                    &cfg,
                ),
                "{mode:?}"
            );
        }
        // Nobody saw an autonomous request.
        assert!(!prepared(
            serde_json::json!({"provider":"fixture-plain","permission_mode":"bypassPermissions"}),
            &cfg,
        ));
        // child_full_bypass: false keeps refusing a high-risk child mode.
        let strict = Config {
            orchestration: OrchestrationConfig {
                child_full_bypass: Some(false),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(!prepared(
            serde_json::json!({"provider":"fixture-plain","permission_mode":"bypassPermissions","confirmed":true}),
            &strict,
        ));
    }

    /// Security review (HIGH): `child_full_bypass: false` holds built-in
    /// children to the attended tier, but a registered child kept whatever mode
    /// was asked for, and its definition maps every mode to flags of its own.
    /// The setting now starts it with no mode, in the launch and the dialog.
    #[test]
    fn attended_children_start_a_registered_cli_without_an_approval_mode() {
        let providers = registered();
        let strict = Config {
            orchestration: OrchestrationConfig {
                child_full_bypass: Some(false),
                ..Default::default()
            },
            ..Default::default()
        };
        for mode in ["plan", "acceptEdits", "auto", "bypassPermissions"] {
            for confirmed in [true, false] {
                let input = serde_json::json!({"provider":"fixture-plain","permission_mode":mode,"confirmed":confirmed});
                let body = request(&input);
                let preview = preview_tiers(&body, &strict, &providers);
                for (tier, approval) in &preview["fixture-plain"] {
                    assert_eq!(approval.permission_mode, "", "{mode} {tier:?}");
                }
                let prepared = prepare_with(body, &strict, &providers).unwrap();
                assert_eq!(prepared.request().permission_mode, "", "{mode}");
                assert!(!prepared.request().risk_confirmed, "{mode}");
            }
        }
        // The default (child_full_bypass on) keeps the mode the person confirmed.
        let prepared = prepare_with(
            request(&serde_json::json!({"provider":"fixture-plain","permission_mode":"acceptEdits","confirmed":true})),
            &Config::default(),
            &providers,
        )
        .unwrap();
        assert_eq!(prepared.request().permission_mode, "acceptEdits");
    }

    /// Audit U5-S1: with `child_full_bypass: false`, an autonomous request
    /// cannot choose a built-in child's approval mode either. The launch and
    /// the preview both start it attended; only codex's restrictive sandbox and
    /// approval values survive. A person's request keeps what it chose.
    #[test]
    fn audit_u5_s1_attended_children_ignore_an_autonomous_requested_mode() {
        let strict = Config {
            orchestration: OrchestrationConfig {
                child_full_bypass: Some(false),
                ..Default::default()
            },
            ..Default::default()
        };
        let none = RegisteredProviders::default();
        for (provider, mode) in [
            ("opencode", "bounded"),
            ("copilot", "auto"),
            ("cursor-agent", "auto"),
            ("command-code", "acceptEdits"),
            ("claude", "acceptEdits"),
            ("claude", "auto"),
            ("grok", "auto"),
        ] {
            let input = serde_json::json!({"provider":provider,"permission_mode":mode});
            let preview = preview_tiers(&request(&input), &strict, &none);
            for (tier, approval) in &preview[provider] {
                assert_eq!(approval.permission_mode, "", "{provider} {mode} {tier:?}");
            }
            let prepared = prepare_with(request(&input), &strict, &none).unwrap();
            assert_eq!(prepared.request().permission_mode, "", "{provider} {mode}");
            // A person's own choice is unchanged.
            let input =
                serde_json::json!({"provider":provider,"permission_mode":mode,"origin":"ui"});
            let prepared = prepare_with(request(&input), &strict, &none).unwrap();
            assert_eq!(
                prepared.request().permission_mode,
                mode,
                "ui {provider} {mode}"
            );
        }
        let codex = |sandbox: &str, ask: &str| {
            let input =
                serde_json::json!({"provider":"codex","sandbox":sandbox,"ask_for_approval":ask});
            let prepared = prepare_with(request(&input), &strict, &none).unwrap();
            (
                prepared.request().sandbox.clone(),
                prepared.request().ask_for_approval.clone(),
            )
        };
        assert_eq!(
            codex("workspace-write", "on-failure"),
            (String::new(), String::new())
        );
        assert_eq!(
            codex("read-only", "untrusted"),
            ("read-only".into(), "untrusted".into())
        );
        // The default (child_full_bypass on) is unchanged.
        let input = serde_json::json!({"provider":"opencode","permission_mode":"bounded"});
        let prepared = prepare_with(request(&input), &Config::default(), &none).unwrap();
        assert_eq!(prepared.request().permission_mode, "bounded");
    }

    /// The dialog showed `risk_confirmed: false` for a registered mode a person
    /// had confirmed, while the launch treated the same request as confirmed.
    /// Both now read one condition; an autonomous request is never shown as
    /// confirmed.
    #[test]
    fn the_dialog_discloses_the_risk_confirmation_the_launch_uses() {
        let providers = registered();
        for full_bypass in [None, Some(false)] {
            let cfg = Config {
                orchestration: OrchestrationConfig {
                    child_full_bypass: full_bypass,
                    ..Default::default()
                },
                ..Default::default()
            };
            for (origin, confirmed) in [("ui", false), ("", true), ("", false)] {
                for mode in ["", "default", "acceptEdits", "bypassPermissions"] {
                    for preset in ["", "attended", "bounded", "full"] {
                        let input = serde_json::json!({
                            "provider": "fixture-plain",
                            "permission_mode": mode,
                            "preset": preset,
                            "origin": origin,
                            "confirmed": confirmed,
                        });
                        let body = request(&input);
                        let is_human = body.origin().is_human();
                        let disclosed = preview_tiers(&body, &cfg, &providers)["fixture-plain"]
                            [preset]
                            .risk_confirmed;
                        let launched = prepare_with(body, &cfg, &providers)
                            .unwrap()
                            .request()
                            .risk_confirmed;
                        let case =
                            format!("{full_bypass:?} {origin:?} {confirmed} {mode:?} {preset:?}");
                        assert_eq!(disclosed, launched, "{case}");
                        if !is_human {
                            assert!(!disclosed, "{case}");
                        }
                    }
                }
            }
        }
        // A person's bypassPermissions, once approved.
        let body = request(&serde_json::json!({
            "provider": "fixture-plain",
            "permission_mode": "bypassPermissions",
            "confirmed": true,
        }));
        assert!(
            preview_tiers(&body, &Config::default(), &providers)["fixture-plain"][""]
                .risk_confirmed
        );
    }

    /// The dialog is built from the pending request before anyone approves it,
    /// so its origin is still autonomous. Previewing that origin showed a
    /// registered provider's bypassPermissions as not risk-confirmed (no
    /// "high-risk permission confirmed" warning), while the launch the person
    /// was approving treated it as confirmed. The dialog now previews the
    /// approved launch: the same disclosure as the approved body, for every
    /// provider and tier, and the same `risk_confirmed` as its launch.
    #[test]
    fn the_confirmation_dialog_previews_the_launch_its_approval_starts() {
        let providers = registered();
        for full_bypass in [None, Some(false)] {
            let cfg = Config {
                orchestration: OrchestrationConfig {
                    child_full_bypass: full_bypass,
                    ..Default::default()
                },
                ..Default::default()
            };
            for provider in ["fixture-plain", "claude", "codex"] {
                for mode in ["", "default", "acceptEdits", "bypassPermissions"] {
                    for preset in ["", "attended", "bounded", "full"] {
                        let pending = request(&serde_json::json!({
                            "provider": provider,
                            "permission_mode": mode,
                            "preset": preset,
                        }));
                        assert!(!pending.origin().is_human());
                        let approved = request(&serde_json::json!({
                            "provider": provider,
                            "permission_mode": mode,
                            "preset": preset,
                            "confirmed": true,
                        }));
                        let case = format!("{full_bypass:?} {provider} {mode:?} {preset:?}");
                        let dialog = preview_tiers_for_confirmation(&pending, &cfg, &providers);
                        assert_eq!(
                            serde_json::to_value(&dialog).unwrap(),
                            serde_json::to_value(preview_tiers(&approved, &cfg, &providers))
                                .unwrap(),
                            "{case}"
                        );
                        let launched = prepare_with(approved, &cfg, &providers)
                            .unwrap()
                            .request()
                            .risk_confirmed;
                        assert_eq!(dialog[provider][preset].risk_confirmed, launched, "{case}");
                    }
                }
            }
        }
        // The case the dialog used to get wrong.
        let pending = request(&serde_json::json!({
            "provider": "fixture-plain",
            "permission_mode": "bypassPermissions",
        }));
        let cfg = Config::default();
        assert!(!preview_tiers(&pending, &cfg, &providers)["fixture-plain"][""].risk_confirmed);
        assert!(
            preview_tiers_for_confirmation(&pending, &cfg, &providers)["fixture-plain"][""]
                .risk_confirmed
        );
    }

    #[test]
    fn registered_headless_definition_builds_the_expected_argv() {
        let registry = registry_with(vec![user_definition("fixture-headless", true, true)]);
        let definition = registry.lookup("fixture-headless").unwrap();
        let headless = definition
            .definition
            .launch
            .as_ref()
            .and_then(|launch| launch.headless.as_ref())
            .map(|h| config::HeadlessDef {
                args: h.args.clone(),
                format: h.format.clone(),
                prompt_via: h.prompt_via.clone(),
            })
            .unwrap();
        assert_eq!(
            crate::orchestration::headless::build_argv(&headless, &[], "1+1"),
            vec!["-p".to_owned(), "1+1".to_owned()]
        );
    }

    #[test]
    fn an_unknown_preset_never_widens_access() {
        let cfg = OrchestrationConfig::default();
        for provider in ["claude", "codex", "copilot", "opencode", "grok"] {
            for preset in ["yolo", "FULL", "none", "full;"] {
                let approval = permission_preset_approval(provider, preset, &cfg);
                assert_eq!(
                    approval.tier,
                    config::PERMISSION_PRESET_ATTENDED,
                    "{provider} {preset}"
                );
                assert!(approval.permission_mode.is_empty(), "{provider} {preset}");
                assert!(approval.sandbox.is_empty(), "{provider} {preset}");
                assert!(!approval.risk_confirmed, "{provider} {preset}");
            }
            assert_eq!(
                permission_preset_approval(provider, "full", &cfg).tier,
                config::PERMISSION_PRESET_FULL
            );
        }
    }

    #[test]
    fn a_request_nobody_verified_cannot_exceed_the_ceiling_or_bring_its_own_mode() {
        let mut cfg = OrchestrationConfig {
            child_permission_default: "bounded".into(),
            ..Default::default()
        };
        let asked = ChildSpawnRequest {
            provider: "codex".into(),
            permission_preset: "full".into(),
            permission_mode: "bypassPermissions".into(),
            sandbox: "danger-full-access".into(),
            ask_for_approval: "never".into(),
            ..Default::default()
        };
        let mut body = asked.clone();
        confine_autonomous_request(&mut body, &cfg, true);
        assert_eq!(body.permission_preset, "bounded");
        assert!(body.permission_mode.is_empty());
        assert!(body.sandbox.is_empty());
        assert!(body.ask_for_approval.is_empty());
        // What asks for no more than attended is kept.
        let mut careful = ChildSpawnRequest {
            provider: "codex".into(),
            permission_preset: "attended".into(),
            sandbox: "read-only".into(),
            ask_for_approval: "on-request".into(),
            ..Default::default()
        };
        confine_autonomous_request(&mut careful, &cfg, true);
        assert_eq!(careful.permission_preset, "attended");
        assert_eq!(careful.sandbox, "read-only");
        assert_eq!(careful.ask_for_approval, "on-request");
        // No ceiling configured (full by default): the tier stays, raw modes go.
        cfg.child_permission_default.clear();
        let mut open = asked.clone();
        confine_autonomous_request(&mut open, &cfg, true);
        assert_eq!(open.permission_preset, "full");
        assert!(open.permission_mode.is_empty());
        // `child_full_bypass: false` holds everything to attended.
        cfg.child_full_bypass = Some(false);
        let mut held = asked;
        confine_autonomous_request(&mut held, &cfg, true);
        assert_eq!(held.permission_preset, "attended");
        // A registered AI CLI keeps its own mode handling.
        let mut registered = ChildSpawnRequest {
            provider: "fixture-plain".into(),
            permission_mode: "acceptEdits".into(),
            ..Default::default()
        };
        confine_autonomous_request(&mut registered, &cfg, true);
        // A tier that was not the AI's own (filled in from what the person
        // remembered) is not lowered, but the raw modes still go.
        cfg.child_full_bypass = None;
        cfg.child_permission_default = "bounded".into();
        let mut remembered = ChildSpawnRequest {
            provider: "codex".into(),
            permission_preset: "full".into(),
            permission_mode: "bypassPermissions".into(),
            ..Default::default()
        };
        confine_autonomous_request(&mut remembered, &cfg, false);
        assert_eq!(remembered.permission_preset, "full");
        assert!(remembered.permission_mode.is_empty());
        assert_eq!(registered.permission_mode, "acceptEdits");
    }
}
