use super::{
    assets, auth,
    http::{Request, Response, random_hex},
    pin::AuthService,
    settings,
};
use crate::{
    config::{ConfigStore, RuntimePaths},
    proto::core::{CoreEffects, LiveSessionId, SessionCore, SessionStorage},
};
use serde_json::json;
use std::sync::Arc;

pub struct ServiceRouter {
    pub config: Arc<ConfigStore>,
    pub paths: RuntimePaths,
    pub auth: AuthService,
    pub(crate) child_tokens: super::child_token::ChildTokens,
    pub(crate) core: Option<Arc<dyn SessionCore>>,
    bound_port: u16,
    memos: Option<Arc<crate::routine::memo::MemoManager>>,
    files: Option<Arc<crate::files::FilesService>>,
    storage: Option<Arc<dyn SessionStorage>>,
    workspace: Option<Arc<dyn crate::files::WorkspaceReads>>,
    approvals: Option<ApprovalRoutes>,
    routines: Option<Arc<super::routines::RoutineHttp>>,
    board_handoffs: Option<Arc<super::board_handoff_routes::BoardHandoffHttp>>,
    board_runs: Option<Arc<super::board_run_routes::BoardRunHttp>>,
    confirmations: Option<Arc<super::confirmations::ConfirmationHttp>>,
    children: Option<Arc<super::child_routes::ChildHttp>>,
    iris_execution: Option<Arc<super::iris_execution::IrisExecutionHttp>>,
    child_controls: Option<Arc<super::child_control::ChildControl>>,
    relay: Option<Arc<super::relay_routes::RelayHttp>>,
    auto_approval: Option<Arc<super::auto_approval::AutoApprovalHttp>>,
    handoff: Option<Arc<super::handoff_routes::HandoffHttp>>,
    tasks: Option<super::task_owner::HubTaskHandle>,
    sessions: Option<SessionRoutes>,
    providers: Option<ProviderRoutes>,
    cli_versions: Option<Arc<super::cli_version::CliVersionHttp>>,
    cli_compatibility: Option<Arc<crate::application::cli_compatibility::CliCompatibilityService>>,
    models: Option<Arc<crate::application::main_program::model_catalog::ModelsCatalog>>,
    host: Option<Arc<super::host_routes::HostHttp>>,
    servers: Option<Arc<super::server_routes::ServerHttp>>,
    slash: Option<Arc<super::slash_routes::SlashHttp>>,
    subscriptions: Option<Arc<super::subscription_routes::SubscriptionHttp>>,
    usage: Option<Arc<super::usage_routes::UsageHttp>>,
    updates: Option<Arc<super::update_routes::UpdateHttp>>,
    runtime: Option<(Arc<super::runtime_routes::NetHints>, String)>,
    links: Option<Arc<crate::application::link_defaults::LinkDefaults>>,
    push: Option<Arc<super::push_routes::PushHttp>>,
    security: Option<Arc<crate::application::push::security::SecurityNotifications>>,
    icons: Option<Arc<super::icon_routes::IconHttp>>,
    diagnostics: Option<Arc<super::diagnostic_routes::DiagnosticHttp>>,
    agent_history: Option<Arc<super::agent_history_routes::AgentHistoryHttp>>,
    acp: Option<Arc<super::acp_routes::AcpHttp>>,
    grid: Option<Arc<super::grid_spawn_routes::GridHttp>>,
    mobile: Option<Arc<super::mobile_routes::MobileHttp>>,
    patterns: Option<Arc<super::approval_pattern_routes::ApprovalPatternHttp>>,
    instruction_rules: Option<Arc<super::approval_status_routes::ApprovalStatusHttp>>,
    spawn: Option<(Arc<super::spawn_routes::SpawnHttp>, Arc<SpawnOffset>)>,
    session_cards: Option<Arc<super::session_card_routes::SessionCardHttp>>,
    settings_published: Option<Arc<SettingsPublished>>,
    notifications: Option<Arc<crate::notify::Manager>>,
    assets: Option<Arc<dyn assets::AssetSource>>,
    shutdown: Option<Arc<super::lifecycle::ShutdownOwner>>,
    hub_launch: Option<Arc<dyn crate::application::hub_launch::LaunchProbe>>,
    tray_migrate: Option<Arc<dyn crate::application::hub_launch::TrayMigration>>,
    push_presence: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
}
pub type ProviderCommandFound = dyn Fn(&str) -> bool + Send + Sync;
pub type SpawnOffset = dyn Fn() -> i32 + Send + Sync;
pub type SettingsPublished = dyn Fn(&str, &crate::config::Config) + Send + Sync;
pub type ProviderWarning =
    dyn Fn(&'static str, &str, &crate::profile::store::StoreError) + Send + Sync;
/// Called after a registry mutation succeeded and the registry was reloaded
/// (the same moment `providers_updated` is broadcast).
/// What the provider routes did beyond answering: a change applied after the person
/// approved it, and/or the id of a change that just started waiting for them.
type ProviderFollowup = (Option<(Request, Response)>, Option<String>);
pub type ProviderChanged = dyn Fn(&super::provider_routes::ProviderChange) + Send + Sync;
struct ProviderRoutes {
    confirmations: Arc<super::provider_confirmations::ProviderConfirmations>,
    store: Arc<crate::profile::store::ProviderRegistryStore>,
    command_found: Arc<ProviderCommandFound>,
    warning: Arc<ProviderWarning>,
    changed: Option<Arc<ProviderChanged>>,
}
pub type InfoFactory = dyn Fn(&super::session_routes::SessionHttp, &crate::config::Config) -> Result<Dispatch, Response>
    + Send
    + Sync;
struct SessionRoutes {
    http: Arc<super::session_routes::SessionHttp>,
    info: Arc<InfoFactory>,
    effects: Arc<dyn crate::proto::core::CoreEffectSink>,
}
struct ApprovalRoutes {
    actions: Arc<super::approval_actions::ApprovalActionHttp>,
    rules: Arc<dyn super::approval_actions::ApprovalBatchRules>,
}
/// Side effects must be driven by the actual WebSocket owner, in order, before
/// acknowledging an auth revocation. They are never dropped inside the router.
pub struct Dispatch {
    pub response: Response,
    pub effects: CoreEffects,
}
impl Dispatch {
    fn response(response: Response) -> Self {
        Self {
            response,
            effects: CoreEffects::default(),
        }
    }
}
impl ServiceRouter {
    /// Header-only authentication before the transport reads any request body.
    /// Handler entry repeats this check against a fresh config snapshot so a
    /// concurrent revocation cannot authorize a request that was still reading.
    pub fn preflight(&self, request: &Request, now: i64) -> Result<(), Response> {
        self.preflight_authority(request, now)
            .map(|_| ())
            .map_err(|error| {
                if request.path == "/api/info" {
                    error.no_store()
                } else {
                    error
                }
            })
    }
    fn preflight_authority(
        &self,
        request: &Request,
        now: i64,
    ) -> Result<Option<crate::proto::core::SessionBinding>, Response> {
        // The picker's own credential, checked before any other: no Hub token,
        // child credential or trusted network stands in for it.
        if super::board_run_routes::is_route(&request.path) {
            return match &self.board_runs {
                Some(owner) => owner.preflight(request).map(|()| None),
                None => Err(Response::error(
                    503,
                    "board_runs_unavailable",
                    "board runs are not initialized",
                )
                .no_store()),
            };
        }
        if !auth::presents_child_token(request) {
            self.preflight_inner(request, now)?;
            return Ok(None);
        }
        let refused =
            || Response::error(401, "unauthorized", "session credential refused").no_store();
        let token = auth::bearer(request);
        let id = super::child_token::session(token).ok_or_else(refused)?;
        if !request.query("token").is_empty() || auth::logically_remote(request) {
            return Err(refused());
        }
        let methods = if request.path == super::usage_routes::PATH {
            &["POST"][..]
        } else {
            let parent = super::confirmations::parent_path(&request.path).map_err(|_| refused())?;
            if id.0 != parent {
                return Err(refused());
            }
            match request.path.rsplit('/').next() {
                Some("spawn-child" | "send-child" | "close-child" | "relay-stop") => &["POST"][..],
                Some("relay") => &["GET", "POST"][..],
                _ => return Err(refused()),
            }
        };
        let config = self
            .config
            .snapshot()
            .map_err(|_| Response::error(500, "internal", "configuration unavailable"))?
            .config;
        let details = self
            .core
            .as_ref()
            .and_then(|core| core.details(id))
            .filter(|details| {
                details.connected
                    && self
                        .child_tokens
                        .valid(token, &config.token, details.binding)
            })
            .ok_or_else(refused)?;
        // The credential is issued to a wrapper during its authenticated local
        // registration. Its proof of locality applies only to these operations.
        auth::guard_shape(request, &config, i64::from(self.bound_port), methods)?;
        Ok(Some(details.binding))
    }
    fn preflight_inner(&self, request: &Request, now: i64) -> Result<(), Response> {
        if request.path == super::iris_execution::PATH {
            return self
                .iris_execution
                .as_ref()
                .ok_or_else(|| {
                    Response::error(
                        503,
                        "iris_execution_not_configured",
                        "Execution contract is not configured",
                    )
                    .no_store()
                })?
                .preflight(request);
        }
        if let Some(response) = provider_early_response(request) {
            return Err(response);
        }
        if assets::is_static(&request.path)
            || request.path == "/"
            || (!request.path.starts_with("/api/")
                && request.path != "/ws"
                && !request.path.starts_with("/approval-patterns/"))
        {
            return Ok(());
        }
        let snapshot = self
            .config
            .snapshot()
            .map_err(|_| Response::error(500, "internal", "configuration unavailable"))?;
        let config = &snapshot.config;
        let port = i64::from(self.bound_port);
        if let Some(error) = session_prefix_error(request, config) {
            return Err(error);
        }
        if super::confirmations::is_confirmation_route(&request.path)
            || super::child_routes::is_spawn_route(&request.path)
            || super::child_control::is_control_route(&request.path)
        {
            // Go handleSessionAPI checks token, path shape and ID before the
            // endpoint's ordinary method/Host/Origin/PIN guard.
            if !auth::token_or_trusted(request, config) {
                return Err(Response::error(401, "unauthorized", "unauthorized"));
            }
            super::confirmations::parent_path(&request.path)?;
        }
        if super::session_routes::is_metadata_route(&request.path) {
            if !auth::token_or_trusted(request, config) {
                return Err(Response::error(401, "unauthorized", "unauthorized"));
            }
            super::session_routes::metadata_path(&request.path)?;
        }
        if request.path.starts_with("/api/approval-action/") {
            super::approval_actions::one_tap_token(&request.path)?;
            super::http::require_method(request, &["POST"])?;
            auth::require_host(request, config, port)?;
            return auth::require_origin(request, config, port);
        }
        if request.path == super::hub_proof::PATH {
            // Asked before the page sends anything secret (audit K06).
            super::http::require_method(request, &["GET"])?;
            return auth::require_host(request, config, port);
        }
        if request.path == "/api/auth/tailscale" {
            // Tailscale's identity stands in for the token here; the handler
            // checks it (`pin::tailscale`). No body is read.
            super::http::require_method(request, &["POST"])?;
            auth::require_host(request, config, port)?;
            return auth::require_origin(request, config, port);
        }
        if request.path == "/api/auth/launch" {
            // The launch code stands in for the token here (U04).
            super::http::require_method(request, &["POST"])?;
            auth::require_host(request, config, port)?;
            auth::require_origin(request, config, port)?;
            // A code is redeemed only on this machine; a request from
            // elsewhere is answered before its body is read (audit N28), with
            // the answer the handler gives it.
            if auth::logically_remote(request) {
                return Err(
                    Response::error(401, "launch_refused", "launch code refused").no_store(),
                );
            }
            return Ok(());
        }
        let base = matches!(
            request.path.as_str(),
            "/api/auth/status" | "/api/auth/login" | "/api/auth/logout"
        );
        let methods = guard_methods(&request.path);
        if base {
            auth::guard_base(request, config, port, methods)?;
        } else {
            self.auth.guard(request, config, port, methods, now)?;
        }
        if let Some(host) = &self.host {
            host.preflight_authenticated(request)?;
        }
        if let Some(push) = &self.push {
            push.preflight_authenticated(request)?;
        }
        if let Some(icons) = &self.icons {
            icons.preflight_authenticated(request)?;
        }
        Ok(())
    }
    pub fn new(
        config: Arc<ConfigStore>,
        paths: RuntimePaths,
        core: Arc<dyn SessionCore>,
        bound_port: u16,
    ) -> std::io::Result<Self> {
        validate_bound_port(&paths, bound_port)?;
        Ok(Self {
            config,
            paths,
            auth: AuthService::default(),
            child_tokens: Default::default(),
            core: Some(core),
            bound_port,
            memos: None,
            files: None,
            storage: None,
            workspace: None,
            approvals: None,
            routines: None,
            board_handoffs: None,
            board_runs: None,
            confirmations: None,
            children: None,
            iris_execution: None,
            child_controls: None,
            relay: None,
            auto_approval: None,
            handoff: None,
            tasks: None,
            sessions: None,
            providers: None,
            cli_versions: None,
            cli_compatibility: None,
            models: None,
            host: None,
            servers: None,
            slash: None,
            subscriptions: None,
            usage: None,
            updates: None,
            runtime: None,
            links: None,
            push: None,
            security: None,
            icons: None,
            diagnostics: None,
            agent_history: None,
            acp: None,
            grid: None,
            mobile: None,
            patterns: None,
            instruction_rules: None,
            spawn: None,
            session_cards: None,
            settings_published: None,
            notifications: None,
            assets: None,
            shutdown: None,
            hub_launch: None,
            tray_migrate: None,
            push_presence: None,
        })
    }
    pub fn with_provider_routes(
        mut self,
        store: Arc<crate::profile::store::ProviderRegistryStore>,
        command_found: Arc<ProviderCommandFound>,
        warning: Arc<ProviderWarning>,
    ) -> Self {
        self.providers = Some(ProviderRoutes {
            confirmations: Arc::default(),
            store,
            command_found,
            warning,
            changed: None,
        });
        self
    }
    /// Must follow `with_provider_routes`. Lets another owner (approval phrases)
    /// follow a registration made while the Hub runs.
    pub fn with_provider_changed(mut self, changed: Arc<ProviderChanged>) -> Self {
        if let Some(providers) = self.providers.as_mut() {
            providers.changed = Some(changed);
        }
        self
    }
    /// Must follow `with_provider_routes`. Replaces the queue of changes that
    /// wait for the person (tests use a short lifetime).
    pub fn with_provider_confirmations(
        mut self,
        confirmations: Arc<super::provider_confirmations::ProviderConfirmations>,
    ) -> Self {
        if let Some(providers) = self.providers.as_mut() {
            providers.confirmations = confirmations;
        }
        self
    }
    pub fn with_cli_versions(mut self, versions: Arc<super::cli_version::CliVersionHttp>) -> Self {
        self.cli_versions = Some(versions);
        self
    }
    pub fn with_spawn(
        mut self,
        spawn: Arc<super::spawn_routes::SpawnHttp>,
        offset: Arc<dyn Fn() -> i32 + Send + Sync>,
    ) -> Self {
        self.spawn = Some((spawn, offset));
        self
    }
    /// The stopped sessions' cards and their ［続ける］ / ×. Starts use the
    /// offset of `with_spawn`.
    pub fn with_session_cards(
        mut self,
        cards: Arc<super::session_card_routes::SessionCardHttp>,
    ) -> Self {
        self.session_cards = Some(cards);
        self
    }
    pub fn with_settings_published(mut self, published: Arc<SettingsPublished>) -> Self {
        self.settings_published = Some(published);
        self
    }
    pub fn with_notifications(mut self, notifications: Arc<crate::notify::Manager>) -> Self {
        self.notifications = Some(notifications);
        self
    }
    pub fn with_models(
        mut self,
        models: Arc<crate::application::main_program::model_catalog::ModelsCatalog>,
    ) -> Self {
        self.models = Some(models);
        self
    }
    pub fn with_host(mut self, host: Arc<super::host_routes::HostHttp>) -> Self {
        self.host = Some(host);
        self
    }
    pub fn with_assets(mut self, source: Arc<dyn assets::AssetSource>) -> Self {
        self.assets = Some(source);
        self
    }
    pub fn with_shutdown(mut self, shutdown: Arc<super::lifecycle::ShutdownOwner>) -> Self {
        self.shutdown = Some(shutdown);
        self
    }
    pub fn with_hub_launch(
        mut self,
        probe: Arc<dyn crate::application::hub_launch::LaunchProbe>,
    ) -> Self {
        self.hub_launch = Some(probe);
        self
    }
    pub fn with_tray_migrate(
        mut self,
        migration: Arc<dyn crate::application::hub_launch::TrayMigration>,
    ) -> Self {
        self.tray_migrate = Some(migration);
        self
    }
    pub fn with_push_presence(mut self, presence: Arc<dyn Fn() -> bool + Send + Sync>) -> Self {
        self.push_presence = Some(presence);
        self
    }
    pub fn with_session_routes(
        mut self,
        http: Arc<super::session_routes::SessionHttp>,
        info: Arc<InfoFactory>,
        effects: Arc<dyn crate::proto::core::CoreEffectSink>,
    ) -> Self {
        self.sessions = Some(SessionRoutes {
            http,
            info,
            effects,
        });
        self
    }
    pub fn with_approval_actions(
        mut self,
        actions: Arc<super::approval_actions::ApprovalActionHttp>,
        rules: Arc<dyn super::approval_actions::ApprovalBatchRules>,
    ) -> Self {
        self.approvals = Some(ApprovalRoutes { actions, rules });
        self
    }
    pub fn with_task_owner(mut self, tasks: super::task_owner::HubTaskHandle) -> Self {
        self.tasks = Some(tasks);
        self
    }
    pub fn with_confirmations(
        mut self,
        confirmations: Arc<super::confirmations::ConfirmationHttp>,
    ) -> Self {
        self.confirmations = Some(confirmations);
        self
    }
    pub fn with_children(mut self, children: Arc<super::child_routes::ChildHttp>) -> Self {
        self.children = Some(children);
        self
    }
    pub fn with_iris_execution(
        mut self,
        owner: Arc<super::iris_execution::IrisExecutionHttp>,
    ) -> Self {
        self.iris_execution = Some(owner);
        self
    }
    pub fn with_relay(mut self, relay: Arc<super::relay_routes::RelayHttp>) -> Self {
        self.relay = Some(relay);
        self
    }
    pub fn with_child_controls(
        mut self,
        controls: Arc<super::child_control::ChildControl>,
    ) -> Self {
        self.child_controls = Some(controls);
        self
    }
    pub fn with_auto_approval(
        mut self,
        owner: Arc<super::auto_approval::AutoApprovalHttp>,
    ) -> Self {
        self.auto_approval = Some(owner);
        self
    }
    pub fn with_handoff(mut self, owner: Arc<super::handoff_routes::HandoffHttp>) -> Self {
        self.handoff = Some(owner);
        self
    }
    pub fn with_servers(mut self, owner: Arc<super::server_routes::ServerHttp>) -> Self {
        self.servers = Some(owner);
        self
    }
    pub fn with_slash_commands(mut self, owner: Arc<super::slash_routes::SlashHttp>) -> Self {
        self.slash = Some(owner);
        self
    }
    pub fn with_subscriptions(
        mut self,
        owner: Arc<super::subscription_routes::SubscriptionHttp>,
    ) -> Self {
        self.subscriptions = Some(owner);
        self
    }
    pub fn with_session_usage(mut self, owner: Arc<super::usage_routes::UsageHttp>) -> Self {
        self.usage = Some(owner);
        self
    }
    pub fn with_cli_updates(mut self, owner: Arc<super::update_routes::UpdateHttp>) -> Self {
        self.updates = Some(owner);
        self
    }
    pub fn with_cli_compatibility(
        mut self,
        owner: Arc<crate::application::cli_compatibility::CliCompatibilityService>,
    ) -> Self {
        self.cli_compatibility = Some(owner);
        self
    }
    pub fn with_runtime_observations(
        mut self,
        hints: Arc<super::runtime_routes::NetHints>,
        shell: String,
    ) -> Self {
        self.runtime = Some((hints, shell));
        self
    }
    pub fn with_link_defaults(
        mut self,
        links: Arc<crate::application::link_defaults::LinkDefaults>,
    ) -> Self {
        self.links = Some(links);
        self
    }
    pub fn with_push(mut self, owner: Arc<super::push_routes::PushHttp>) -> Self {
        self.push = Some(owner);
        self
    }
    pub fn with_security(
        mut self,
        owner: Arc<crate::application::push::security::SecurityNotifications>,
    ) -> Self {
        self.security = Some(owner);
        self
    }
    pub(crate) fn note_authenticated_remote(
        &self,
        request: &Request,
        via: &str,
        now: crate::proto::time::Timestamp,
    ) {
        if let Some(owner) = &self.security {
            owner.note_authenticated(request, via, now);
        }
    }
    pub fn with_provider_assets(mut self, icons: Arc<super::icon_routes::IconHttp>) -> Self {
        self.icons = Some(icons);
        self
    }
    pub fn with_diagnostics(
        mut self,
        owner: Arc<super::diagnostic_routes::DiagnosticHttp>,
    ) -> Self {
        self.diagnostics = Some(owner);
        self
    }
    pub fn with_agent_history(
        mut self,
        owner: Arc<super::agent_history_routes::AgentHistoryHttp>,
    ) -> Self {
        self.agent_history = Some(owner);
        self
    }
    /// ACP sessions (`/api/acp/...`); reachable only with the dashboard's proof.
    pub fn with_acp_sessions(mut self, owner: Arc<super::acp_routes::AcpHttp>) -> Self {
        self.acp = Some(owner);
        self
    }
    pub fn with_grid(mut self, owner: Arc<super::grid_spawn_routes::GridHttp>) -> Self {
        self.grid = Some(owner);
        self
    }
    pub fn with_mobile(mut self, owner: Arc<super::mobile_routes::MobileHttp>) -> Self {
        self.mobile = Some(owner);
        self
    }
    pub fn with_approval_patterns(
        mut self,
        owner: Arc<super::approval_pattern_routes::ApprovalPatternHttp>,
    ) -> Self {
        self.patterns = Some(owner);
        self
    }
    pub fn with_instruction_rules(
        mut self,
        owner: Arc<super::approval_status_routes::ApprovalStatusHttp>,
    ) -> Self {
        self.instruction_rules = Some(owner);
        self
    }
    pub fn with_routines(mut self, routines: Arc<super::routines::RoutineHttp>) -> Self {
        self.routines = Some(routines);
        self
    }
    pub fn with_board_handoffs(
        mut self,
        owner: Arc<super::board_handoff_routes::BoardHandoffHttp>,
    ) -> Self {
        self.board_handoffs = Some(owner);
        self
    }
    /// Board runs (`/api/board-runs`): the picker's writer key, never the
    /// Hub's token (`board_run_routes`).
    pub fn with_board_runs(mut self, owner: Arc<super::board_run_routes::BoardRunHttp>) -> Self {
        self.board_runs = Some(owner);
        self
    }
    /// The dashboard's proof: the Hub token itself, the signed UI cookie this
    /// Hub handed out, plus same-origin Fetch Metadata and an allowed Origin (a
    /// same-origin read carries no Origin; see `auth::dashboard_fetch`).
    /// Provider credentials cannot claim it, and neither can a request let in
    /// without the token (`allow_loopback_without_token`, followups stage 0).
    fn ui_proof(
        &self,
        request: &Request,
        now: i64,
        epoch: Option<crate::proto::core::AuthEpoch>,
    ) -> Option<crate::proto::core::VerifiedUiOrigin> {
        if auth::presents_child_token(request) {
            return None;
        }
        self.config.snapshot().ok().and_then(|snapshot| {
            let config = snapshot.config;
            let bound = super::pin::presents_hub_token(request, &config)
                && self.auth.valid_ui_cookie(request, &config, now)
                && auth::dashboard_fetch(
                    request,
                    i64::from(self.bound_port),
                    &config.hub.allowed_hosts,
                );
            epoch
                .filter(|_| bound)
                .map(crate::proto::core::VerifiedUiOrigin::after_server_verification)
        })
    }
    pub(crate) fn owned_request_permit(
        &self,
    ) -> Result<super::task_owner::OwnedTaskPermit, crate::proto::core::SessionError> {
        self.tasks
            .as_ref()
            .ok_or(crate::proto::core::SessionError::Shutdown)?
            .request_permit()
    }
    pub(crate) async fn handle_owned_async_at(
        &self,
        request: &Request,
        at: crate::proto::time::Timestamp,
        cancellation: &crate::proto::core::TaskCancellation,
        waiter: &crate::proto::core::HttpWaitCancellation,
    ) -> Dispatch {
        let epoch = self.core.as_ref().map(|core| core.auth_epoch());
        let now = at
            .duration_since(crate::proto::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        let scoped = match self.preflight_authority(request, now) {
            Ok(scoped) => scoped,
            Err(error) => return Dispatch::response(error),
        };
        if request.path == super::iris_execution::PATH {
            return Dispatch::response(
                self.iris_execution
                    .as_ref()
                    .expect("preflight checked owner")
                    .handle_authenticated_async(request, now)
                    .await,
            );
        }
        if super::board_run_routes::is_route(&request.path) {
            return Dispatch::response(
                self.board_runs
                    .as_ref()
                    .expect("preflight checked owner")
                    .handle_authenticated(request)
                    .await,
            );
        }
        if super::approval_pattern_routes::is_route(&request.path) {
            let Some(owner) = self.patterns.clone() else {
                return Dispatch::response(Response::error(
                    503,
                    "approval_patterns_unavailable",
                    "approval patterns unavailable",
                ));
            };
            let request = request.clone();
            let response =
                tokio::task::spawn_blocking(move || owner.handle_authenticated(&request))
                    .await
                    .unwrap_or_else(|_| {
                        Response::error(
                            500,
                            "approval_patterns_failed",
                            "approval pattern operation failed",
                        )
                    });
            return Dispatch::response(response);
        }
        if super::approval_status_routes::methods(&request.path).is_some() {
            let Some(owner) = &self.instruction_rules else {
                return Dispatch::response(Response::error(
                    503,
                    "approval_instructions_unavailable",
                    "approval instructions unavailable",
                ));
            };
            let cancel = crate::process::Cancellation::default();
            let operation = owner.handle_authenticated(request, &cancel);
            tokio::pin!(operation);
            let response = tokio::select! {
                response=&mut operation=>response,
                _=cancellation.token().cancelled()=>{cancel.cancel();operation.await},
            };
            return Dispatch::response(response);
        }
        if super::agent_history_routes::methods(&request.path).is_some() {
            let Some(owner) = self.agent_history.clone() else {
                return Dispatch::response(Response::error(
                    503,
                    "agent_history_unavailable",
                    "agent history unavailable",
                ));
            };
            let request = request.clone();
            let cancel = crate::process::Cancellation::default();
            let actor_cancel = cancel.clone();
            let operation = tokio::task::spawn_blocking(move || {
                owner.handle_authenticated(&request, &actor_cancel)
            });
            tokio::pin!(operation);
            let response = tokio::select! {
                result = &mut operation => result,
                _ = cancellation.token().cancelled() => { cancel.cancel(); operation.await },
                _ = waiter.token().cancelled() => { cancel.cancel(); operation.await },
            }
            .unwrap_or_else(|_| {
                Response::error(
                    500,
                    "agent_history_failed",
                    "agent history operation failed",
                )
            });
            return Dispatch::response(response);
        }
        #[cfg(debug_assertions)]
        if request.path == super::terminal_grid_observe::PATH {
            return Dispatch::response(super::terminal_grid_observe::handle(request, &self.paths));
        }
        if super::diagnostic_routes::DiagnosticHttp::methods(&request.path).is_some() {
            let Some(owner) = &self.diagnostics else {
                return Dispatch::response(Response::error(
                    503,
                    "diagnostics_unavailable",
                    "diagnostic service unavailable",
                ));
            };
            // Propagate request disconnect as cancellation, then await the
            // actor so contained child/gist processes finish their shutdown.
            let cancel = crate::process::Cancellation::default();
            let operation = owner.handle_authenticated(request, &cancel);
            tokio::pin!(operation);
            let response = tokio::select! {
                response = &mut operation => response,
                _ = cancellation.token().cancelled() => {
                    cancel.cancel();
                    operation.await
                },
                _ = waiter.token().cancelled() => {
                    cancel.cancel();
                    operation.await
                },
            };
            return Dispatch::response(response.expect("recognized diagnostic route"));
        }
        if super::mobile_routes::methods(&request.path).is_some() {
            let Some(owner) = &self.mobile else {
                return Dispatch::response(Response::error(
                    503,
                    "mobile_unavailable",
                    "mobile connection service unavailable",
                ));
            };
            let cancel = crate::process::Cancellation::default();
            let operation = owner.handle_authenticated(request, &cancel);
            tokio::pin!(operation);
            let response = tokio::select! {
                response = &mut operation => response,
                _ = cancellation.token().cancelled() => { cancel.cancel(); operation.await },
                _ = waiter.token().cancelled() => { cancel.cancel(); operation.await },
            };
            return Dispatch::response(response);
        }
        if request.path == "/api/kill-all" {
            let (Some(core), Some(sessions)) = (&self.core, &self.sessions) else {
                return Dispatch::response(Response::error(
                    503,
                    "sessions_unavailable",
                    "session services unavailable",
                ));
            };
            // Stop each connected wrapper in source order without dismissing
            // its session, changing its worktree, or purging its history.
            let ids = core.registered_session_ids();
            if request.header("x-many-ai-cli-require-empty") == "1" {
                return Dispatch::response(
                    if ids
                        .iter()
                        .any(|id| core.details(*id).is_some_and(|details| details.connected))
                    {
                        Response::error(
                            409,
                            "sessions_started",
                            "New AI sessions started; confirm application exit again",
                        )
                    } else {
                        // Do not revisit disconnected IDs: they might reconnect while iterating.
                        Response::json(200, &json!({"ok":true}))
                    },
                );
            }
            for id in ids {
                if core.details(id).is_some_and(|details| details.connected) {
                    // The row is marked `user_exit_all` before the stop, so the
                    // session's later end and the next Hub start keep it. The
                    // mark is a record only: it never holds back the stop.
                    if let Ok(mark) = core.mark_exit_all(id) {
                        let _ = sessions.effects.apply(mark).await;
                    }
                    let failed = match core.stop(id, crate::proto::core::StopReason::KillAll, at) {
                        Ok(effects) => sessions.effects.apply(effects).await.is_err(),
                        Err(_) => true,
                    };
                    if failed {
                        return Dispatch::response(Response::error(
                            503,
                            "session_stop_failed",
                            "A session could not be stopped; the Hub is still running",
                        ));
                    }
                }
            }
            return Dispatch::response(Response::json(200, &json!({"ok":true})));
        }
        if request.path == "/api/spawn-grid" {
            let (Some(owner), Some(epoch)) = (&self.grid, epoch) else {
                return Dispatch::response(Response::error(
                    503,
                    "spawn_unavailable",
                    "grid spawn service unavailable",
                ));
            };
            // The dashboard's proof travels with the start: a terminal provider
            // declared `human_only` starts only from the signed-in dashboard.
            let ui = self.ui_proof(request, now, Some(epoch));
            return Dispatch::response(
                owner
                    .spawn_authenticated(
                        request,
                        &crate::proto::core::VerifiedConfirmationRequest::after_server_authentication(
                            epoch,
                        )
                        .with_ui_origin(ui),
                    )
                    .await,
            );
        }
        if request.path == super::handoff_routes::PATH
            || request.path.starts_with(super::handoff_routes::PREFIX)
        {
            return Dispatch::response(match &self.handoff {
                Some(owner) => owner
                    .handle_authenticated(request, at)
                    .await
                    .unwrap_or_else(|| Response::error(404, "not_found", "not found")),
                None => Response::error(
                    503,
                    "handoff_unavailable",
                    "handoff service is not initialized",
                ),
            });
        }
        if super::relay_routes::is_relay_route(&request.path) {
            let Some(owner) = &self.relay else {
                return Dispatch::response(Response::error(
                    503,
                    "relay_unavailable",
                    "relay service unavailable",
                ));
            };
            return Dispatch::response(
                owner
                    .handle_scoped(request, waiter, at, scoped)
                    .await
                    .expect("recognized relay route"),
            );
        }
        if super::child_control::is_control_route(&request.path) {
            return Dispatch::response(
                self.child_controls
                    .as_ref()
                    .map(|controls| controls.handle_scoped(request, at, scoped))
                    .unwrap_or_else(|| {
                        Response::error(
                            503,
                            "child_control_unavailable",
                            "child controls are not initialized",
                        )
                    }),
            );
        }
        if super::host_routes::methods(&request.path).is_some() {
            return Dispatch::response(match &self.host {
                Some(host) => host
                    .handle_authenticated(request)
                    .await
                    .unwrap_or_else(|| Response::error(404, "not_found", "not found")),
                None => Response::error(
                    503,
                    "host_service_unavailable",
                    "host service is not initialized",
                ),
            });
        }
        if matches!(request.path.as_str(), "/api/spawn" | "/api/spawn/chrome") {
            // The dashboard's proof travels with the start: a terminal provider
            // declared `human_only` starts only from the signed-in dashboard.
            let ui = self.ui_proof(request, now, epoch);
            return Dispatch::response(match (&self.spawn, epoch) {
                (Some((spawn, offset)), Some(epoch)) => spawn.spawn_authenticated(
                    request,
                    &crate::proto::core::VerifiedConfirmationRequest::after_server_authentication(epoch)
                        .with_ui_origin(ui),
                    waiter,
                    at,
                    offset(),
                ).await,
                _ => Response::error(503, "spawn_unavailable", "spawn service is not initialized"),
            });
        }
        if super::session_card_routes::is_route(&request.path) {
            // ［続ける］ starts an AI with the dashboard's proof, like `/api/spawn`:
            // the signed-in screen on this machine or a phone (allowed host).
            let ui = self.ui_proof(request, now, epoch);
            return Dispatch::response(match (&self.session_cards, &self.spawn, epoch) {
                (Some(cards), Some((_, offset)), Some(epoch)) => {
                    cards
                        .handle_authenticated(
                            request,
                            &crate::proto::core::VerifiedConfirmationRequest::after_server_authentication(epoch)
                                .with_ui_origin(ui),
                            waiter,
                            at,
                            offset(),
                        )
                        .await
                }
                _ => Response::error(
                    503,
                    "session_cards_unavailable",
                    "session card service is not initialized",
                ),
            });
        }
        if super::acp_routes::is_route(&request.path) {
            let ui = self.ui_proof(request, now, epoch);
            return Dispatch::response(match &self.acp {
                Some(acp) => acp.handle_authenticated(request, ui).await,
                None => Response::error(503, "acp_unavailable", "ACP sessions are not initialized"),
            });
        }
        if super::child_routes::is_spawn_route(&request.path) {
            let ui = self.ui_proof(request, now, epoch);
            return Dispatch::response(match &self.children {
                Some(children) => children.spawn_scoped(request, ui, waiter, at, scoped).await,
                None => Response::error(
                    503,
                    "spawn_unavailable",
                    "child spawn service is not initialized",
                ),
            });
        }
        if request.path == "/api/notify-test" {
            return Dispatch::response(match &self.notifications {
                Some(manager) => {
                    let waiter_token = waiter.token();
                    let owner_token = cancellation.token();
                    tokio::select! {
                        result = super::notify_routes::send_test(request, manager) => result,
                        _ = waiter_token.cancelled() => Response::error(503, "notify_cancelled", "notification test was cancelled"),
                        _ = owner_token.cancelled() => Response::error(503, "notify_cancelled", "notification test was cancelled"),
                    }
                }
                None => {
                    Response::error(503, "notify_unavailable", "notify manager not initialized")
                }
            });
        }
        if request.path == "/api/shutdown" {
            if request.header("x-many-ai-cli-require-empty") == "1" {
                let Some(core) = &self.core else {
                    return Dispatch::response(Response::error(
                        503,
                        "sessions_unavailable",
                        "Session state unavailable",
                    ));
                };
                if core
                    .registered_session_ids()
                    .into_iter()
                    .any(|id| core.details(id).is_some_and(|details| details.connected))
                {
                    return Dispatch::response(Response::error(
                        409,
                        "sessions_started",
                        "New AI sessions started; confirm application exit again",
                    ));
                }
            }
            let source =
                super::lifecycle::stop_source(request.header(super::lifecycle::STOP_SOURCE_HEADER));
            return Dispatch::response(match &self.shutdown {
                Some(shutdown) => match if request.header("x-many-ai-cli-require-empty") == "1" {
                    let core = self
                        .core
                        .as_ref()
                        .expect("guarded shutdown checked session core")
                        .clone();
                    shutdown
                        .request_when_empty(
                            source,
                            Arc::new(move || {
                                !core.registered_session_ids().into_iter().any(|id| {
                                    core.details(id).is_some_and(|details| details.connected)
                                })
                            }),
                        )
                        .await
                } else {
                    shutdown.request(source).await
                } {
                    Ok(()) => Response::json(200, &json!({"ok":true})),
                    Err(_) => {
                        Response::error(503, "shutdown_unavailable", "Hub shutdown is unavailable")
                    }
                },
                None => Response::error(
                    503,
                    "shutdown_unavailable",
                    "Hub shutdown is not initialized",
                ),
            });
        }
        if request.path == "/api/hub/launch-state" {
            let Some(probe) = &self.hub_launch else {
                return Dispatch::response(Response::error(
                    503,
                    "launch_state_unavailable",
                    "launch state probe is not initialized",
                ));
            };
            return Dispatch::response(match probe.probe().await {
                Ok(state) => Response::json(
                    200,
                    &json!({
                        "console": state.console,
                        "setup": state.setup,
                        "tray": state.tray,
                        "show_tray_migration_offer": state.migration_offer(),
                    }),
                ),
                Err(_) => Response::error(500, "launch_state_failed", "launch state probe failed"),
            });
        }
        if request.path == "/api/tray-migrate" {
            // Spawned detached and answered immediately: the replacing tray
            // ends this Hub after the response leaves.
            return Dispatch::response(match &self.tray_migrate {
                Some(migration) if cfg!(windows) && !self.paths.is_trial() => {
                    match migration.spawn_replace(self.bound_port) {
                        Ok(()) => Response::json(200, &json!({"ok":true})),
                        Err(_) => Response::error(
                            503,
                            "tray_migrate_unavailable",
                            "tray migration could not be started",
                        ),
                    }
                }
                _ => Response::error(
                    403,
                    "tray_migrate_unavailable",
                    "tray migration requires a non-trial Windows Hub",
                ),
            });
        }
        if request.path == crate::application::cli_compatibility::PATH {
            let (Some(compat), Some(versions)) = (&self.cli_compatibility, &self.cli_versions)
            else {
                return Dispatch::response(Response::error(
                    503,
                    "cli_compatibility_unavailable",
                    "CLI compatibility service is not initialized",
                ));
            };
            let registry = self
                .providers
                .as_ref()
                .and_then(|providers| providers.store.snapshot().ok());
            return Dispatch::response(
                compat
                    .handle_authenticated(
                        request,
                        registry.as_ref().map(|snapshot| snapshot.registry.as_ref()),
                        versions,
                    )
                    .await,
            );
        }
        if request.path == super::cli_version::PATH {
            // A version check runs each provider's own command. Only the
            // dashboard (not a caller with just the Hub token) may start one.
            if request.method == "POST" && self.ui_proof(request, now, epoch).is_none() {
                return Dispatch::response(Response::error(
                    403,
                    "ui_required",
                    "a CLI version check is started only from the dashboard while the Hub is running",
                ));
            }
            let Some(versions) = &self.cli_versions else {
                return Dispatch::response(Response::error(
                    503,
                    "cli_version_unavailable",
                    "CLI version service is not initialized",
                ));
            };
            let registry = self
                .providers
                .as_ref()
                .and_then(|providers| providers.store.snapshot().ok());
            return Dispatch::response(
                versions
                    .handle_authenticated(
                        request,
                        registry.as_ref().map(|snapshot| snapshot.registry.as_ref()),
                    )
                    .await,
            );
        }
        if super::subscription_routes::methods(&request.path).is_some() {
            return Dispatch::response(match &self.subscriptions {
                Some(owner) => owner
                    .handle_authenticated(request, at)
                    .await
                    .expect("recognized subscription route"),
                None => Response::error(
                    503,
                    "subscriptions_unavailable",
                    "subscription service unavailable",
                ),
            });
        }
        if super::update_routes::methods(&request.path).is_some() {
            // An update runs a provider's own update command with the Hub's
            // environment. Starting one needs the dashboard's proof.
            if request.method == "POST" && self.ui_proof(request, now, epoch).is_none() {
                return Dispatch::response(Response::error(
                    403,
                    "ui_required",
                    "a CLI update is started only from the dashboard while the Hub is running",
                ));
            }
            return Dispatch::response(match &self.updates {
                Some(owner) => owner
                    .handle_authenticated(request, at)
                    .expect("recognized update route"),
                None => Response::error(503, "update_unavailable", "CLI updater unavailable"),
            });
        }
        if super::session_routes::MAINTENANCE_ROUTES.contains(&request.path.as_str())
            || super::session_routes::LOG_MAINTENANCE_ROUTES.contains(&request.path.as_str())
        {
            let Some(sessions) = &self.sessions else {
                return Dispatch::response(Response::error(
                    503,
                    "sessions_unavailable",
                    "session services unavailable",
                ));
            };
            let http = sessions.http.clone();
            let config = self.config.clone();
            let paths = self.paths.clone();
            let request = request.clone();
            return Dispatch::response(
                tokio::task::spawn_blocking(move || {
                    if super::session_routes::LOG_MAINTENANCE_ROUTES
                        .contains(&request.path.as_str())
                    {
                        http.handle_log_maintenance_authenticated(&request, &config, &paths)
                    } else {
                        http.handle_maintenance_authenticated(&request)
                    }
                })
                .await
                .unwrap_or_else(|_| {
                    Response::error(
                        500,
                        "session_store_reset_failed",
                        "failed to reset saved session history",
                    )
                }),
            );
        }
        if matches!(
            request.path.as_str(),
            "/api/usage-link-defaults" | "/api/install-link-defaults"
        ) {
            return Dispatch::response(match &self.links {
                Some(links) => Response::json(
                    200,
                    &links
                        .get(request.path == "/api/install-link-defaults")
                        .await,
                ),
                None => Response::error(503, "links_unavailable", "link catalogs unavailable"),
            });
        }
        if super::usage_routes::is_route(&request.path) {
            return Dispatch::response(match &self.usage {
                Some(owner) => owner
                    .handle_scoped(request, at, scoped)
                    .await
                    .expect("recognized usage route"),
                None => Response::error(503, "usage_unavailable", "usage service unavailable"),
            });
        }
        if request.path == "/api/models" {
            return Dispatch::response(match &self.models {
                Some(models) => models.handle(request, cancellation.token()).await,
                None => Response::error(
                    503,
                    "models_unavailable",
                    "model catalog is not initialized",
                ),
            });
        }
        if super::server_routes::methods(&request.path).is_some() {
            return Dispatch::response(match &self.servers {
                Some(servers) => {
                    servers
                        .handle_authenticated(request, cancellation.token())
                        .await
                }
                None => Response::error(
                    503,
                    "servers_unavailable",
                    "server connection manager is not initialized",
                ),
            });
        }
        if super::slash_routes::is_route(&request.path) {
            return Dispatch::response(match &self.slash {
                Some(slash) => slash
                    .handle_authenticated(request, at)
                    .await
                    .expect("recognized slash route"),
                None => Response::error(
                    503,
                    "slash_unavailable",
                    "slash command service unavailable",
                ),
            });
        }
        if super::session_routes::is_metadata_route(&request.path) {
            return Dispatch::response(match (&self.sessions, &self.tasks) {
                (Some(sessions), Some(tasks)) => {
                    sessions
                        .http
                        .handle_metadata_authenticated(request, sessions.effects.clone(), tasks)
                        .await
                }
                _ => Response::error(
                    503,
                    "session_meta_unavailable",
                    "session metadata service is not initialized",
                ),
            });
        }
        if super::confirmations::is_confirmation_route(&request.path) {
            // The dashboard's proof travels with the decision: API key billing
            // is approved only from the dashboard, never by the Hub token alone.
            let ui = self.ui_proof(request, now, epoch);
            return Dispatch::response(match (&self.confirmations, &self.tasks, epoch) {
                (Some(confirmations), Some(tasks), Some(epoch)) => confirmations
                    .handle_authenticated(
                    request,
                    crate::proto::core::VerifiedConfirmationRequest::after_server_authentication(
                        epoch,
                    )
                    .with_ui_origin(ui),
                    at,
                    tasks,
                ),
                _ => Response::error(
                    503,
                    "confirmation_unavailable",
                    "confirmation service is not initialized",
                ),
            });
        }
        if is_routine_route(&request.path) {
            return Dispatch::response(
                self.routines
                    .as_ref()
                    .and_then(|routines| routines.handle_authenticated(request, at))
                    .unwrap_or_else(|| {
                        Response::error(
                            503,
                            "routine_unavailable",
                            "routine service is not initialized",
                        )
                    }),
            );
        }
        let Some(approvals) = &self.approvals else {
            return Dispatch::response(Response::error(
                503,
                "approval_unavailable",
                "approval service is not initialized",
            ));
        };
        let response = if request
            .path
            .starts_with(super::approval_actions::ONE_TAP_PREFIX)
        {
            match super::approval_actions::one_tap_token(&request.path) {
                Ok(token) => approvals.actions.one_tap_guarded(token, cancellation).await,
                Err(error) => error,
            }
        } else if request.path == "/api/approval/batch" {
            approvals
                .actions
                .batch_authenticated(request, approvals.rules.as_ref(), cancellation)
                .await
        } else {
            Response::error(404, "not_found", "not found")
        };
        Dispatch::response(response)
    }
    pub fn bound_port(&self) -> u16 {
        self.bound_port
    }
    #[cfg(test)]
    pub(crate) fn isolated(config: Arc<ConfigStore>, paths: RuntimePaths) -> Self {
        let bound_port = paths.port();
        Self::isolated_at_port(config, paths, bound_port).expect("valid isolated port")
    }
    #[cfg(test)]
    pub(crate) fn isolated_at_port(
        config: Arc<ConfigStore>,
        paths: RuntimePaths,
        bound_port: u16,
    ) -> std::io::Result<Self> {
        validate_bound_port(&paths, bound_port)?;
        Ok(Self {
            assets: None,
            config,
            paths,
            auth: AuthService::default(),
            child_tokens: Default::default(),
            core: None,
            bound_port,
            memos: None,
            files: None,
            storage: None,
            workspace: None,
            approvals: None,
            routines: None,
            board_handoffs: None,
            board_runs: None,
            confirmations: None,
            children: None,
            iris_execution: None,
            child_controls: None,
            relay: None,
            auto_approval: None,
            handoff: None,
            tasks: None,
            sessions: None,
            providers: None,
            cli_versions: None,
            cli_compatibility: None,
            models: None,
            host: None,
            servers: None,
            slash: None,
            subscriptions: None,
            usage: None,
            updates: None,
            runtime: None,
            links: None,
            push: None,
            security: None,
            icons: None,
            diagnostics: None,
            agent_history: None,
            acp: None,
            grid: None,
            mobile: None,
            patterns: None,
            instruction_rules: None,
            spawn: None,
            session_cards: None,
            settings_published: None,
            notifications: None,
            shutdown: None,
            hub_launch: None,
            tray_migrate: None,
            push_presence: None,
        })
    }
    pub fn with_memos(mut self, memos: Arc<crate::routine::memo::MemoManager>) -> Self {
        self.memos = Some(memos);
        self
    }
    pub fn with_files(
        mut self,
        files: Arc<crate::files::FilesService>,
        storage: Option<Arc<dyn SessionStorage>>,
        workspace: Arc<dyn crate::files::WorkspaceReads>,
    ) -> Self {
        self.files = Some(files);
        self.storage = storage;
        self.workspace = Some(workspace);
        self
    }
    /// Called only while the WebSocket owner holds core's accepted UI guard.
    pub(crate) fn record_ws_attachment(
        &self,
        message: &crate::proto::Message,
    ) -> Result<(), crate::proto::core::SessionError> {
        let (Some(files), Some(core)) = (&self.files, &self.core) else {
            return Err(crate::proto::core::SessionError::InvalidRequest(
                "attachment service is not initialized".into(),
            ));
        };
        files
            .record_ws_attachment(message, core.as_ref(), self.storage.as_deref())
            .map_err(|_| {
                crate::proto::core::SessionError::Storage(crate::proto::core::StorageError {
                    kind: crate::proto::core::StorageErrorKind::Write,
                    detail: "attachment operation failed".into(),
                })
            })
    }
    pub async fn handle_async(&self, request: &Request, now: i64) -> Dispatch {
        self.handle_async_at(
            request,
            crate::proto::time::UNIX_EPOCH + std::time::Duration::from_secs(now.max(0) as u64),
        )
        .await
    }
    pub async fn handle_async_at(
        &self,
        request: &Request,
        at: crate::proto::time::Timestamp,
    ) -> Dispatch {
        let now = at
            .duration_since(crate::proto::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        if matches!(
            request.path.as_str(),
            super::auto_approval::STATUS | super::auto_approval::SIMULATE
        ) {
            if let Err(error) = self.preflight(request, now) {
                return Dispatch::response(error);
            }
            return Dispatch::response(
                self.auto_approval
                    .as_ref()
                    .and_then(|owner| owner.handle_authenticated(request))
                    .unwrap_or_else(|| {
                        Response::error(
                            503,
                            "auto_approval_unavailable",
                            "automatic approval service is not initialized",
                        )
                    }),
            );
        }
        if request.path == super::auto_approval::APPROVE_ALL {
            if let Err(error) = self.preflight(request, now) {
                return Dispatch::response(error);
            }
            // Only the dashboard may turn "approve all" on (the handler also
            // requires an attached dashboard). A session's own credential never
            // reaches this route (preflight).
            let epoch = self.core.as_ref().map(|core| core.auth_epoch());
            let from_dashboard = self.ui_proof(request, now, epoch).is_some();
            return Dispatch::response(
                self.auto_approval
                    .as_ref()
                    .map(|owner| owner.handle_approve_all(request, from_dashboard))
                    .unwrap_or_else(|| {
                        Response::error(
                            503,
                            "auto_approval_unavailable",
                            "automatic approval service is not initialized",
                        )
                    }),
            );
        }
        if request.path == "/api/info"
            || super::session_routes::READ_ROUTES.contains(&request.path.as_str())
        {
            if let Err(error) = self.preflight(request, now) {
                return Dispatch::response(error);
            }
            let unavailable = || {
                Response::error(
                    503,
                    "session_service_unavailable",
                    "session service is not initialized",
                )
            };
            let Some(sessions) = &self.sessions else {
                let error = unavailable();
                return Dispatch::response(if request.path == "/api/info" {
                    error.no_store()
                } else {
                    error
                });
            };
            let snapshot = match self.config.snapshot() {
                Ok(snapshot) => snapshot,
                Err(_) => {
                    return Dispatch::response(if request.path == "/api/info" {
                        unavailable().no_store()
                    } else {
                        unavailable()
                    });
                }
            };
            return if request.path == "/api/info" {
                match (sessions.info)(sessions.http.as_ref(), &snapshot.config) {
                    Ok(mut dispatch) => {
                        dispatch.response = dispatch.response.no_store();
                        dispatch
                    }
                    Err(error) => Dispatch::response(error.no_store()),
                }
            } else {
                Dispatch::response(
                    sessions
                        .http
                        .handle_read_authenticated(request, &snapshot.config),
                )
            };
        }
        if is_routine_route(&request.path) {
            if let Err(error) = self.preflight(request, now) {
                return Dispatch::response(error);
            }
            let response = self
                .routines
                .as_ref()
                .and_then(|routines| routines.handle_authenticated(request, at))
                .unwrap_or_else(|| {
                    Response::error(
                        503,
                        "routine_unavailable",
                        "routine service is not initialized",
                    )
                });
            return Dispatch::response(response);
        }
        if request.path == super::board_handoff_routes::PATH {
            if let Err(error) = self.preflight(request, now) {
                return Dispatch::response(error);
            }
            return Dispatch::response(match &self.board_handoffs {
                Some(owner) => owner.authenticated(request).await,
                None => {
                    Response::error(503, "board_unavailable", "board service is not initialized")
                }
            });
        }
        if crate::files::ROUTES.contains(&request.path.as_str()) {
            if let Err(error) = self.preflight(request, now) {
                return Dispatch::response(error);
            }
            let (Some(files), Some(core), Some(workspace)) =
                (&self.files, &self.core, &self.workspace)
            else {
                return Dispatch::response(Response::error(
                    503,
                    "files_unavailable",
                    "file services are not initialized",
                ));
            };
            if let Some(response) = files
                .handle(
                    request,
                    core.as_ref(),
                    self.storage.as_deref(),
                    auth::logically_remote(request),
                    workspace.as_ref(),
                )
                .await
            {
                return Dispatch::response(response);
            }
        }
        self.handle_with_time(request, now, at)
    }
    pub fn handle(&self, request: &Request, now: i64) -> Dispatch {
        self.handle_with_time(
            request,
            now,
            crate::proto::time::UNIX_EPOCH + std::time::Duration::from_secs(now.max(0) as u64),
        )
    }
    fn handle_with_time(
        &self,
        request: &Request,
        now: i64,
        at: crate::proto::time::Timestamp,
    ) -> Dispatch {
        // Session-scoped routes are served by the owned async dispatcher.
        if auth::presents_child_token(request) {
            return Dispatch::response(
                Response::error(401, "unauthorized", "session credential refused").no_store(),
            );
        }
        if request.path == super::iris_execution::PATH {
            if let Err(error) = self.preflight(request, now) {
                return Dispatch::response(error);
            }
            return Dispatch::response(
                self.iris_execution
                    .as_ref()
                    .expect("preflight checked owner")
                    .handle_authenticated(request, now),
            );
        }
        if super::board_run_routes::is_route(&request.path) {
            // Served only by the owned dispatcher, after the picker's key.
            return Dispatch::response(
                Response::error(
                    503,
                    "board_runs_unavailable",
                    "board runs are served by the owned dispatcher only",
                )
                .no_store(),
            );
        }
        if let Some(response) = provider_early_response(request) {
            return Dispatch::response(response);
        }
        if assets::is_static(&request.path) {
            return Dispatch::response(self.assets.as_ref().map_or_else(
                || assets::static_asset(request),
                |source| source.static_response(request),
            ));
        }
        let snapshot = match self.config.snapshot() {
            Ok(s) => s,
            Err(_) => {
                return Dispatch::response(Response::error(
                    500,
                    "internal",
                    "configuration unavailable",
                ));
            }
        };
        let config = &snapshot.config;
        let port = i64::from(self.bound_port);
        if let Some(error) = session_prefix_error(request, config) {
            return Dispatch::response(error);
        }
        // What the provider routes did beyond answering: a change applied after
        // the person approved it, or a change that just started waiting.
        let mut provider_followup: Option<ProviderFollowup> = None;
        let response = if request.path == "/"
            || (!request.path.starts_with("/api/")
                && request.path != "/ws"
                && !request.path.starts_with("/approval-patterns/"))
        {
            if request.method == "GET"
                && auth::token_or_trusted(request, config)
                && auth::require_host(request, config, port).is_ok()
            {
                self.note_authenticated_remote(request, "page", at);
            }
            assets::index_with_source(
                request,
                config,
                port,
                &self.auth,
                now,
                self.assets.as_deref(),
            )
        } else if request.path.starts_with("/api/approval-action/") {
            // One-tap action tokens do not authenticate with the Hub token. Keep
            // this dispatcher isolated until its consuming core action is wired.
            Response::error(
                501,
                "migration_unimplemented",
                "one-tap approval service is not implemented",
            )
        } else if request.path == "/api/auth/tailscale" {
            let guard = super::http::require_method(request, &["POST"])
                .and_then(|_| auth::require_host(request, config, port))
                .and_then(|_| auth::require_origin(request, config, port));
            match guard {
                Ok(()) => {
                    let response = self.auth.tailscale(request, config, self.bound_port);
                    // A device that signed in by Tailscale is a new remote
                    // device like any other: the owner is told once.
                    if response.status == 200 {
                        self.note_authenticated_remote(request, "tailscale", at);
                    }
                    response
                }
                Err(error) => error,
            }
        } else if request.path == "/api/auth/launch" {
            let guard = super::http::require_method(request, &["POST"])
                .and_then(|_| auth::require_host(request, config, port))
                .and_then(|_| auth::require_origin(request, config, port));
            match guard {
                Ok(()) => self.auth.launch(request, config, self.bound_port, now),
                Err(error) => error,
            }
        } else if request.path == super::hub_proof::PATH {
            // No credential: the page asks this before it sends one (audit K06).
            // The port is the listener's own, never the Host header's.
            match super::http::require_method(request, &["GET"])
                .and_then(|_| auth::require_host(request, config, port))
            {
                Ok(()) => super::hub_proof::answer(request, &config.token, self.bound_port),
                Err(error) => error,
            }
        } else {
            let base = matches!(
                request.path.as_str(),
                "/api/auth/status" | "/api/auth/login" | "/api/auth/logout"
            );
            let methods = guard_methods(&request.path);
            let guard = if base {
                auth::guard_base(request, config, port, methods)
            } else {
                self.auth.guard(request, config, port, methods, now)
            };
            if let Err(error) = guard {
                return Dispatch::response(error);
            }
            match request.path.as_str() {
                p if super::icon_routes::IconHttp::methods(p).is_some() => match &self.icons {
                    Some(owner) => owner
                        .handle_authenticated(request)
                        .expect("recognized icon route"),
                    None => Response::error(
                        503,
                        "provider_registry_unavailable",
                        "provider registry is unavailable",
                    ),
                },
                path if super::push_routes::methods(path).is_some() => match &self.push {
                    Some(owner) => owner
                        .handle_authenticated(request, at)
                        .expect("recognized push route"),
                    None => super::push_routes::PushHttp::new(None)
                        .handle_authenticated(request, at)
                        .expect("recognized push route"),
                },
                "/api/net-hint" => match &self.runtime {
                    Some((hints, _)) => hints.receive(request),
                    None => Response::error(
                        503,
                        "runtime_unavailable",
                        "runtime observations unavailable",
                    ),
                },
                "/api/encoding-check" => match &self.runtime {
                    Some((_, shell)) => super::runtime_routes::encoding(shell),
                    None => Response::error(
                        503,
                        "runtime_unavailable",
                        "runtime observations unavailable",
                    ),
                },
                super::preferences::PATH => {
                    let response = super::preferences::handle_authenticated(
                        request,
                        &self.config,
                        &self.paths,
                        || {
                            self.push_presence
                                .as_ref()
                                .is_some_and(|presence| presence())
                        },
                    )
                    .expect("recognized preferences path");
                    if request.method == "PUT"
                        && let Ok(current) = self.config.snapshot()
                        && current.revision != snapshot.revision
                        && let Some(published) = &self.settings_published
                    {
                        published(super::preferences::PATH, &current.config);
                    }
                    response
                }
                path if super::preference_media::is_route(path) => {
                    super::preference_media::handle_authenticated(
                        request,
                        &self.config,
                        &self.paths,
                        |detail| {
                            crate::logging::write_diagnostic(&format!(
                                "Hub preference media: {detail}\n"
                            ));
                        },
                    )
                    .expect("recognized media path")
                }
                p if p == "/api/providers" || p.starts_with("/api/providers/") => {
                    if p == "/api/providers/" {
                        Response::error(404, "not_found", "provider endpoint not found")
                    } else if let Some(providers) = &self.providers {
                        // A built-in's definition changes only with the dashboard's proof.
                        let ui = self.ui_proof(
                            request,
                            now,
                            self.core.as_ref().map(|core| core.auth_epoch()),
                        );
                        match super::provider_confirmations::handle(
                            request,
                            &providers.confirmations,
                            &providers.store,
                            &self.paths,
                            ui.as_ref(),
                            providers.command_found.as_ref(),
                            providers.warning.as_ref(),
                        ) {
                            Some(outcome) => {
                                provider_followup = Some((outcome.applied, outcome.pending));
                                outcome.response
                            }
                            None => Response::error(
                                501,
                                "migration_unimplemented",
                                "provider operation is not implemented",
                            ),
                        }
                    } else {
                        Response::error(
                            503,
                            "provider_registry_unavailable",
                            "provider registry is unavailable",
                        )
                    }
                }
                p if p == "/api/memos" || p.starts_with("/api/memos/") => match &self.memos {
                    Some(memos) => memos.handle_memos(
                        request,
                        |id| {
                            if id == 0 {
                                return String::new();
                            }
                            self.core
                                .as_ref()
                                .and_then(|core| core.snapshot(LiveSessionId(id)))
                                .map(|session| {
                                    let ceiling = if self.paths.is_trial() {
                                        Some(self.paths.root())
                                    } else {
                                        self.paths.root().parent()
                                    };
                                    crate::files::scope::find_git_root_with_home(
                                        std::path::Path::new(&session.cwd),
                                        ceiling,
                                    )
                                    .to_string_lossy()
                                    .into_owned()
                                })
                                .unwrap_or_default()
                        },
                        at,
                    ),
                    None => Response::error(
                        503,
                        "memo_store_unavailable",
                        "memo storage is unavailable",
                    ),
                },
                p if p == "/api/memo-images" || p.starts_with("/api/memo-images/") => {
                    match &self.memos {
                        Some(memos) => memos.handle_images(request),
                        None => Response::error(
                            503,
                            "memo_store_unavailable",
                            "memo storage is unavailable",
                        ),
                    }
                }
                "/api/auth/status" => {
                    let mut response = self.auth.status_at(request, config, at);
                    // The dashboard calls this on every start, with the token it
                    // keeps. That is where a page that loaded without the token
                    // in its address gets the cookie its UI-only calls need
                    // (audit C02).
                    if response.status == 200
                        && let Some(cookie) = self.auth.renew_ui_cookie(request, config, now)
                    {
                        response.cookies.push(cookie);
                    }
                    response
                }
                "/api/auth/login" => {
                    let response = self.auth.login_at(request, config, at);
                    if response.status == 200 {
                        self.note_authenticated_remote(request, "pin_login", at);
                    }
                    for alert in self.auth.take_lockout_alerts() {
                        if let Some(owner) = &self.security {
                            owner.note_pin_lockout(&alert);
                        }
                    }
                    response
                }
                "/api/auth/logout" => self.auth.logout(request, config),
                "/api/auth/launch-code" => self.auth.launch_code(request, now),
                // Only a token holder gets a ticket: a ticket cannot ask for one.
                "/api/asset-ticket"
                    if auth::valid_token(&auth::request_token(request), &config.token) =>
                {
                    Response::json(
                        200,
                        &serde_json::json!({
                            "ticket": auth::asset_ticket(&config.token, now),
                            "expires_in": auth::ASSET_TICKET_TTL,
                        }),
                    )
                    .no_store()
                }
                "/api/asset-ticket" => Response::error(401, "unauthorized", "unauthorized"),
                "/api/auth/set-pin" => self.auth.set_pin(request, &self.config, now),
                "/api/auth/revoke-all" => {
                    let Some(core) = &self.core else {
                        return Dispatch::response(Response::error(
                            503,
                            "core_unavailable",
                            "session core not initialized",
                        ));
                    };
                    match self.auth.rotate(request, &self.config, now) {
                        Ok(response) => {
                            return Dispatch {
                                response,
                                effects: core.invalidate_all_ui(),
                            };
                        }
                        Err(e) => e,
                    }
                }
                "/api/notify-generate-topic" => match random_hex(12) {
                    Ok(topic) => Response::json(200, &json!({"topic":format!("anyaicli-{topic}")})),
                    Err(_) => {
                        Response::error(500, "generate_failed", "generate random topic failed")
                    }
                },
                p if settings::PATHS.contains(&p) => {
                    settings::handle_with_published(request, &self.config, &self.paths, &|config| {
                        if let Some(published) = &self.settings_published {
                            published(&request.path, config);
                        }
                    })
                }
                _ => Response::error(
                    501,
                    "migration_unimplemented",
                    "service operation is not implemented",
                ),
            }
        };
        let effects = if matches!(
            request.path.as_str(),
            "/api/auth/login" | "/api/auth/logout" | "/api/auth/set-pin"
        ) {
            self.core
                .as_ref()
                .map(|core| {
                    self.auth
                        .revoke_invalid_uis(&self.config, core.as_ref(), now)
                })
                .unwrap_or_default()
        } else if let (Some(core), Some(id)) = (
            &self.core,
            provider_followup
                .as_ref()
                .and_then(|(_, pending)| pending.clone()),
        ) {
            // A change is waiting for the person: every open dashboard shows it.
            core.broadcast_ui(crate::proto::Message {
                r#type: "provider_confirmation".into(),
                reason: id,
                ..Default::default()
            })
        } else if let (Some(core), Some(change)) = (
            &self.core,
            match provider_followup
                .as_ref()
                .and_then(|(applied, _)| applied.as_ref())
            {
                Some((applied_request, applied_response)) => {
                    super::provider_routes::change_of(applied_request, applied_response)
                }
                None => super::provider_routes::change_of(request, &response),
            },
        ) {
            // The registry was just reloaded: tell every open dashboard so its
            // AI list refreshes without F5 (same shape as approval_patterns_updated).
            if let Some(changed) = self.providers.as_ref().and_then(|p| p.changed.as_ref()) {
                changed(&change);
            }
            core.broadcast_ui(crate::proto::Message {
                r#type: "providers_updated".into(),
                providers: vec![change.id],
                reason: change.action.into(),
                ..Default::default()
            })
        } else {
            CoreEffects::default()
        };
        Dispatch { response, effects }
    }
}
fn validate_bound_port(paths: &RuntimePaths, port: u16) -> std::io::Result<()> {
    if port == 0 || (paths.is_trial() && port != paths.port()) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "bound port must match explicit trial isolation; production uses the selected listener port",
        ));
    }
    Ok(())
}
pub(crate) fn needs_owned_request(path: &str) -> bool {
    #[cfg(debug_assertions)]
    if path == super::terminal_grid_observe::PATH {
        return true;
    }
    path == super::iris_execution::PATH
        || super::board_run_routes::is_route(path)
        || super::diagnostic_routes::DiagnosticHttp::methods(path).is_some()
        || super::agent_history_routes::methods(path).is_some()
        || super::acp_routes::is_route(path)
        || super::approval_pattern_routes::is_route(path)
        || super::approval_status_routes::methods(path).is_some()
        || super::mobile_routes::methods(path).is_some()
        || path == "/api/kill-all"
        || path == super::cli_version::PATH
        || path == crate::application::cli_compatibility::PATH
        || path == "/api/models"
        || super::host_routes::methods(path).is_some()
        || super::server_routes::methods(path).is_some()
        || super::slash_routes::is_route(path)
        || super::subscription_routes::methods(path).is_some()
        || super::usage_routes::is_route(path)
        || super::update_routes::methods(path).is_some()
        || super::session_routes::MAINTENANCE_ROUTES.contains(&path)
        || super::session_routes::LOG_MAINTENANCE_ROUTES.contains(&path)
        || matches!(
            path,
            "/api/usage-link-defaults" | "/api/install-link-defaults"
        )
        || path == "/api/spawn"
        || path == "/api/spawn/chrome"
        || super::session_card_routes::is_route(path)
        || path == "/api/spawn-grid"
        || path == "/api/notify-test"
        || path == "/api/shutdown"
        || path == "/api/hub/launch-state"
        || path == "/api/tray-migrate"
        || is_routine_route(path)
        || path.starts_with(super::approval_actions::ONE_TAP_PREFIX)
        || path == "/api/approval/batch"
        || super::confirmations::is_confirmation_route(path)
        || super::child_routes::is_spawn_route(path)
        || super::child_control::is_control_route(path)
        || super::relay_routes::is_relay_route(path)
        || path == super::handoff_routes::PATH
        || path.starts_with(super::handoff_routes::PREFIX)
        || super::session_routes::is_metadata_route(path)
}
fn is_routine_route(path: &str) -> bool {
    matches!(path, "/api/routines" | "/api/routine-runs")
        || path.starts_with("/api/routines/")
        || path.starts_with("/api/routine-runs/")
}
/// The fixed Go prefix dispatcher decides unknown path/method results before
/// entering endpoint guards. Keep recognized but unfinished operations routed
/// to their explicit unavailable implementation, rather than returning success.
fn provider_early_response(request: &Request) -> Option<Response> {
    let path = request.path.strip_prefix("/api/providers/")?;
    let parts: Vec<_> = path.split('/').collect();
    let recognized = path == "validate"
        || super::provider_confirmations::is_confirmation_route(&request.path)
        || (parts.len() == 2
            && matches!(
                parts[1],
                "history" | "reset" | "restore" | "backups" | "recovery"
            ))
        || (parts.len() == 4
            && ((parts[1] == "history" && parts[3] == "diff")
                || (parts[1] == "backups" && matches!(parts[3], "verify" | "restore"))));
    if recognized || path.is_empty() {
        return None;
    }
    if path.contains('/') {
        Some(Response::error(
            404,
            "not_found",
            "provider endpoint not found",
        ))
    } else if !matches!(request.method.as_str(), "GET" | "PATCH" | "DELETE") {
        Some(Response::error(
            405,
            "method_not_allowed",
            "method not allowed",
        ))
    } else {
        None
    }
}
fn guard_methods(path: &str) -> &'static [&'static str] {
    match path {
        p if super::approval_status_routes::methods(p).is_some() => {
            super::approval_status_routes::methods(p).unwrap()
        }
        p if p.starts_with("/api/approval-patterns/") => &[],
        p if super::agent_history_routes::methods(p).is_some() => {
            super::agent_history_routes::methods(p).unwrap()
        }
        p if super::acp_routes::is_route(p) => super::acp_routes::methods(p).unwrap(),
        p if super::approval_pattern_routes::is_route(p) => {
            super::approval_pattern_routes::methods(p)
        }
        p if super::mobile_routes::methods(p).is_some() => {
            super::mobile_routes::methods(p).unwrap()
        }
        "/api/kill-all" => &["POST"],
        p if super::diagnostic_routes::DiagnosticHttp::methods(p).is_some() => {
            super::diagnostic_routes::DiagnosticHttp::methods(p).unwrap()
        }
        p if super::icon_routes::IconHttp::methods(p).is_some() => {
            super::icon_routes::IconHttp::methods(p).unwrap()
        }
        p if super::provider_confirmations::is_confirmation_route(p) => {
            super::provider_confirmations::methods(p)
        }
        p if p.starts_with("/api/providers/") && p.ends_with("/recovery") => &["GET", "POST"],
        p if p.starts_with("/api/providers/")
            && (p.ends_with("/backups") || p.ends_with("/verify")) =>
        {
            &["GET"]
        }
        p if p.starts_with("/api/providers/") && p.ends_with("/diff") => &["GET"],
        p if p.starts_with("/api/providers/")
            && (p.ends_with("/reset") || p.ends_with("/restore")) =>
        {
            &["POST"]
        }
        p if super::session_routes::MAINTENANCE_ROUTES.contains(&p) => &["POST"],
        "/api/logs/purge" => &["POST"],
        "/api/logs/legacy-notice" => &["GET", "POST"],
        p if super::push_routes::methods(p).is_some() => super::push_routes::methods(p).unwrap(),
        "/api/usage-link-defaults" | "/api/install-link-defaults" => &["GET"],
        "/api/net-hint" => &["POST"],
        "/api/encoding-check" => &["GET"],
        super::usage_routes::PATH => &["POST"],
        p if super::update_routes::methods(p).is_some() => {
            super::update_routes::methods(p).unwrap()
        }
        p if super::subscription_routes::methods(p).is_some() => {
            super::subscription_routes::methods(p).unwrap()
        }
        p if super::slash_routes::is_route(p) => &["GET", "POST"],
        p if super::server_routes::methods(p).is_some() => {
            super::server_routes::methods(p).unwrap()
        }
        p if super::host_routes::methods(p).is_some() => super::host_routes::methods(p).unwrap(),
        super::auto_approval::STATUS | super::auto_approval::SIMULATE => &["GET"],
        super::auto_approval::APPROVE_ALL => &["GET", "POST"],
        p if p == super::handoff_routes::PATH || p.starts_with(super::handoff_routes::PREFIX) => {
            super::handoff_routes::methods(p)
        }
        super::cli_version::PATH => &["GET", "POST"],
        crate::application::cli_compatibility::PATH => &["GET", "POST"],
        "/api/models" => &["GET", "POST"],
        "/api/spawn" | "/api/spawn/chrome" => &["POST"],
        p if super::session_card_routes::is_route(p) => super::session_card_routes::methods(p),
        "/api/spawn-grid" => &["POST"],
        "/api/idle-timeout" => &["GET", "POST"],
        "/api/notify-config" => &["GET", "POST"],
        "/api/notify-test" => &["POST"],
        "/api/shutdown" => &["POST"],
        "/api/hub/launch-state" => &["GET"],
        "/api/tray-migrate" => &["POST"],
        super::preferences::PATH => &["GET", "PUT"],
        super::preference_media::AVATAR_PATH => &["GET"],
        super::preference_media::AVATAR_UPLOAD_PATH => &["PUT", "DELETE"],
        super::preference_media::SOUND_PATH => &["GET", "PUT"],
        "/api/providers" => &["GET", "POST"],
        "/api/providers/validate" => &["POST"],
        p if p.starts_with("/api/providers/") && p.ends_with("/history") => &["GET"],
        p if p.starts_with("/api/providers/")
            && !p[15..].contains('/')
            && p != "/api/providers/" =>
        {
            &["GET", "PATCH", "DELETE"]
        }
        "/api/info" => &["GET"],
        p if super::session_routes::READ_ROUTES.contains(&p) => &["GET"],
        p if super::session_routes::is_metadata_route(p) => &["PATCH"],
        "/api/approval/batch" => &["POST"],
        p if super::confirmations::is_confirmation_route(p) => &["POST"],
        p if super::child_routes::is_spawn_route(p) => &["POST"],
        p if super::relay_routes::is_relay_route(p) => super::relay_routes::methods(p),
        p if super::child_control::is_control_route(p) => {
            if p.trim_end_matches('/').ends_with("/children") {
                &["GET"]
            } else {
                &["POST"]
            }
        }
        p if p == "/api/routines" || p.starts_with("/api/routines/") => {
            &["GET", "POST", "PUT", "DELETE"]
        }
        p if p == "/api/routine-runs" || p.starts_with("/api/routine-runs/") => &["GET"],
        super::board_handoff_routes::PATH => &["GET", "POST"],
        p if p == "/api/memos" || p.starts_with("/api/memos/") => {
            &["GET", "POST", "PATCH", "DELETE"]
        }
        p if p == "/api/memo-images" || p.starts_with("/api/memo-images/") => &["GET", "POST"],
        p if crate::files::ROUTES.contains(&p) => {
            if matches!(
                p,
                "/api/files-list"
                    | "/api/files-content"
                    | "/api/files-asset"
                    | "/api/files-download"
                    | "/api/files-roots"
                    | "/api/files-save-leftovers"
                    | "/api/git-log"
                    | "/api/git-show"
                    | "/api/git-refs"
                    | "/api/git-status"
                    | "/api/git-diff"
                    | "/api/git-turns"
                    | "/api/git-turn-diff"
                    | "/api/git-lock-leftovers"
            ) {
                &["GET"]
            } else {
                &["POST"]
            }
        }
        "/api/auth/status" | "/api/asset-ticket" => &["GET"],
        "/api/auth/login"
        | "/api/auth/logout"
        | "/api/auth/launch"
        | "/api/auth/tailscale"
        | "/api/auth/launch-code"
        | "/api/auth/set-pin"
        | "/api/auth/revoke-all"
        | "/api/notify-generate-topic" => &["POST"],
        p if settings::PATHS.contains(&p) => &["GET", "POST"],
        _ => &[],
    }
}

