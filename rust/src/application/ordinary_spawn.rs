//! Authenticated ordinary UI Start. Registration/session ownership stays in core.
use super::orchestration_program::{OrchestrationProgram, RoleSettings};
use super::{spawn_policy::RegistrySnapshot, wrapped_spawn::SpawnLaunchPolicy};
use crate::orchestration::child_launch::ChildLaunchServices;
use crate::{
    config::{self, ConfigStore},
    hub::task_owner::HubTaskHandle,
    orchestration::{
        child_launch::{cwd_too_broad, prompt::sanitize_inject_text},
        normal_worktree::{
            NormalWorktreeLifecycle, RecheckReport, RetainedWorktrees, WORKTREE_CLEANUP_DELETE,
            effective_worktree_cleanup, path_within, valid_worktree_cleanup,
        },
    },
    process::Cancellation,
    proto::{core::*, time::Timestamp},
    terminal::session::SessionEngine,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
mod chrome;
pub mod conversations;
#[cfg(test)]
mod conversations_tests;
mod request;
pub mod resume;
#[cfg(test)]
mod stores_tests;
pub use request::{LaunchSpec, OrdinarySpawnRequest};
#[cfg(test)]
mod resume_tests;
#[cfg(test)]
mod tests;

/// What a start opens again; checked against the policy the start resolved.
enum Reopen {
    /// A waiting Claude conversation, opened again with Chrome.
    Chrome(chrome::Resume),
    /// A stopped session's conversation (a session card's ［続ける］).
    Stopped(resume::Continue),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpawnError {
    pub status: u16,
    pub code: &'static str,
    pub detail: &'static str,
}
impl SpawnError {
    fn bad(detail: &'static str) -> Self {
        Self {
            status: 400,
            code: "bad_request",
            detail,
        }
    }
}
/// A request that does not carry the signed-in dashboard's proof (the Hub
/// token alone: the CLI, another AI, a script) may not start a terminal
/// provider declared `human_only`.
pub(crate) const DASHBOARD_REQUIRED: SpawnError = SpawnError {
    status: 403,
    code: "dashboard_required",
    detail: crate::profile::declared::HUMAN_ONLY_DASHBOARD,
};
/// An ACP definition carries an argument that approves every tool call on its
/// own: the start is refused before anything runs (`human_only_launch_refusal`).
pub(crate) const AUTO_APPROVE_REFUSED: SpawnError = SpawnError {
    status: 403,
    code: "auto_approve_refused",
    detail: crate::profile::declared::HUMAN_ONLY_AUTO_APPROVE,
};
/// A start of a terminal provider declared `human_only` is the person's own
/// interactive session, asked for by the signed-in dashboard: not a conductor,
/// not a handoff from another session, and not a headless run. Interactive
/// permission modes chosen by the person remain allowed.
fn human_only_start(
    body: &OrdinarySpawnRequest,
    from_ui: bool,
    declared: &crate::proto::provider::Definition,
) -> Result<(), SpawnError> {
    if !from_ui {
        return Err(DASHBOARD_REQUIRED);
    }
    if crate::profile::declared::human_only_launch_refusal(declared, &[] as &[&str]).is_some() {
        return Err(AUTO_APPROVE_REFUSED);
    }
    if body.orchestration
        || body.handoff_from != 0
        || config::is_headless_execution_mode(&body.execution_mode)
    {
        return Err(SpawnError {
            status: 403,
            code: "automation_refused",
            detail: crate::profile::declared::HUMAN_ONLY,
        });
    }
    Ok(())
}
/// Whether a start may carry this thinking-effort level. A built-in checks it
/// against its shipped levels, as before. A provider the person added maps the
/// level through its own definition (`launch.effort_args`, limited to
/// `launch.effort_levels` when it lists them) and keeps the built-ins' shape
/// rule, so a value that would be read as a flag (`-…`) never reaches its
/// command line. Without a mapping it takes no level.
fn valid_effort(
    provider: &str,
    effort: &str,
    definition: Option<&crate::proto::provider::EffectiveDefinition>,
) -> bool {
    if effort.is_empty() {
        return true;
    }
    let registered =
        !crate::proto::provider::BUILTIN_PROVIDER_IDS.contains(&provider) && provider != "shell";
    if !registered {
        return config::validate_effort(provider, effort).is_ok();
    }
    let Some(definition) = definition else {
        return false;
    };
    definition
        .definition
        .launch
        .as_ref()
        .is_some_and(|l| !l.effort_args.is_empty())
        && crate::core_provider_launch::interactive::valid_effort_level_shape(effort)
        && crate::profile::registry::effort_args(definition, effort).is_ok()
}
pub trait OrdinarySpawnHooks: Send + Sync {
    /// Required registration delivery owner; execute only after core accepts
    /// metadata, never against an unregistered label or an invented session ID.
    fn registered<'a>(
        &'a self,
        binding: SessionBinding,
        metadata: SpawnRegistrationMetadata,
    ) -> CoreFuture<'a, Result<(), SessionError>>;
    fn warning(&self, operation: &'static str);
}
pub struct OrdinarySpawnService {
    pub core: Arc<SessionEngine>,
    config: Arc<ConfigStore>,
    policy: Arc<dyn SpawnLaunchPolicy>,
    registry: RegistrySnapshot,
    worktrees: NormalWorktreeLifecycle,
    retained: Option<Arc<RetainedWorktrees>>,
    hooks: Arc<dyn OrdinarySpawnHooks>,
    hub_cwd: PathBuf,
    home: PathBuf,
    environment: Vec<String>,
    tasks: HubTaskHandle,
    orchestration: Option<Arc<OrchestrationProgram>>,
    /// Stopped rows whose ［続ける］ is being handled (see `resume`).
    resuming: std::sync::Mutex<std::collections::BTreeSet<DbSessionId>>,
    /// The records of the listed conversations are being read (see
    /// `conversations`).
    digesting: std::sync::atomic::AtomicBool,
    /// The conversation lines read so far, when they are not saved.
    digests: std::sync::Mutex<
        std::collections::BTreeMap<DbSessionId, crate::proto::core::SessionCardDigest>,
    >,
}
pub struct OrdinarySpawnDependencies {
    pub core: Arc<SessionEngine>,
    pub config: Arc<ConfigStore>,
    pub policy: Arc<dyn SpawnLaunchPolicy>,
    pub registry: RegistrySnapshot,
    pub worktrees: NormalWorktreeLifecycle,
    /// Worktrees kept when their session closed, judged again at Hub start.
    /// `None` keeps nothing between Hub runs.
    pub retained: Option<Arc<RetainedWorktrees>>,
    pub hooks: Arc<dyn OrdinarySpawnHooks>,
    pub hub_cwd: PathBuf,
    pub home: PathBuf,
    pub environment: Vec<String>,
    pub tasks: HubTaskHandle,
    pub orchestration: Option<Arc<OrchestrationProgram>>,
}
// Before native ownership begins, retain both the exact provider lease and
// created directory. A detached HTTP observer cannot abandon this workflow;
// an unwinding owned worker still releases admission and schedules rollback.
struct PreparationOwnership {
    core: Arc<SessionEngine>,
    lease: Option<ProviderSpawnLease>,
    worktrees: NormalWorktreeLifecycle,
    hooks: Arc<dyn OrdinarySpawnHooks>,
    tasks: HubTaskHandle,
    tree: Option<NormalWorktree>,
}
impl PreparationOwnership {
    fn transferred(&mut self) {
        self.lease = None;
        self.tree = None;
    }
}
impl Drop for PreparationOwnership {
    fn drop(&mut self) {
        if let Some(lease) = self.lease.take() {
            self.core.end_provider_spawn(lease);
        }
        if let Some(tree) = self.tree.take().filter(|tree| tree.created) {
            let worktrees = self.worktrees.clone();
            let hooks = self.hooks.clone();
            // Drop executes inside the owned Tokio worker. Cleanup remains
            // bounded by NormalWorktreeLifecycle's Git command deadlines.
            match self.tasks.effect_permit() {
                Ok(permit) => {
                    drop(permit.start(async move {
                        if worktrees.cleanup(&tree, "delete").await.is_err() {
                            hooks.warning("abandoned worktree cleanup failed");
                        }
                    }));
                }
                Err(_) => hooks.warning("abandoned worktree cleanup admission failed"),
            }
        }
    }
}
impl OrdinarySpawnService {
    pub fn new(deps: OrdinarySpawnDependencies) -> Result<Self, SpawnError> {
        if !deps.hub_cwd.is_absolute() || !deps.home.is_absolute() {
            return Err(SpawnError::bad("explicit absolute runtime paths required"));
        }
        Ok(Self {
            core: deps.core,
            config: deps.config,
            policy: deps.policy,
            registry: deps.registry,
            worktrees: deps.worktrees,
            retained: deps.retained,
            hooks: deps.hooks,
            hub_cwd: deps.hub_cwd,
            home: deps.home,
            environment: deps.environment,
            tasks: deps.tasks,
            orchestration: deps.orchestration,
            resuming: Default::default(),
            digesting: Default::default(),
            digests: Default::default(),
        })
    }
    pub async fn spawn(
        self: &Arc<Self>,
        body: OrdinarySpawnRequest,
        verified: &VerifiedConfirmationRequest,
        waiter: &HttpWaitCancellation,
        now: Timestamp,
        offset: i32,
    ) -> Result<Option<OrchestrationId>, SpawnError> {
        self.start(body, verified, waiter, now, offset, None).await
    }
    async fn start(
        self: &Arc<Self>,
        body: OrdinarySpawnRequest,
        verified: &VerifiedConfirmationRequest,
        waiter: &HttpWaitCancellation,
        now: Timestamp,
        offset: i32,
        resume: Option<Reopen>,
    ) -> Result<Option<OrchestrationId>, SpawnError> {
        if verified.auth_epoch() != self.core.auth_epoch() {
            return Err(SpawnError {
                status: 401,
                code: "unauthorized",
                detail: "authentication expired",
            });
        }
        body.validate()?;
        let service = self.clone();
        let waiter = waiter.clone();
        let from_ui = verified.from_ui();
        // Dropping TaskWaiter detaches only the HTTP observer. The retained Hub
        // request lane drains the owned worktree/native workflow at shutdown.
        let permit = self
            .tasks
            .request_permit()
            .map_err(|_| unavailable("Hub is stopping"))?;
        permit
            .start(async move {
                service
                    .spawn_owned(body, from_ui, waiter, now, offset, resume)
                    .await
            })
            .wait()
            .await
            .unwrap_or({
                Err(SpawnError {
                    status: 500,
                    code: "spawn_error",
                    detail: "spawn workflow failed",
                })
            })
    }
    async fn spawn_owned(
        &self,
        mut body: OrdinarySpawnRequest,
        from_ui: bool,
        waiter: HttpWaitCancellation,
        now: Timestamp,
        offset: i32,
        resume: Option<Reopen>,
    ) -> Result<Option<OrchestrationId>, SpawnError> {
        // Only the signed-in dashboard confirms a risk, by asking the person
        // first. A caller holding just the Hub token (a session's AI has one)
        // cannot declare its own confirmation in the body.
        if !from_ui {
            body.risk_confirmed = false;
        }
        if body.orchestration && self.orchestration.is_none() {
            return Err(unavailable("conductor launch composition is unavailable"));
        }
        let registry =
            (self.registry)().map_err(|_| unavailable("provider registry unavailable"))?;
        let definition = registry.lookup(&body.provider);
        if body.provider != "shell"
            && !definition.as_ref().is_some_and(|d| {
                d.definition.enabled.unwrap_or(true) && d.definition.launch.is_some()
            })
        {
            return Err(SpawnError::bad("invalid provider"));
        }
        let declared = registry.declared(&body.provider);
        // A provider reached over ACP is never started as a terminal session.
        if declared
            .as_ref()
            .is_some_and(crate::profile::declared::connects_over_acp)
        {
            return Err(SpawnError {
                status: 400,
                code: "acp_provider",
                detail: "this AI is reached over ACP and cannot start as a terminal session",
            });
        }
        // A terminal provider declared `human_only` starts only as a person's
        // own session from the signed-in dashboard.
        if let Some(declared) = declared.as_ref().filter(|d| d.human_only) {
            human_only_start(&body, from_ui, declared)?;
        }
        // A registered AI takes only a permission mode it declares: its
        // `*` entry would otherwise turn any name (such as `yolo`) into flags.
        if body.provider != "shell"
            && !crate::profile::store::is_builtin(&body.provider)
            && !matches!(body.permission_mode.as_str(), "" | "default")
            && let Some(declared) = declared.as_ref()
        {
            let known = declared.permissions.as_ref().is_some_and(|p| {
                p.choices.contains(&body.permission_mode)
                    || (body.permission_mode != "*" && p.modes.contains_key(&body.permission_mode))
            });
            if !known {
                return Err(SpawnError::bad("unknown permission_mode for this provider"));
            }
        }
        let lease = self
            .core
            .begin_provider_spawn(&body.provider)
            .map_err(|_| SpawnError {
                status: 409,
                code: "provider_updating",
                detail: "provider is currently updating",
            })?;
        let mut ownership = PreparationOwnership {
            core: self.core.clone(),
            lease: Some(lease.clone()),
            worktrees: self.worktrees.clone(),
            hooks: self.hooks.clone(),
            tasks: self.tasks.clone(),
            tree: None,
        };
        let prepared = self
            .prepare(
                &mut body,
                now,
                offset,
                lease.id,
                &mut ownership,
                definition.as_ref(),
            )
            .await;
        let (mut spec, policy, kind) = match prepared {
            Ok(value) => value,
            Err(error) => {
                if let Some(tree) = ownership.tree.take()
                    && self.worktrees.cleanup(&tree, "delete").await.is_err()
                {
                    self.hooks.warning("preparation worktree cleanup failed");
                }
                return Err(error);
            }
        };
        let kind = match resume {
            Some(Reopen::Chrome(source)) => source.checked_kind(&self.core, &policy)?,
            Some(Reopen::Stopped(source)) => {
                // The new row names the stopped one from its registration on.
                source.mark(&mut spec.registration_metadata);
                source.kind(kind)?
            }
            None => kind,
        };
        let metadata = spec.registration_metadata.clone();
        ownership.tree = Some(metadata.normal_worktree.clone());
        match self
            .core
            .start_wrapped(WrappedStartRequest { spec, policy, kind }, &waiter)
            .await
        {
            SpawnStartOutcome::Started { .. } => {
                ownership.transferred();
                Ok((!metadata.orchestration.0.is_empty()).then_some(metadata.orchestration))
            }
            SpawnStartOutcome::WaiterCancelled => {
                ownership.transferred();
                Err(SpawnError {
                    status: 499,
                    code: "request_cancelled",
                    detail: "request observer cancelled",
                })
            }
            SpawnStartOutcome::Failed(_) | SpawnStartOutcome::HubStopped => {
                self.startup_failed(&metadata).await;
                ownership.tree = None;
                Err(SpawnError {
                    status: 500,
                    code: "spawn_error",
                    detail: "spawn error",
                })
            }
        }
    }
    async fn prepare(
        &self,
        body: &mut OrdinarySpawnRequest,
        now: Timestamp,
        offset: i32,
        attempt: SpawnAttemptId,
        ownership: &mut PreparationOwnership,
        definition: Option<&crate::proto::provider::EffectiveDefinition>,
    ) -> Result<(WrappedSpawnSpec, ResolvedSpawnPolicy, WrappedStartKind), SpawnError> {
        let headless = definition.is_some_and(|d| {
            d.definition
                .launch
                .as_ref()
                .is_some_and(|l| l.headless.is_some())
        });
        let cfg = self
            .config
            .snapshot()
            .map_err(|_| unavailable("spawn configuration unavailable"))?
            .config;
        body.effort = body.effort.trim().to_owned();
        body.execution_mode = config::normalize_execution_mode(&body.execution_mode);
        body.permission_preset = config::normalize_permission_preset(&body.permission_preset);
        if !valid_effort(&body.provider, &body.effort, definition) {
            return Err(SpawnError::bad("invalid effort"));
        }
        config::validate_permission_preset(&body.permission_preset)
            .map_err(|_| SpawnError::bad("invalid permission_preset"))?;
        body.execution_mode = config::resolve_execution_mode(
            &body.execution_mode,
            headless || config::headless_def_for(&body.provider, Some(&cfg)).is_some(),
            config::LAUNCH_ORIGIN_UI,
            false,
        )
        .map_err(|_| SpawnError::bad("unsupported execution_mode"))?;
        // A network share or device path would make this machine contact
        // another host just to check the folder.
        crate::files::scope::local_spelling(&body.cwd)
            .map_err(|_| SpawnError::bad("cwd must be a local folder"))?;
        let raw = if body.cwd.is_empty() {
            self.hub_cwd.clone()
        } else {
            PathBuf::from(&body.cwd)
        };
        let cwd = if raw.is_absolute() {
            raw
        } else {
            self.hub_cwd.join(raw)
        };
        if !cwd.is_dir() {
            return Err(SpawnError::bad("cwd does not exist or is not a directory"));
        }
        if cwd_too_broad(&cwd, Some(&self.home)) {
            return Err(SpawnError::bad(
                "cwd is too broad (system root or home root)",
            ));
        }
        if !body.subscription_profile_id.trim().is_empty() && body.provider == "shell" {
            return Err(SpawnError::bad(
                "shell sessions do not use subscription profiles",
            ));
        }
        if !body.subscription_profile_id.trim().is_empty()
            && cfg.is_custom_provider_id(&body.provider)
        {
            return Err(SpawnError::bad(
                "custom providers do not use subscription profiles",
            ));
        }
        let mut grants = InternalSpawnGrants::default();
        if body.provider != "shell" && !body.permission_preset.is_empty() {
            let preset = crate::orchestration::child_options::permission_preset_approval(
                &body.provider,
                &body.permission_preset,
                &cfg.orchestration,
            );
            // A bounded request takes the tier's own mode: one named next to
            // it (`acceptEdits`, a wider sandbox) would loosen the tier while
            // its tool list is still granted (audit D02).
            let bounded = preset.tier == config::PERMISSION_PRESET_BOUNDED;
            if bounded || body.permission_mode.is_empty() {
                body.permission_mode = preset.permission_mode;
            }
            if bounded || body.sandbox.is_empty() {
                body.sandbox = preset.sandbox;
            }
            if bounded || body.ask_for_approval.is_empty() {
                body.ask_for_approval = preset.ask_for_approval;
            }
            // The bounded tier is itself the limit the person accepted; a
            // request cannot declare any other confirmation on its own.
            if bounded {
                body.risk_confirmed = true;
            }
            grants = InternalSpawnGrants::from_config(preset.allowed_tools);
        }
        let mut spec = body.spec(cwd, attempt, grants);
        // Policy resolves profile/route/model exactly once before worktree or
        // pending metadata. Start consumes this exact policy without reselecting.
        let policy = if body.provider == "shell" {
            // Source shell early path uses hubSpawnEnv directly and bypasses
            // AI route/profile/model/probe and last-model work entirely.
            ResolvedSpawnPolicy {
                base_environment: self.environment.clone(),
                route_environment: vec![],
                subscription_environment: vec![],
                effective_route: String::new(),
                current_model: String::new(),
                resolved_model: String::new(),
                effort_args: vec![],
                ordinary_model_args: vec![],
                ordinary_permission_args: vec![],
            }
        } else {
            self.policy
                .resolve(&spec, &self.environment)
                .map_err(policy_error)?
        };
        if risk(&spec, &policy) {
            return Err(SpawnError {
                status: 400,
                code: "risk_confirmation_required",
                detail: "risk confirmation required",
            });
        }
        let prefs = self
            .config
            .snapshot()
            .map_err(|_| unavailable("spawn configuration unavailable"))?
            .config
            .user_prefs
            .spawn;
        let cleanup = effective_worktree_cleanup(if body.worktree_cleanup.is_empty() {
            &prefs.worktree_cleanup
        } else {
            &body.worktree_cleanup
        })
        .to_owned();
        let mut prompt = sanitize_inject_text(&body.initial_prompt).trim().to_owned();
        let mut limit = prompt.len().min(8192);
        while !prompt.is_char_boundary(limit) {
            limit -= 1;
        }
        prompt.truncate(limit);
        let stamp = i128::from(now.unix_seconds()) * 1_000_000_000 + i128::from(now.subsec_nanos());
        if body.isolate_worktree.unwrap_or(prefs.worktree_auto) {
            if spec.label.is_empty() {
                spec.label = format!("worktree-{stamp}");
            }
            let tree = self
                .worktrees
                .prepare(&spec.cwd, &spec.label, now, offset)
                .await
                .map_err(|_| SpawnError {
                    status: 400,
                    code: "worktree_error",
                    detail: "worktree error",
                })?;
            ownership.tree = Some(tree.clone());
            spec.cwd = PathBuf::from(&tree.path);
            spec.registration_metadata.worktree_branch = tree.branch.clone();
            spec.registration_metadata.normal_worktree = tree;
            spec.registration_metadata.worktree_cleanup = cleanup;
            spec.registration_metadata.spawned_at = Some(now);
        }
        if body.orchestration {
            let owner = self
                .orchestration
                .as_ref()
                .expect("conductor owner checked");
            let roles = body.orchestration_roles.as_ref().map(|roles| {
                roles
                    .iter()
                    .map(|(role, settings)| {
                        (
                            role.clone(),
                            settings.as_ref().map(|settings| RoleSettings {
                                provider: settings.provider.clone(),
                                model: settings.model.clone(),
                                subscription: settings.subscription.clone(),
                                effort: settings.effort.clone(),
                                execution_mode: settings.execution_mode.clone(),
                                permission_preset: settings.permission_preset.clone(),
                            }),
                        )
                    })
                    .collect()
            });
            spec.registration_metadata.orchestration = owner
                .reserve_conductor(&mut spec.label, roles.as_ref(), now)
                .map_err(|error| match error {
                    SessionError::InvalidRequest(detail)
                        if detail == "invalid orchestration role provider" =>
                    {
                        SpawnError::bad("invalid orchestration role provider")
                    }
                    SessionError::InvalidRequest(_) => {
                        SpawnError::bad("invalid orchestration role model")
                    }
                    _ => unavailable("conductor reservation unavailable"),
                })?;
            spec.registration_metadata.spawned_at = Some(now);
        }
        if !prompt.is_empty() || body.orchestration {
            if spec.label.is_empty() {
                spec.label = format!("spawn-{stamp}");
            }
            let launch = config::is_headless_execution_mode(&spec.execution_mode)
                || (config::launch_prompt_via_arg(&spec.provider)
                    && self.orchestration.as_ref().is_some_and(|owner| {
                        owner.launch_arg_usable(&spec.provider).unwrap_or(false)
                    }));
            if launch {
                spec.initial_prompt = if body.orchestration {
                    self.orchestration
                        .as_ref()
                        .expect("conductor owner checked")
                        .conductor_prompt(&spec.registration_metadata.orchestration)
                } else {
                    prompt.clone()
                };
            } else if !prompt.is_empty() {
                spec.registration_metadata.initial_prompt = prompt.clone();
            }
            if !prompt.is_empty() {
                spec.registration_metadata.handoff_from = LiveSessionId(body.handoff_from);
            }
            spec.registration_metadata.prompt_at_launch = launch;
            spec.registration_metadata.spawned_at = Some(now);
        }
        let delegation = body.delegation.unwrap_or(prefs.delegation_auto);
        let kind = if body.provider == "shell" {
            WrappedStartKind::Bare
        } else {
            WrappedStartKind::OrdinaryAi { delegation }
        };
        // Saved on the session's row, for starting the same conversation again
        // with the same settings (the values resolved above, not the raw body).
        spec.registration_metadata.launch_spec = LaunchSpec::of(body, delegation).to_json();
        Ok((spec, policy, kind))
    }
    pub async fn registered(
        &self,
        binding: SessionBinding,
        metadata: SpawnRegistrationMetadata,
    ) -> Result<(), SessionError> {
        self.hooks.registered(binding, metadata).await
    }
    pub async fn startup_failed(&self, metadata: &SpawnRegistrationMetadata) {
        if self
            .worktrees
            .cleanup(&metadata.normal_worktree, "delete")
            .await
            .is_err()
        {
            self.hooks.warning("unregistered worktree cleanup failed");
        }
    }
    /// Cleanup runs several Git commands, so it runs as a Hub-owned effect and
    /// never holds the caller (the UI socket's receive loop). A tree that
    /// stays is remembered for the next Hub start.
    pub async fn dismissed(&self, snapshot: &SessionSnapshot) {
        let tree = snapshot.normal_worktree.clone();
        let policy = snapshot.worktree_cleanup.clone();
        if !tree.created || effective_worktree_cleanup(&policy) != WORKTREE_CLEANUP_DELETE {
            return;
        }
        let worktrees = self.worktrees.clone();
        let retained = self.retained.clone();
        let hooks = self.hooks.clone();
        let core = self.core.clone();
        match self.tasks.effect_permit() {
            Ok(permit) => {
                drop(permit.start(async move {
                    // The dismissed session has already left the core, so only
                    // another live session inside the tree keeps it.
                    let in_use = move |path: &Path| session_uses(&core, path);
                    let result = worktrees.cleanup_guarded(&tree, &policy, &in_use).await;
                    settle_dismissed(&tree, result, retained.as_deref(), hooks.as_ref());
                }));
            }
            Err(_) => self
                .hooks
                .warning("dismissed worktree cleanup admission failed"),
        }
    }
    /// Startup recheck of the remembered worktrees (see `recheck_retained`).
    /// The caller waits first so wrappers that outlived the previous Hub can
    /// reattach; a tree any live session uses is never removed.
    pub async fn recheck_retained_worktrees(&self, cancel: &Cancellation) -> RecheckReport {
        let Some(store) = &self.retained else {
            return RecheckReport::default();
        };
        let core = self.core.clone();
        let in_use = move |path: &Path| session_uses(&core, path);
        let report = self
            .worktrees
            .recheck_retained(store, &in_use, cancel)
            .await;
        if report.store_failed {
            self.hooks.warning("retained worktree list unavailable");
        }
        report
    }
}
/// Every session the core holds, connected or waiting for its wrapper to
/// reattach, counts; usage probes are excluded by `snapshots`.
fn session_uses(core: &SessionEngine, path: &Path) -> bool {
    core.snapshots()
        .iter()
        .any(|session| !session.cwd.is_empty() && path_within(Path::new(&session.cwd), path))
}
fn settle_dismissed(
    tree: &NormalWorktree,
    result: Result<(), String>,
    retained: Option<&RetainedWorktrees>,
    hooks: &dyn OrdinarySpawnHooks,
) {
    let recorded = match result {
        Ok(()) => retained.map(|store| store.forget(&tree.path)),
        Err(_) => {
            hooks.warning("dismissed worktree cleanup failed");
            retained
                .filter(|_| Path::new(&tree.path).is_dir())
                .map(|store| store.remember(tree))
        }
    };
    if matches!(recorded, Some(Err(_))) {
        hooks.warning("retained worktree list unavailable");
    }
}
pub(crate) fn policy_error(error: std::io::Error) -> SpawnError {
    use super::spawn_policy::{PolicyFailureStage, failure_stage};
    match failure_stage(&error) {
        Some(PolicyFailureStage::Route) => SpawnError {
            status: 400,
            code: "route_error",
            detail: "route error",
        },
        _ => SpawnError {
            status: 400,
            code: "invalid_subscription",
            detail: "subscription profile error",
        },
    }
}
fn unavailable(detail: &'static str) -> SpawnError {
    SpawnError {
        status: 503,
        code: "not_ready",
        detail,
    }
}
fn risk(spec: &WrappedSpawnSpec, policy: &ResolvedSpawnPolicy) -> bool {
    if spec.risk_confirmed || spec.provider == "shell" {
        return false;
    }
    let changed = !policy.resolved_model.trim().is_empty()
        && policy.resolved_model.trim() != policy.current_model.trim();
    match spec.provider.as_str() {
        "claude" => {
            spec.model_selection == "required"
                || changed
                || spec.permission_mode == "bypassPermissions"
        }
        "codex" => {
            spec.model_selection == "required"
                || changed
                || spec.sandbox == "danger-full-access"
                || spec.ask_for_approval == "never"
        }
        "opencode" | "command-code" => spec.permission_mode == "bypassPermissions",
        // The other built-ins never pass a permission mode on an ordinary
        // start. A registered AI CLI does (its declared `bypassPermissions`
        // arguments), so the person's confirmation is required for it too.
        id if crate::profile::store::is_builtin(id) => false,
        // Whatever the mode is called, the arguments it resolves to decide.
        _ => {
            spec.permission_mode == "bypassPermissions"
                || crate::profile::declared::auto_approve_arg(&policy.ordinary_permission_args)
                    .is_some()
        }
    }
}
