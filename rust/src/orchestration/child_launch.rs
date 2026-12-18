//! Fixed-Go orchestration.go child preparation and confirmation execution.
//!
//! SessionEngine remains the only session/admission owner. This module owns
//! board-file I/O and real Git preparation; application-owned delivery/restart
//! tracking are explicit required dependencies, never successful placeholders.
pub mod board;
pub mod prompt;
pub mod worktree;

use crate::{
    config::{self, Config, ConfigError, ConfigStore, OrchestrationConfig, RuntimePaths},
    proto::{core::*, time::Timestamp},
    terminal::session::{
        SessionEngine,
        confirmations::{ConfirmationExecutor, ConfirmationPresentation, ConfirmedChildRequest},
    },
};
use board::BoardStore;
use prompt::{PromptDelivery, child_initial_prompt, child_launch_prompt};
use std::{
    fmt, fs,
    path::{Component, Path, PathBuf},
    sync::{Arc, Weak},
    time::Duration,
};
use worktree::{WorktreeError, WorktreeGit};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChildLaunchError {
    pub status: u16,
    pub code: String,
    pub detail: String,
}
impl ChildLaunchError {
    fn new(status: u16, code: &str, detail: impl Into<String>) -> Self {
        Self {
            status,
            code: code.into(),
            detail: detail.into(),
        }
    }
    fn board(error: impl fmt::Display) -> Self {
        Self::new(500, "board_error", format!("board error: {error}"))
    }
}
impl fmt::Display for ChildLaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.detail)
    }
}
impl std::error::Error for ChildLaunchError {}
impl From<ChildLaunchError> for SessionError {
    fn from(error: ChildLaunchError) -> Self {
        Self::ChildLaunch {
            status: error.status,
            code: error.code,
            detail: error.detail,
        }
    }
}

pub fn safe_token(value: &str) -> String {
    let mut out = String::new();
    let mut invalid_run = false;
    for c in value.trim().chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
            out.push(c);
            invalid_run = false;
        } else if !invalid_run {
            out.push('-');
            invalid_run = true;
        }
    }
    let mut out = out.trim_matches(['-', '_', '.']).to_owned();
    if out.is_empty() {
        return "item".into();
    }
    out.truncate(out.len().min(80));
    out
}
/// Lexical filepath.Clean behavior. Do not resolve symlinks for requested cwd:
/// Go's broad-directory check and displayed absolute cwd are lexical too.
fn clean_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else if !out.has_root() {
                    out.push("..");
                }
            }
            component => out.push(component.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    out
}