fn session_prefix_error(request: &Request, config: &crate::config::Config) -> Option<Response> {
    let rest = request.path.strip_prefix("/api/sessions/")?;
    if !auth::token_or_trusted(request, config) {
        return Some(Response::error(401, "unauthorized", "unauthorized"));
    }
    if let Err(error) = super::confirmations::parent_path(&request.path) {
        return Some(error);
    }
    let suffix = rest.trim_matches('/').rsplit('/').next().unwrap_or("");
    if !matches!(
        suffix,
        "meta"
            | "spawn-child"
            | "spawn-confirm"
            | "send-child"
            | "close-child"
            | "inject"
            | "children"
            | "relay"
            | "relay-stop"
            | "relay-resume"
            | "relay-cleanup"
    ) {
        return Some(Response::error(404, "not_found", "not found"));
    }
    None
}

#[cfg(test)]
mod recovery_prefix_tests {
    use super::*;
    #[test]
    fn unknown_session_suffix_keeps_token_shape_id_precedence_before_host_and_method() {
        let config = crate::config::Config {
            token: "synthetic".into(),
            ..Default::default()
        };
        let mut request = Request {
            method: "TRACE".into(),
            path: "/api/sessions/no-id/unknown".into(),
            host: "outside.invalid".into(),
            ..Default::default()
        };
        assert_eq!(session_prefix_error(&request, &config).unwrap().status, 401);
        request.query = "token=synthetic".into();
        assert_eq!(session_prefix_error(&request, &config).unwrap().status, 400);
        request.path = "/api/sessions/1/unknown/extra".into();
        assert_eq!(session_prefix_error(&request, &config).unwrap().status, 404);
        request.path = "/api/sessions/1/unknown".into();
        assert_eq!(session_prefix_error(&request, &config).unwrap().status, 404);
        request.path = "/api/sessions/1/relay".into();
        assert!(session_prefix_error(&request, &config).is_none());
    }
}