/// The spelling two paths are compared by: lexically cleaned, without the
/// `\\?\` verbatim prefix, and without regard to case on Windows (whose file
/// names ignore it): `D:\Work` and `d:\work` name one folder.
fn compare_form(path: &Path) -> String {
    let cleaned = clean_path(path).to_string_lossy().into_owned();
    let text = cleaned.strip_prefix(r"\\?\").unwrap_or(&cleaned);
    if cfg!(windows) {
        text.replace('/', r"\").to_lowercase()
    } else {
        text.to_owned()
    }
}
fn same_folder(a: &Path, b: &Path) -> bool {
    compare_form(a) == compare_form(b)
}
/// Whether `path` is `root` or lies below it, compared by whole components.
/// Where a child of `requested` (a folder, relative to the parent's or
/// absolute; empty is the parent's) will run if a person approves it, for the
/// confirmation (followups F3-5). It follows `ChildPreparer::prepare`: no
/// worktree when the request asks for the same tree or the setting is off, and
/// none outside a Git repository.
pub fn runs_in(
    parent_cwd: &str,
    requested: &str,
    same_tree: Option<bool>,
    cfg: &OrchestrationConfig,
) -> crate::proto::core::ChildRunsIn {
    let requested = requested.trim();
    let folder = if requested.is_empty() {
        PathBuf::from(parent_cwd)
    } else {
        let path = PathBuf::from(requested);
        if path.is_absolute() || parent_cwd.is_empty() {
            path
        } else {
            Path::new(parent_cwd).join(path)
        }
    };
    let stays = |reason: &str| crate::proto::core::ChildRunsIn {
        kind: "folder".into(),
        folder: folder.to_string_lossy().into_owned(),
        repository: String::new(),
        reason: reason.into(),
    };
    if same_tree == Some(true) {
        return stays("same_tree");
    }
    if !cfg.worktree_enabled() {
        return stays("disabled");
    }
    match folder
        .ancestors()
        .find(|ancestor| ancestor.join(".git").exists())
    {
        Some(repository) => crate::proto::core::ChildRunsIn {
            kind: "worktree".into(),
            folder: folder.to_string_lossy().into_owned(),
            repository: repository.to_string_lossy().into_owned(),
            reason: String::new(),
        },
        None => stays("not_git"),
    }
}
pub(crate) fn within(path: &Path, root: &Path) -> bool {
    let path = compare_form(path);
    let root = compare_form(root);
    let root = root.trim_end_matches(['\\', '/']);
    path == root
        || path
            .strip_prefix(root)
            .is_some_and(|rest| rest.starts_with(['\\', '/']))
}
/// Folders below the home directory that hold credentials or the tools' own
/// settings. An unattended child never starts in one.
const HOME_SECRET_FOLDERS: &[&str] = &[
    ".ssh",
    ".many-ai-cli",
    ".claude",
    ".codex",
    ".aws",
    ".gnupg",
    ".config",
    ".docker",
    ".kube",
    ".azure",
    ".gemini",
    ".grok",
    ".cursor",
    ".copilot",
    "AppData/Roaming/GitHub CLI",
    "AppData/Roaming/gcloud",
    "AppData/Local/Google/Chrome",
    "AppData/Local/Microsoft/Edge",
    "AppData/Roaming/Mozilla",
    ".mozilla",
    "Library/Application Support/Google/Chrome",
    "Library/Application Support/Firefox",
    ".config/gcloud",
];
/// Every spelling of the credential folders below `home` that exist: the name
/// they have, where they really are, and where one level of links inside them
/// lead (a junction in `~/.claude` that points at a key folder elsewhere).
fn secret_folder_forms(home: &Path) -> Vec<PathBuf> {
    let mut forms = Vec::new();
    for name in HOME_SECRET_FOLDERS {
        let named = home.join(name);
        let real = fs::canonicalize(&named).ok();
        if let Some(real) = real.as_ref()
            && let Ok(entries) = fs::read_dir(real)
        {
            for entry in entries.flatten().take(256) {
                let path = entry.path();
                if let Ok(target) = fs::canonicalize(&path)
                    && !same_folder(&target, &path)
                    && target.is_dir()
                {
                    forms.push(target);
                }
            }
        }
        forms.extend(real);
        forms.push(named);
    }
    forms
}
/// `\\?\C:\x` is `C:\x`; a UNC or device spelling is left as it is.
fn plain_disk_path(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy().into_owned();
    match text.strip_prefix(r"\\?\") {
        Some(rest)
            if rest.as_bytes().get(1) == Some(&b':')
                && rest.as_bytes()[0].is_ascii_alphabetic() =>
        {
            PathBuf::from(rest)
        }
        _ => path,
    }
}
pub fn cwd_too_broad(cwd: &Path, home: Option<&Path>) -> bool {
    if cwd.as_os_str().is_empty() {
        return false;
    }
    let cwd = clean_path(cwd);
    if cwd.has_root() && cwd.parent().is_none() {
        return true;
    }
    if let Some(home) = home {
        // Home as written (HOME / USERPROFILE) and as it really is: callers
        // pass a resolved cwd, and a home reached through a link (a symlinked
        // /home, a junction, an 8.3 name, macOS's /var -> /private/var) must
        // still count as home.
        let written = clean_path(home);
        let resolved = fs::canonicalize(home).ok().map(plain_disk_path);
        for home in std::iter::once(written).chain(resolved) {
            if same_folder(&cwd, &home)
                || home
                    .parent()
                    .is_some_and(|parent| same_folder(&cwd, parent))
            {
                return true;
            }
        }
    }
    let spelled = cwd.to_string_lossy();
    // `\\?\C:\Windows` is `C:\Windows`.
    let text = spelled.strip_prefix(r"\\?\").unwrap_or(&spelled);
    if [
        "/etc", "/usr", "/var", "/bin", "/sbin", "/lib", "/root", "/home", "/Users",
    ]
    .contains(&text)
    {
        return true;
    }
    [
        r"C:\Windows",
        r"C:\Program Files",
        r"C:\Program Files (x86)",
        r"C:\Users",
    ]
    .iter()
    .any(|path| text.eq_ignore_ascii_case(path))
}

/// Where a requested child folder lies, resolved (see ChildPreparer::plan_cwd).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChildFolder {
    Inside(PathBuf),
    Outside {
        canonical: PathBuf,
        parent_broad: bool,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChildPreparation {
    pub orchestration: OrchestrationId,
    pub board_path: PathBuf,
    /// Original JSON request remains on ChildSpawnRequest.cwd.
    pub absolute_cwd: PathBuf,
    pub child_cwd: PathBuf,
    pub branch: String,
}
pub struct ChildPreparer {
    /// Reads the private headless billing profiles (Issue #14).
    paths: RuntimePaths,
    pub boards: Arc<BoardStore>,
    git: WorktreeGit,
    hub_cwd: PathBuf,
    home: Option<PathBuf>,
}
impl ChildPreparer {
    /// Home is an explicit production or synthetic value used only for the
    /// source broad-cwd check. There is no real-home lookup/fallback here.
    pub fn new(
        paths: &RuntimePaths,
        hub_cwd: PathBuf,
        home: Option<PathBuf>,
        git: WorktreeGit,
    ) -> Result<Self, ChildLaunchError> {
        if !hub_cwd.is_absolute() {
            return Err(ChildLaunchError::new(
                500,
                "board_error",
                "Hub cwd must be absolute",
            ));
        }
        Ok(Self {
            paths: paths.clone(),
            boards: Arc::new(BoardStore::new(paths)),
            git,
            hub_cwd,
            home,
        })
    }
    /// Application composition shares one append serialization owner with the
    /// orchestration and relay programs. Existing isolated fixtures keep new().
    pub fn with_board_store(mut self, boards: Arc<BoardStore>) -> Self {
        self.boards = boards;
        self
    }
    pub fn resolve_cwd(
        &self,
        parent: &SessionSnapshot,
        requested: &str,
    ) -> Result<PathBuf, ChildLaunchError> {
        let requested = requested.trim();
        // A network share or device path is refused before any file system
        // call: even asking Windows about one makes it contact the host (U14).
        if crate::files::scope::local_spelling(requested).is_err() {
            return Err(ChildLaunchError::new(
                400,
                "bad_request",
                "network share and device paths are not opened",
            ));
        }
        let cwd = if requested.is_empty() {
            if parent.cwd.is_empty() {
                self.hub_cwd.clone()
            } else {
                PathBuf::from(&parent.cwd)
            }
        } else if Path::new(requested).is_absolute() {
            PathBuf::from(requested)
        } else {
            let base = if parent.cwd.is_empty() {
                &self.hub_cwd
            } else {
                Path::new(&parent.cwd)
            };
            clean_path(&base.join(requested))
        };
        if !fs::metadata(&cwd).is_ok_and(|meta| meta.is_dir()) {
            return Err(ChildLaunchError::new(
                400,
                "bad_request",
                "cwd does not exist or is not a directory",
            ));
        }
        let too_broad = || {
            ChildLaunchError::new(
                400,
                "bad_request",
                "cwd is too broad (system root or home root); start the conductor in the project folder",
            )
        };
        if cwd_too_broad(&cwd, self.home.as_deref()) {
            return Err(too_broad());
        }
        // A link can name a broad folder under a harmless spelling.
        if fs::canonicalize(&cwd).is_ok_and(|real| cwd_too_broad(&real, self.home.as_deref())) {
            return Err(too_broad());
        }
        Ok(cwd)
    }
    /// Where a requested child folder lies: inside the parent's workspace
    /// (the folder, or the Git repository around it), or outside it. Links are
    /// resolved on both sides, so a link inside the workspace cannot lead out
    /// of it. The workspace root is the Git root only when that root is not a
    /// broad folder (a home directory that happens to be a repository), and a
    /// parent running in a broad folder has no workspace at all.
    ///
    /// Refused whatever approval follows: a network share or device path, home
    /// or a system root as the folder itself, and a credential folder below
    /// home or anything in one, compared by the name it has and by where it
    /// really is. (A parent already working inside such a folder may use it.)
    pub fn plan_cwd(
        &self,
        parent: &SessionSnapshot,
        requested: &str,
    ) -> Result<ChildFolder, ChildLaunchError> {
        let cwd = self.resolve_cwd(parent, requested)?;
        let base = if parent.cwd.is_empty() {
            self.hub_cwd.clone()
        } else {
            PathBuf::from(&parent.cwd)
        };
        let refused = |detail: &str| ChildLaunchError::new(403, "cwd_outside_workspace", detail);
        let unreadable = || refused("the folder could not be resolved");
        let real_cwd = fs::canonicalize(&cwd).map_err(|_| unreadable())?;
        let real_base = fs::canonicalize(&base).map_err(|_| unreadable())?;
        let canonical = plain_disk_path(real_cwd.clone());
        // A link can lead to a share or a device: judge where the folder is.
        if crate::files::scope::local_spelling(&canonical.to_string_lossy()).is_err() {
            return Err(refused("network share and device paths are not opened"));
        }
        if cwd_too_broad(&canonical, self.home.as_deref()) {
            return Err(refused("cwd is too broad (system root or home root)"));
        }
        let mut root = real_base.clone();
        for ancestor in real_base.ancestors() {
            if ancestor.join(".git").exists() {
                if !cwd_too_broad(ancestor, self.home.as_deref()) {
                    root = ancestor.to_owned();
                }
                break;
            }
        }
        let parent_broad = cwd_too_broad(&real_base, self.home.as_deref());
        let inside = !parent_broad && within(&real_cwd, &root);
        if let Some(home) = self.home.as_deref().and_then(|h| fs::canonicalize(h).ok()) {
            for secret in secret_folder_forms(&home) {
                // Both spellings of the requested folder: the one written
                // (with its links) and the one it really is.
                let hit = within(&real_cwd, &secret) || within(&cwd, &secret);
                // A folder that contains a credential folder (the roaming
                // settings folder) reaches it just the same.
                let contains =
                    secret.exists() && (within(&secret, &real_cwd) || within(&secret, &cwd));
                if (hit && (!inside || !within(&real_base, &secret))) || contains {
                    return Err(refused(
                        "a credential or settings folder below the home folder is never a child's folder",
                    ));
                }
            }
        }
        if inside {
            Ok(ChildFolder::Inside(canonical))
        } else {
            Ok(ChildFolder::Outside {
                canonical,
                parent_broad,
            })
        }
    }
    /// The folder a child that no person confirmed may start in: inside the
    /// parent's workspace (C26), as a resolved path (a link in the middle
    /// cannot be pointed elsewhere between the check and the launch).
    pub fn confine_cwd(
        &self,
        parent: &SessionSnapshot,
        requested: &str,
    ) -> Result<PathBuf, ChildLaunchError> {
        match self.plan_cwd(parent, requested)? {
            ChildFolder::Inside(path) => Ok(path),
            ChildFolder::Outside { parent_broad, .. } => Err(ChildLaunchError::new(
                403,
                "cwd_outside_workspace",
                if parent_broad {
                    "the parent session runs in a folder too broad to confine a child to (a system root or the home folder); start the conductor in the project folder, or ask for the project folder as the child's cwd and approve it in the dashboard"
                } else {
                    "cwd must be inside the parent session's folder or its Git repository, unless a person approves that folder in the dashboard"
                },
            )),
        }
    }
    /// The folder a person approved in the dashboard (the dialog showed the
    /// resolved path, which the request carries). It must still be that very
    /// folder at launch, and still pass every refusal in [`Self::plan_cwd`].
    pub fn approved_cwd(
        &self,
        parent: &SessionSnapshot,
        approved: &str,
    ) -> Result<PathBuf, ChildLaunchError> {
        match self.plan_cwd(parent, approved)? {
            // Inside the parent's workspace needs no approval.
            ChildFolder::Inside(path) => Ok(path),
            ChildFolder::Outside { canonical, .. } => {
                if compare_form(&canonical) == compare_form(Path::new(approved.trim())) {
                    Ok(canonical)
                } else {
                    Err(ChildLaunchError::new(
                        403,
                        "cwd_changed",
                        "the folder is no longer the one that was approved",
                    ))
                }
            }
        }
    }
    /// mark_conductor is deliberately between board creation and worktree I/O,
    /// matching Go even when subsequent reuse validation fails.
    pub async fn prepare<F, Fut>(
        &self,
        parent: &SessionSnapshot,
        body: &ChildSpawnRequest,
        cfg: &OrchestrationConfig,
        now: Timestamp,
        cancel: &TaskCancellation,
        mark_conductor: F,
    ) -> Result<ChildPreparation, SessionError>
    where
        F: FnOnce(&OrchestrationId, &Path) -> Fut,
        Fut: std::future::Future<Output = Result<(), SessionError>>,
    {
        if cancel.token().is_cancelled() {
            return Err(SessionError::Cancelled);
        }
        let cwd = self.resolve_cwd(parent, &body.cwd)?;
        // A folder outside the parent's own, approved by a person, is not turned
        // into a worktree of whatever repository holds it when that repository
        // is home or a drive root (a dotfiles repository): the worktree would
        // carry the whole home folder.
        if body.same_tree != Some(true)
            && (parent.cwd.is_empty() || !within(&cwd, Path::new(&parent.cwd)))
            && let Some(repository) = cwd.ancestors().find(|a| a.join(".git").exists())
            && cwd_too_broad(repository, self.home.as_deref())
        {
            return Err(ChildLaunchError::new(
                403,
                "worktree_in_broad_repository",
                "the repository around that folder is the home folder or a drive root; no worktree is made of it (use same_tree, or a project folder with its own repository)",
            )
            .into());
        }
        let cwd = self.resolve_cwd(parent, &body.cwd)?;
        let orchestration = orchestration_id(parent, now);
        let board = self
            .boards
            .ensure(&orchestration.0, parent, &body.initial_prompt, now)?;
        mark_conductor(&orchestration, &board).await?;
        let worktree = if body.same_tree == Some(true) {
            Ok(worktree::WorktreePreparation {
                cwd: cwd.clone(),
                branch: String::new(),
                note: "worktree skip: requested by --same-tree".into(),
            })
        } else {
            self.git
                .prepare(&cwd, &orchestration.0, &body.role, cfg, cancel)
                .await
        };
        let worktree = match worktree {
            Ok(worktree) => worktree,
            Err(WorktreeError::Cancelled) => return Err(SessionError::Cancelled),
            Err(WorktreeError::IdentityMismatch(note)) => {
                let _ = self.boards.append(&board, "hub", &format!("{note}\n"), now);
                return Err(ChildLaunchError::new(409, "worktree_identity_mismatch", note).into());
            }
        };
        if !worktree.note.is_empty() {
            let _ = self
                .boards
                .append(&board, "hub", &format!("{}\n", worktree.note), now);
        }
        Ok(ChildPreparation {
            orchestration,
            board_path: board,
            absolute_cwd: cwd,
            child_cwd: worktree.cwd,
            branch: worktree.branch,
        })
    }
}
fn orchestration_id(parent: &SessionSnapshot, now: Timestamp) -> OrchestrationId {
    if parent.orchestration_id.0.is_empty() {
        OrchestrationId(format!("s{}-{}", parent.id.0, now.unix_nanos()))
    } else {
        parent.orchestration_id.clone()
    }
}

/// Mandatory application services for the still-separate board polling/initial
/// prompt task owner. None has a default implementation. Implementations must
/// retain restart data and schedule typed prompts once, not silently drop them.
pub trait ChildLaunchServices: Send + Sync {
    fn launch_arg_usable(&self, provider: &str) -> Result<bool, SessionError>;
    fn role_subscription(
        &self,
        orchestration: &OrchestrationId,
        role: &str,
    ) -> Result<Option<String>, SessionError>;
    fn trust_grant_providers(&self) -> Result<Vec<String>, SessionError>;
    /// The AI CLIs registered in the Hub's current registry that a child may use
    /// besides the built-in seven. A service without a registry reports none.
    fn registered_child_providers(&self) -> super::child_options::RegisteredProviders {
        super::child_options::RegisteredProviders::default()
    }
    fn apply_effects<'a>(
        &'a self,
        effects: CoreEffects,
    ) -> CoreFuture<'a, Result<(), SessionError>>;
    fn register_conductor(
        &self,
        parent: SessionBinding,
        orchestration: &OrchestrationId,
        board: &Path,
    ) -> Result<(), SessionError>;
    /// Accept ownership of board/restart metadata and enqueue any typed prompt.
    /// Return after enqueue, not after waiting for delivery/echo completion.
    fn child_registered<'a>(
        &'a self,
        child: RegisteredChild,
        cancel: TaskCancellation,
    ) -> CoreFuture<'a, Result<(), SessionError>>;
    fn notify_board_event<'a>(
        &'a self,
        parent: SessionBinding,
        orchestration: &'a OrchestrationId,
        text: String,
        cancel: TaskCancellation,
    ) -> CoreFuture<'a, Result<(), SessionError>>;
    /// Source notifier handles registered conductor boards, relay ownership,
    /// and the pre-board parent injection fallback in its existing owner.
    fn notify_orchestration_error<'a>(
        &'a self,
        parent: SessionBinding,
        limit: &'a str,
        detail: &'a str,
        cancel: TaskCancellation,
    ) -> CoreFuture<'a, Result<(), SessionError>>;
    fn confirmation_changed(
        &self,
        parent: SessionBinding,
        role: &str,
        provider_note: &str,
        option_note: &str,
    );
    fn warning(&self, operation: &'static str, error: &SessionError);
}
/// Real registration identity plus restart inputs, never a parallel session map.
pub struct RegisteredChild {
    pub binding: SessionBinding,
    pub parent: SessionBinding,
    /// Exact launch role retained before restart-only fields are cleared.
    pub role: String,
    pub preparation: ChildPreparation,
    /// Fixed source restart fields. Launch-only metadata/proof/prompt/label and
    /// one-shot folder trust are cleared; retry caller supplies a fresh context.
    pub restart_spec: WrappedSpawnSpec,
    pub initial_prompt: String,
    pub prompt_via_launch_arg: bool,
    pub inject_after_registration: Option<String>,
    pub spawned_at: Timestamp,
}

pub type RelayRegistrationCallback<'a> =
    dyn FnMut(SessionBinding, &str) -> Result<(), SessionError> + Send + 'a;
pub struct ChildLaunchExecutor {
    engine: Weak<SessionEngine>,
    config: Arc<ConfigStore>,
    preparation: ChildPreparer,
    services: Arc<dyn ChildLaunchServices>,
}
impl ChildLaunchExecutor {
    pub fn new(
        engine: Weak<SessionEngine>,
        config: Arc<ConfigStore>,
        preparation: ChildPreparer,
        services: Arc<dyn ChildLaunchServices>,
    ) -> Self {
        Self {
            engine,
            config,
            preparation,
            services,
        }
    }
    fn engine(&self) -> Result<Arc<SessionEngine>, SessionError> {
        self.engine.upgrade().ok_or(SessionError::Shutdown)
    }
    fn cfg(&self) -> Result<Config, SessionError> {
        self.config
            .snapshot()
            .map(|snapshot| snapshot.config)
            .map_err(|e| SessionError::Transport(e.to_string()))
    }
    async fn rollback_registered_child(
        &self,
        engine: &SessionEngine,
        binding: SessionBinding,
    ) -> Result<(), SessionError> {
        let Some(details) = engine.details(binding.session) else {
            return Ok(());
        };
        if details.binding != binding {
            return Err(SessionError::StaleBinding);
        }
        let effects = engine.dismiss_bound(binding, Timestamp::now())?;
        self.services.apply_effects(effects).await?;
        if engine
            .details(binding.session)
            .is_some_and(|details| details.binding == binding)
        {
            // A pending confirmation may refuse dismissal. Still cancel the
            // exact registered binding. The relay retains its launch label in
            // memory so a later explicit cleanup can still find a live child.
            let effects = engine.stop_bound(binding, StopReason::Dismissed, Timestamp::now())?;
            self.services.apply_effects(effects).await?;
            return Err(SessionError::Transport(
                "child remains registered after rollback cancellation".into(),
            ));
        }
        Ok(())
    }
    async fn rollback_child_registration_failure(
        &self,
        engine: &SessionEngine,
        binding: SessionBinding,
    ) {
        if let Err(error) = self.rollback_registered_child(engine, binding).await {
            self.services.warning("child registration rollback", &error);
        }
    }
    async fn launch(
        &self,
        request: ConfirmedChildRequest,
        cancel: TaskCancellation,
    ) -> Result<ChildSpawnResult, SessionError> {
        self.launch_with_preparation(request, None, None, None, cancel)
            .await
    }
    /// A relay owns its board/worktree and its two-slot reservation. Replacement
    /// is allowed only for its completed headless child, matching relayRespawn.
    /// Provider admission and registration still run through SessionEngine.
    pub async fn launch_relay(
        &self,
        request: ConfirmedChildRequest,
        preparation: ChildPreparation,
        replace: Option<LiveSessionId>,
        registered: &mut RelayRegistrationCallback<'_>,
        cancel: TaskCancellation,
    ) -> Result<ChildSpawnResult, SessionError> {
        self.launch_with_preparation(
            request,
            Some(preparation),
            replace,
            Some(registered),
            cancel,
        )
        .await
    }
    async fn launch_with_preparation(
        &self,
        request: ConfirmedChildRequest,
        relay_preparation: Option<ChildPreparation>,
        replace: Option<LiveSessionId>,
        relay_registered: Option<&mut RelayRegistrationCallback<'_>>,
        cancel: TaskCancellation,
    ) -> Result<ChildSpawnResult, SessionError> {
        let engine = self.engine()?;
        if cancel.token().is_cancelled() {
            return Err(SessionError::Cancelled);
        }
        let raw = request.body.request();
        let original = request.original_body.request();
        let provider_note = provider_confirmation_change_note(&original.provider, &raw.provider);
        let option_note = launch_option_change_note(original, raw);
        if !provider_note.is_empty() || !option_note.is_empty() {
            self.services.confirmation_changed(
                request.parent,
                &raw.role,
                &provider_note,
                &option_note,
            );
        }
        let registered = self.services.registered_child_providers();
        if !registered.is_valid(&raw.provider) {
            return Err(ChildLaunchError::new(
                400,
                "bad_request",
                super::child_options::invalid_provider_message(
                    &go_quote(&raw.provider),
                    &registered,
                ),
            )
            .into());
        }
        if !valid_model(&raw.model) {
            return Err(ChildLaunchError::new(
                400,
                "bad_request",
                "invalid model selected for child",
            )
            .into());
        }
        let details = engine
            .details(request.parent.session)
            .ok_or_else(|| ChildLaunchError::new(404, "not_found", "parent session not found"))?;
        // A reconnect changes the connection epoch, not the retained parent.
        if details.binding.incarnation != request.parent.incarnation {
            return Err(SessionError::StaleBinding);
        }
        let parent_binding = details.binding;
        let parent = details.snapshot;
        let cfg = self.cfg()?;
        let resolved = super::child_options::prepare_with(request.body, &cfg, &registered)
            .map_err(|e| ChildLaunchError::new(400, "bad_request", e.to_string()))?;
        let headless_billing = self.confirmed_billing(&resolved, relay_preparation.is_some())?;
        let body = resolved.request();
        if parent.depth >= cfg.orchestration.max_depth {
            self.notify_limit(
                parent_binding,
                "depth",
                "max orchestration depth reached",
                cancel.clone(),
            )
            .await;
            return Err(ChildLaunchError::new(
                429,
                "orchestration_limit",
                "max orchestration depth reached",
            )
            .into());
        }
        let relay = relay_preparation.is_some();
        if let Some(previous) = replace {
            let prior = engine
                .details(previous)
                .ok_or(SessionError::NotFound(previous))?;
            if !relay
                || prior.connected
                || prior.snapshot.state != "completed"
                || prior.snapshot.parent_session_id != parent.id
                || prior.snapshot.role != body.role
                || !config::is_headless_execution_mode(&prior.snapshot.execution_mode)
                || relay_preparation
                    .as_ref()
                    .is_none_or(|prep| prior.snapshot.orchestration_id != prep.orchestration)
            {
                return Err(SessionError::InvalidRequest(
                    "relay replacement is not a completed owned headless child".into(),
                ));
            }
        }
        let admission = if replace.is_some() {
            AdmissionId::default()
        } else if engine.admission_matches(&request.admission, parent.id, 1) {
            request.admission
        } else {
            match engine.reserve_children(
                AdmissionRequest {
                    parent: parent.id,
                    slots: 1,
                    origin: resolved.origin().clone(),
                    replace: None,
                },
                AdmissionLimits {
                    max_children_per_parent: cfg.orchestration.max_children_per_parent,
                    max_total_sessions: cfg.orchestration.max_total_sessions,
                },
            ) {
                Ok(reservation) => reservation.id,
                Err(error) => {
                    let limit = match &error {
                        AdmissionError::ChildrenPerParent { .. } => Some("children_per_parent"),
                        AdmissionError::TotalSessions { .. } => Some("total_sessions"),
                        _ => None,
                    };
                    let error = admission_error(error);
                    if let (Some(limit), SessionError::ChildLaunch { detail, .. }) = (limit, &error)
                    {
                        self.notify_limit(parent_binding, limit, detail, cancel.clone())
                            .await;
                    }
                    return Err(error);
                }
            }
        };
        let _release = (!relay).then(|| AdmissionRelease {
            engine: engine.clone(),
            admission: admission.clone(),
        });
        if !body.force
            && let Some(error) = duplicate_role_child(&engine, parent.id, &body.role)
        {
            return Err(error);
        }
        let prep = if let Some(preparation) = relay_preparation {
            preparation
        } else {
            // Only a request sent from the dashboard may start a child outside
            // the parent's workspace. A conductor's request (even one a person
            // approved from the dialog, which shows the path as written) stays
            // inside it.
            // The folder that was checked is the one prepared: the request is
            // rewritten to its absolute spelling, so a relative path is not
            // resolved a second time after the awaits in `prepare`.
            let confined;
            let body = if matches!(resolved.origin(), VerifiedSpawnOrigin::HumanUi(_)) {
                body
            } else {
                // A person who approved from the dashboard saw the resolved
                // folder; it may be outside the parent's workspace, and it is
                // launched only if it is still that folder.
                let checked = match resolved.origin() {
                    VerifiedSpawnOrigin::HumanConfirmation { request, .. } if request.from_ui() => {
                        self.preparation.approved_cwd(&parent, &body.cwd)?
                    }
                    _ => self.preparation.confine_cwd(&parent, &body.cwd)?,
                };
                confined = ChildSpawnRequest {
                    cwd: checked.to_string_lossy().into_owned(),
                    ..body.clone()
                };
                &confined
            };
            self.preparation
                .prepare(
                    &parent,
                    body,
                    &cfg.orchestration,
                    Timestamp::now(),
                    &cancel,
                    |id, board| {
                        let effects = engine.mark_conductor(
                            parent_binding,
                            id.clone(),
                            board.to_string_lossy().into_owned(),
                        );
                        async move { self.services.apply_effects(effects?).await }
                    },
                )
                .await?
        };
        if !provider_note.is_empty() {
            let _ = self.preparation.boards.append(
                &prep.board_path,
                "hub",
                &format!("{provider_note}\n"),
                Timestamp::now(),
            );
        }
        let via_arg = !config::is_headless_execution_mode(&body.execution_mode)
            && config::launch_prompt_via_arg(&body.provider)
            && self.services.launch_arg_usable(&body.provider)?;
        let delivery = child_launch_prompt(
            &body.execution_mode,
            via_arg,
            &body.initial_prompt,
            &prep.board_path,
            &body.role,
            &prep.branch,
        );
        let spawned_at = Timestamp::now();
        let role_subscription = if body.subscription_profile_id.trim().is_empty() {
            self.services
                .role_subscription(&parent.orchestration_id, &body.role)?
        } else {
            None
        };
        // A registered AI CLI has no subscription profiles, so nothing is inherited
        // from the role, the parent or the saved defaults; only an explicit request
        // reaches the policy, which rejects it as a new session does.
        // API key billing does not use a subscription login: nothing is
        // inherited from the role, the parent or the saved defaults.
        let subscription = if headless_billing.is_some() {
            String::new()
        } else if super::child_options::ORCHESTRATION_PROVIDERS.contains(&body.provider.as_str()) {
            resolve_subscription(body, &parent, role_subscription, &cfg)
        } else {
            body.subscription_profile_id.trim().to_owned()
        };
        let spec = WrappedSpawnSpec {
            registration_metadata: SpawnRegistrationMetadata {
                headless_billing,
                parent: parent.id,
                role: body.role.clone(),
                auto: true,
                depth: parent.depth + 1,
                orchestration: prep.orchestration.clone(),
                board_path: prep.board_path.to_string_lossy().into_owned(),
                worktree_branch: prep.branch.clone(),
                spawned_at: Some(spawned_at),
                prompt_at_launch: matches!(delivery, PromptDelivery::AtLaunch(_)),
                ..Default::default()
            },
            spawn_attempt: None,
            registration_proof: None,
            provider: body.provider.clone(),
            cwd: prep.child_cwd.clone(),
            model: body.model.clone(),
            model_selection: body.model_selection.clone(),
            risk_confirmed: body.risk_confirmed,
            label: format!(
                "orch-{}-{}-{}",
                safe_token(&prep.orchestration.0),
                body.role,
                spawned_at.unix_nanos()
            ),
            permission_mode: body.permission_mode.clone(),
            sandbox: body.sandbox.clone(),
            ask_for_approval: body.ask_for_approval.clone(),
            route: body.route.clone(),
            utf8_session: false,
            effort: body.effort.clone(),
            execution_mode: body.execution_mode.clone(),
            permission_preset: body.permission_preset.clone(),
            initial_prompt: match &delivery {
                PromptDelivery::AtLaunch(prompt) => prompt.clone(),
                PromptDelivery::AfterRegistration => String::new(),
            },
            subscription_profile_id: subscription,
            subscription_login: false,
            usage_probe: false,
            grants: resolved.grants().clone(),
            cancellation: cancel.clone(),
        };
        let waiter = HttpWaitCancellation::default();
        let binding = match engine
            .spawn_and_wait(spec.clone(), Duration::from_secs(20), &waiter)
            .await
        {
            SpawnWaitOutcome::Registered(binding) => binding,
            SpawnWaitOutcome::Failed(error) => {
                return Err(ChildLaunchError::new(
                    500,
                    "spawn_error",
                    format!("spawn error: {error}"),
                )
                .into());
            }
            SpawnWaitOutcome::TimedOut => {
                return Err(ChildLaunchError::new(
                    500,
                    "spawn_error",
                    "spawn error: context deadline exceeded",
                )
                .into());
            }
            SpawnWaitOutcome::WaiterCancelled => return Err(SessionError::Cancelled),
            SpawnWaitOutcome::HubStopped => return Err(SessionError::Shutdown),
        };
        let relay_owned = relay_registered.is_some();
        // Transfer the registered identity synchronously to the relay before
        // any fallible/awaited prompt or board bookkeeping. If the checkpoint
        // fails, the relay keeps this launch label while rollback is attempted.
        if let Some(registered) = relay_registered
            && let Err(error) = registered(binding, &spec.label)
        {
            self.rollback_child_registration_failure(&engine, binding)
                .await;
            return Err(error);
        }
        if let Err(error) =
            self.services
                .register_conductor(parent_binding, &prep.orchestration, &prep.board_path)
        {
            self.rollback_child_registration_failure(&engine, binding)
                .await;
            return Err(error);
        }
        let inject = matches!(delivery, PromptDelivery::AfterRegistration).then(|| {
            child_initial_prompt(
                &body.initial_prompt,
                &prep.board_path,
                &body.role,
                &prep.branch,
                &binding.session.0.to_string(),
            )
        });
        if let Err(error) = self
            .services
            .child_registered(
                RegisteredChild {
                    binding,
                    parent: parent_binding,
                    role: body.role.clone(),
                    preparation: prep.clone(),
                    restart_spec: restart_spec(spec),
                    initial_prompt: body.initial_prompt.clone(),
                    prompt_via_launch_arg: via_arg,
                    inject_after_registration: inject,
                    spawned_at,
                },
                cancel,
            )
            .await
        {
            self.rollback_child_registration_failure(&engine, binding)
                .await;
            return Err(error);
        }
        if relay_owned && replace.is_none() {
            engine.consume_children(&admission, 1);
        }
        self.remember_success(&request.requested_provider, body);
        Ok(ChildSpawnResult {
            id: binding.session,
            board_path: prep.board_path.to_string_lossy().into_owned(),
            cwd: prep.child_cwd.to_string_lossy().into_owned(),
            worktree_branch: prep.branch,
        })
    }
    /// The billing this launch may use (Issue #14). Plan login returns `None`
    /// and launches exactly as before. API key billing needs all of: a person
    /// approved this very spawn confirmation from the dashboard (with its UI
    /// proof, not the Hub token alone), the executor resolved the profile
    /// at that approval, the private file still has the approved revision, and
    /// the launch is not a relay (a relay restarts children on its own).
    fn confirmed_billing(
        &self,
        resolved: &ResolvedChildSpawn,
        relay: bool,
    ) -> Result<Option<config::headless_billing::ResolvedBilling>, SessionError> {
        use config::headless_billing::BillingError;
        let refuse = |status: u16, code: &str, error: BillingError| -> SessionError {
            ChildLaunchError::new(status, code, error.to_string()).into()
        };
        if !resolved.requests_api_billing() {
            return Ok(None);
        }
        // The approval must be a dashboard decision, not one sent with the Hub
        // token alone (which a conductor's shell holds).
        if relay
            || !matches!(
                resolved.origin(),
                VerifiedSpawnOrigin::HumanConfirmation { request, .. } if request.from_ui()
            )
        {
            return Err(refuse(
                403,
                "human_confirmation_required",
                BillingError::HumanConfirmationRequired,
            ));
        }
        let Some(billing) = resolved.billing().filter(|billing| billing.is_api()) else {
            return Err(refuse(
                403,
                "human_confirmation_required",
                BillingError::HumanConfirmationRequired,
            ));
        };
        let request = resolved.request();
        // The prepared request is what launches; it must still be the approved
        // selection (prepare_with may have resolved the execution mode).
        let selection = config::headless_billing::validate_selection(
            &request.provider,
            &request.execution_mode,
            &request.billing_mode,
            &request.billing_profile,
            request.max_budget_usd,
            &request.route,
        )
        .map_err(|error| refuse(400, "bad_request", error))?;
        if !request.subscription_profile_id.trim().is_empty()
            || selection.profile_id != billing.profile_id
            || selection.provider != billing.provider
            || selection.max_budget_usd != billing.max_budget_usd
        {
            return Err(refuse(400, "bad_request", BillingError::InvalidSelection));
        }
        config::headless_billing::verify_revision(&self.preparation.paths, billing)
            .map_err(|error| refuse(409, "billing_profile_changed", error))?;
        Ok(Some(billing.clone()))
    }
    async fn notify_limit(
        &self,
        parent: SessionBinding,
        limit: &str,
        detail: &str,
        cancel: TaskCancellation,
    ) {
        if let Err(error) = self
            .services
            .notify_orchestration_error(parent, limit, detail, cancel)
            .await
        {
            self.services.warning("notify orchestration limit", &error);
        }
    }
    fn remember_success(&self, requested_provider: &str, body: &ChildSpawnRequest) {
        if requested_provider.trim().is_empty() {
            self.update_memory("remember role provider", |cfg| remember_provider(cfg, body));
        }
        self.update_memory("remember role effort", |cfg| remember_effort(cfg, body));
        self.update_memory("remember role permission", |cfg| {
            remember_permission(cfg, body)
        });
    }
    fn update_memory(&self, operation: &'static str, apply: impl Fn(&mut Config) -> bool) {
        let result = loop {
            let mut snapshot = match self.config.snapshot() {
                Ok(snapshot) => snapshot,
                Err(error) => break Err(error),
            };
            if !apply(&mut snapshot.config) {
                return;
            }
            match self
                .config
                .publish_then_persist_legacy(snapshot.revision, snapshot.config)
            {
                Err(ConfigError::Conflict { .. }) => continue,
                result => break result.map(|_| ()),
            }
        };
        if let Err(error) = result {
            self.services
                .warning(operation, &SessionError::Transport(error.to_string()));
        }
    }
}
/// The approval of a relay start is not a child to launch: it counts only when
/// it came through the dashboard (`VerifiedUiOrigin`), and it launches nothing.
fn relay_approval(request: &ConfirmedChildRequest) -> Result<ChildSpawnResult, SessionError> {
    let from_dashboard = matches!(
        request.body.origin(),
        VerifiedSpawnOrigin::HumanConfirmation { request, .. } if request.from_ui()
    );
    if !from_dashboard {
        return Err(ChildLaunchError::new(
            403,
            "relay_needs_dashboard",
            "a relay is approved only from the dashboard",
        )
        .into());
    }
    Ok(ChildSpawnResult {
        id: LiveSessionId(0),
        board_path: String::new(),
        cwd: String::new(),
        worktree_branch: String::new(),
    })
}
impl ConfirmationExecutor for ChildLaunchExecutor {
    fn presentation(&self) -> Result<ConfirmationPresentation, SessionError> {
        Ok(ConfirmationPresentation {
            config: self.cfg()?,
            trust_grant_providers: self.services.trust_grant_providers()?,
            child_providers: self.services.registered_child_providers(),
            billing: config::headless_billing::presentation(&self.preparation.paths),
        })
    }
    fn prepare_billing(
        &self,
        mut body: ResolvedChildSpawn,
        shown_revision: Option<&str>,
    ) -> Result<ResolvedChildSpawn, SessionError> {
        if !body.requests_api_billing() {
            return Ok(body);
        }
        let selection = super::child_options::billing_selection(
            &body,
            &self.cfg()?,
            &self.services.registered_child_providers(),
        )
        .map_err(|error| SessionError::InvalidRequest(error.to_string()))?;
        let resolved = config::headless_billing::resolve(&self.preparation.paths, selection)
            .map_err(|error| SessionError::InvalidRequest(error.to_string()))?;
        // The person approved what the dialog showed. A profile file that
        // changed since then (or a dialog that never showed billing) is shown
        // again instead of launching.
        if shown_revision != Some(resolved.revision.as_str()) {
            return Err(SessionError::BillingProfileChanged {
                disclosure: String::new(),
            });
        }
        body.set_billing(resolved);
        Ok(body)
    }
    fn spawn<'a>(
        &'a self,
        request: ConfirmedChildRequest,
        cancel: TaskCancellation,
    ) -> CoreFuture<'a, Result<ChildSpawnResult, SessionError>> {
        if !request.body.request().relay_gate.is_empty() {
            return Box::pin(async move { relay_approval(&request) });
        }
        Box::pin(self.launch(request, cancel))
    }
    fn child_folder(
        &self,
        parent: &SessionSnapshot,
        requested: &str,
    ) -> Result<Option<ChildFolder>, SessionError> {
        Ok(Some(self.preparation.plan_cwd(parent, requested)?))
    }
    fn record_refusal<'a>(
        &'a self,
        pending: &'a PendingSpawnConfirmation,
        cancel: TaskCancellation,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async move {
            if cancel.token().is_cancelled() {
                return Err(SessionError::Cancelled);
            }
            // A refused relay approval spawned nothing and has no child board.
            if !pending.body.request().relay_gate.is_empty() {
                return Ok(());
            }
            let engine = self.engine()?;
            let Some(parent) = engine.details(pending.parent) else {
                return Ok(());
            };
            let now = Timestamp::now();
            let id = orchestration_id(&parent.snapshot, now);
            let board = self.preparation.boards.ensure(
                &id.0,
                &parent.snapshot,
                &pending.body.request().initial_prompt,
                now,
            )?;
            let effects = engine.mark_conductor(
                parent.binding,
                id.clone(),
                board.to_string_lossy().into_owned(),
            )?;
            self.services.apply_effects(effects).await?;
            self.services
                .register_conductor(parent.binding, &id, &board)?;
            self.preparation
                .boards
                .append(
                    &board,
                    "hub",
                    &format!(
                        "refused: role={} reason=user_refusal\n",
                        pending.body.request().role
                    ),
                    now,
                )
                .map_err(|e| ChildLaunchError::board(e).into())
        })
    }
    fn notify_waiter_gone<'a>(
        &'a self,
        pending: &'a PendingSpawnConfirmation,
        result: &'a Result<ChildSpawnResult, SessionError>,
        cancel: TaskCancellation,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async move {
            if !pending.body.request().relay_gate.is_empty() {
                return Ok(());
            }
            let role = &pending.body.request().role;
            let text = match result {
                Ok(child) => {
                    if let Err(error) = self.preparation.boards.append(Path::new(&child.board_path), "hub", &format!("spawned (confirmed after the requesting session disconnected): role={role} session={}\n", child.id.0), Timestamp::now()) {
                        self.services.warning("record child spawned after waiter gone", &ChildLaunchError::board(error).into());
                    }
                    format!(
                        "[MANY-AI-CLI] child spawned after your earlier request lost its connection: role={role} session=#{}",
                        child.id.0
                    )
                }
                Err(error) => {
                    let detail = match error {
                        SessionError::ChildLaunch { detail, .. } => detail.clone(),
                        _ => format!("{error:?}"),
                    };
                    format!(
                        "[MANY-AI-CLI] child spawn failed after your earlier request lost its connection: role={role} detail={detail}"
                    )
                }
            };
            let engine = self.engine()?;
            let Some(parent) = engine.details(pending.parent) else {
                return Ok(());
            };
            if parent.snapshot.orchestration_id.0.is_empty() {
                return Ok(());
            }
            self.services
                .notify_board_event(
                    parent.binding,
                    &parent.snapshot.orchestration_id,
                    text,
                    cancel,
                )
                .await
        })
    }
}
fn go_quote(text: &str) -> String {
    crate::proto::go_quote::quote(text)
}
pub fn provider_confirmation_change_note(requested: &str, decided: &str) -> String {
    if requested == decided {
        String::new()
    } else {
        format!("provider changed at confirmation: requested={requested} decided={decided}")
    }
}
pub fn launch_option_change_note(
    requested: &ChildSpawnRequest,
    decided: &ChildSpawnRequest,
) -> String {
    [
        ("effort", &requested.effort, &decided.effort),
        (
            "execution_mode",
            &requested.execution_mode,
            &decided.execution_mode,
        ),
        (
            "permission_preset",
            &requested.permission_preset,
            &decided.permission_preset,
        ),
    ]
    .into_iter()
    .filter(|(_, before, after)| before != after)
    .map(|(name, before, after)| {
        format!(
            "{name}: requested={} decided={}",
            go_quote(before),
            go_quote(after)
        )
    })
    .collect::<Vec<_>>()
    .join(", ")
}
fn restart_spec(mut spec: WrappedSpawnSpec) -> WrappedSpawnSpec {
    // Keep the confirmed billing so a restart can never turn an API key run
    // into a plan run silently; automatic restarts refuse API key billing.
    let billing = spec.registration_metadata.headless_billing.take();
    spec.registration_metadata = SpawnRegistrationMetadata {
        headless_billing: billing,
        ..Default::default()
    };
    spec.spawn_attempt = None;
    spec.registration_proof = None;
    spec.label.clear();
    spec.initial_prompt.clear();
    spec.grants = InternalSpawnGrants::from_config(spec.grants.allowed_tools().to_vec());
    spec.cancellation = TaskCancellation::default();
    spec
}
struct AdmissionRelease {
    engine: Arc<SessionEngine>,
    admission: AdmissionId,
}
impl Drop for AdmissionRelease {
    fn drop(&mut self) {
        self.engine.release_children(&self.admission);
    }
}
fn live_child_for_role(
    engine: &SessionEngine,
    parent: LiveSessionId,
    role: &str,
) -> Option<LiveSessionId> {
    engine
        .snapshots()
        .into_iter()
        .filter(|session| {
            session.parent_session_id == parent
                && session.role == role
                && !matches!(
                    session.state.as_str(),
                    "completed" | "error" | "disconnected" | "done" | "timeout" | "dismissed"
                )
                && engine
                    .details(session.id)
                    .is_some_and(|details| details.connected)
        })
        .map(|session| session.id)
        .max()
}
/// The spawn route also runs this before publishing a confirmation, so the user
/// is not asked to choose options for a launch this check would refuse. The
/// launch keeps its own call for a child that appears while the dialog is open.
pub(crate) fn duplicate_role_child(
    engine: &SessionEngine,
    parent: LiveSessionId,
    role: &str,
) -> Option<SessionError> {
    live_child_for_role(engine, parent, role).map(|id| {
        ChildLaunchError::new(409, "duplicate_role_child", format!("live child #{} already exists for role {:?}; use `many-ai-cli orchestrate send --role {} \"<text>\"` to instruct it, or pass --force to spawn another", id.0, role, role)).into()
    })
}
pub(crate) fn admission_error(error: AdmissionError) -> SessionError {
    let detail = match error {
        AdmissionError::ParentNotFound => {
            return ChildLaunchError::new(404, "not_found", "parent session not found").into();
        }
        AdmissionError::ChildrenPerParent { used, maximum, .. } => format!(
            "orchestration limit children_per_parent reached (sessions and reserved slots={used}, max={maximum})"
        ),
        AdmissionError::TotalSessions { used, maximum, .. } => format!(
            "orchestration limit total_sessions reached (sessions and reserved slots={used}, max={maximum})"
        ),
        error => {
            return ChildLaunchError::new(500, "orchestration_limit", format!("{error:?}")).into();
        }
    };
    ChildLaunchError::new(429, "orchestration_limit", detail).into()
}
fn valid_model(model: &str) -> bool {
    !model.starts_with('-')
        && !model
            .chars()
            .any(|c| c < ' ' || c == '\u{7f}' || " \"'|&><^%();`$".contains(c))
}
fn resolve_subscription(
    body: &ChildSpawnRequest,
    parent: &SessionSnapshot,
    role: Option<String>,
    cfg: &Config,
) -> String {
    if !body.subscription_profile_id.trim().is_empty() {
        return body.subscription_profile_id.trim().into();
    }
    if let Some(role) = role.filter(|role| !role.trim().is_empty()) {
        return role;
    }
    if parent.provider == body.provider && !parent.subscription_profile_id.trim().is_empty() {
        return parent.subscription_profile_id.clone();
    }
    cfg.user_prefs
        .spawn
        .defaults
        .get(&format!("subscription_{}", body.provider))
        .map(|s| s.trim().into())
        .unwrap_or_default()
}
fn replace_memory(
    map: &mut std::collections::BTreeMap<String, String>,
    role: &str,
    value: &str,
) -> bool {
    if map.get(role).map(String::as_str).unwrap_or("") == value {
        return false;
    }
    if value.is_empty() {
        map.remove(role);
    } else {
        map.insert(role.into(), value.into());
    }
    true
}
fn remember_provider(cfg: &mut Config, body: &ChildSpawnRequest) -> bool {
    let role = body.role.trim();
    let provider = body.provider.trim();
    if role.is_empty() || !super::child_options::ORCHESTRATION_PROVIDERS.contains(&provider) {
        return false;
    }
    replace_memory(&mut cfg.user_prefs.spawn.role_provider, role, provider)
}
fn remember_effort(cfg: &mut Config, body: &ChildSpawnRequest) -> bool {
    let role = body.role.trim();
    let effort = body.effort.trim();
    if role.is_empty()
        || (!effort.is_empty() && config::validate_effort(&body.provider, effort).is_err())
    {
        return false;
    }
    replace_memory(&mut cfg.user_prefs.spawn.role_effort, role, effort)
}
fn remember_permission(cfg: &mut Config, body: &ChildSpawnRequest) -> bool {
    let Some(remember) = body.remember_permission else {
        return false;
    };
    let role = body.role.trim();
    let tier = body.permission_preset.trim();
    if role.is_empty() || (remember && config::validate_permission_preset(tier).is_err()) {
        return false;
    }
    replace_memory(
        &mut cfg.user_prefs.spawn.role_permission,
        role,
        if remember { tier } else { "" },
    )
}

#[cfg(test)]
mod tests;
