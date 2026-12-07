use super::*;
use std::sync::Arc;
#[derive(Clone, Debug, Serialize)]
pub struct GitTurnSnapshot {
    pub turn: i64,
    pub started_at: String,
    pub ended_at: String,
    #[serde(skip)]
    pub start_tree: String,
    #[serde(skip)]
    pub end_tree: String,
    /// The session's private object store (`TURN_OBJECTS`), never the repository's.
    #[serde(skip)]
    pub objects: String,
    #[serde(rename = "files_changed")]
    pub files: i64,
    pub added: i64,
    pub removed: i64,
}
/// A captured turn start: its tree and when it started.
type TurnStart = (String, String);
struct SessionTurns {
    binding: SessionBinding,
    gate: Arc<tokio::sync::Mutex<()>>,
    /// This session incarnation's one object store, shared by all its turns.
    objects: String,
    start: Option<TurnStart>,
    turns: Vec<GitTurnSnapshot>,
}
/// Audit U4-S2: a turn snapshot writes every file Git does not ignore,
/// untracked ones (.env and the like) included, as objects. They go to one
/// store per session incarnation under the Hub's runtime root, with the
/// repository's own objects only read as an alternate, so nothing is added to
/// the user's .git. Every turn of the session writes to the same store, so
/// content an earlier turn wrote is not compressed and written again. The store
/// goes with the session: when its incarnation is replaced, when the session is
/// forgotten, and at the next Hub start.
pub(super) const TURN_OBJECTS: &str = "git-turn-objects";
struct AwaitCommit {
    binding: SessionBinding,
    deadline: Timestamp,
    language: String,
    buffer: String,
    progressed: bool,
}
#[derive(Default)]
pub struct GitTurnState {
    sessions: BTreeMap<i64, SessionTurns>,
    awaiting: BTreeMap<i64, AwaitCommit>,
}
#[derive(Debug)]
pub struct GitTurnCompleted {
    pub snapshot: GitTurnSnapshot,
    pub git_root: PathBuf,
    pub diff: Value,
    pub websocket: Value,
    /// A tree snapshot can be recorded even when its summary command fails,
    /// matching Go's fallback. The Hub logs this already-sanitized detail.
    pub diff_error: Option<String>,
    // Keep next turn behind handoff persistence/broadcast performed by the Hub.
    // Dropping the completed result releases the per-incarnation capture gate.
    _completion: tokio::sync::OwnedMutexGuard<()>,
}
/// Acquired synchronously before an owned end-capture task is scheduled. The
/// next confirmed input waits on this same per-incarnation Files capture gate.
pub struct GitTurnEndReservation {
    binding: SessionBinding,
    gate: tokio::sync::OwnedMutexGuard<()>,
}
pub(super) fn format_turn_timestamp(time: Timestamp) -> Result<String> {
    crate::proto::time::format_rfc3339(time)
        .map_err(|_| err(500, "invalid_timestamp", "invalid turn timestamp"))
}
impl FilesService {
    /// Fixed Go end semantics: no active baseline or an in-flight capture means
    /// there is nothing to schedule. This creates no second session registry.
    pub fn reserve_git_turn_end(&self, binding: SessionBinding) -> Option<GitTurnEndReservation> {
        let state = self.turns.lock().unwrap_or_else(|e| e.into_inner());
        let turn = state.sessions.get(&binding.session.0)?;
        if turn.binding.incarnation != binding.incarnation || turn.start.is_none() {
            return None;
        }
        let gate = turn.gate.clone().try_lock_owned().ok()?;
        Some(GitTurnEndReservation { binding, gate })
    }
    pub async fn observe_reserved_git_turn_end(
        &self,
        core: &dyn SessionCore,
        reservation: GitTurnEndReservation,
        ended_at: &str,
    ) -> Result<Option<GitTurnCompleted>> {
        // A warm wrapper reconnect preserves the logical capture incarnation.
        // Re-resolve its current transport binding rather than rejecting work
        // already reserved by the same live session before that reconnect.
        let binding = core
            .details(reservation.binding.session)
            .filter(|current| current.binding.incarnation == reservation.binding.incarnation)
            .map(|current| current.binding)
            .ok_or_else(|| err(409, "stale_binding", "session binding changed"))?;
        self.capture_git_turn(core, binding, "", Some(ended_at), reservation.gate)
            .await
    }
    /// Must be awaited BEFORE the matching confirmed input is delivered. End
    /// capture may run asynchronously, but the next start waits on the same gate.
    /// The returned completed turn is then handed to the real handoff writer and
    /// broadcaster; no user branch or real index is modified.
    pub async fn observe_git_turn(
        &self,
        core: &dyn SessionCore,
        binding: SessionBinding,
        started_at: &str,
        ended_at: Option<&str>,
    ) -> Result<Option<GitTurnCompleted>> {
        if !core.is_current(binding) {
            return Err(err(409, "stale_binding", "session binding changed"));
        }
        // The name of the store a new entry would own; unused otherwise.
        let fresh = crate::process::random_token()
            .map_err(|e| super::super::io_error(e, "snapshot_failed"))?;
        let (gate, dropped) = {
            let mut state = self.turns.lock().unwrap_or_else(|e| e.into_inner());
            let entry = state
                .sessions
                .entry(binding.session.0)
                .or_insert_with(|| SessionTurns {
                    binding,
                    gate: Arc::new(tokio::sync::Mutex::new(())),
                    objects: fresh.clone(),
                    start: None,
                    turns: Vec::new(),
                });
            let mut dropped = None;
            if entry.binding.incarnation != binding.incarnation {
                let previous = std::mem::replace(
                    entry,
                    SessionTurns {
                        binding,
                        gate: Arc::new(tokio::sync::Mutex::new(())),
                        objects: fresh,
                        start: None,
                        turns: vec![],
                    },
                );
                dropped = Some(previous.objects);
            }
            entry.binding = binding;
            (entry.gate.clone(), dropped)
        };
        self.remove_turn_objects(dropped);
        let _gate = gate.lock_owned().await;
        self.capture_git_turn(core, binding, started_at, ended_at, _gate)
            .await
    }
    async fn capture_git_turn(
        &self,
        core: &dyn SessionCore,
        binding: SessionBinding,
        started_at: &str,
        ended_at: Option<&str>,
        _gate: tokio::sync::OwnedMutexGuard<()>,
    ) -> Result<Option<GitTurnCompleted>> {
        if !core.is_current(binding) {
            return Err(err(409, "stale_binding", "session binding changed"));
        }
        let (start, objects) = {
            let state = self.turns.lock().unwrap_or_else(|e| e.into_inner());
            match state
                .sessions
                .get(&binding.session.0)
                .filter(|s| s.binding.incarnation == binding.incarnation)
            {
                Some(s) => (s.start.clone(), s.objects.clone()),
                // Whoever removed or replaced the entry also removed its store.
                None => return Ok(None),
            }
        };
        if ended_at.is_none() && start.is_some() {
            return Ok(None);
        }
        if ended_at.is_some() && start.is_none() {
            return Ok(None);
        }
        let result = self
            .capture_into(core, binding, started_at, ended_at, start, &objects, _gate)
            .await;
        if result.is_err() {
            // Git creates missing object directories, so a capture that ran
            // while its entry was removed may have recreated the store.
            self.remove_unowned_turn_objects(objects);
        }
        result
    }
    #[allow(clippy::too_many_arguments)]
    async fn capture_into(
        &self,
        core: &dyn SessionCore,
        binding: SessionBinding,
        started_at: &str,
        ended_at: Option<&str>,
        start: Option<TurnStart>,
        objects: &str,
        _gate: tokio::sync::OwnedMutexGuard<()>,
    ) -> Result<Option<GitTurnCompleted>> {
        // A start may create the session's store; an end only writes to it.
        let opening = start.is_none();
        let git = Git::new(self, 5);
        let capture = async {
            let (root, _) = git.resolve(core, binding.session.0).await?;
            #[cfg(test)]
            let mut git = git;
            #[cfg(test)]
            git.expire_completed_resolution_for_test();
            // Fixed Go gives resolution and materialization separate five-second budgets.
            let tree = Git::new(self, 5)
                .for_turn(&root, objects, opening)
                .await?
                .worktree_tree(&root)
                .await?;
            Ok::<_, Response>((root, tree))
        }
        .await;
        let (root, tree) = match capture {
            Ok(value) => value,
            Err(error) => {
                if ended_at.is_some() {
                    self.clear_turn_start(binding);
                }
                return Err(error);
            }
        };
        if core
            .details(binding.session)
            .is_none_or(|current| current.binding.incarnation != binding.incarnation)
        {
            return Err(err(
                409,
                "stale_binding",
                "session binding changed during capture",
            ));
        }
        if ended_at.is_none() {
            let recorded = {
                let mut state = self.turns.lock().unwrap_or_else(|e| e.into_inner());
                match state.sessions.get_mut(&binding.session.0).filter(|s| {
                    s.binding.incarnation == binding.incarnation && s.objects == objects
                }) {
                    Some(s) => {
                        s.start = Some((tree, started_at.into()));
                        true
                    }
                    None => false,
                }
            };
            if !recorded {
                self.remove_unowned_turn_objects(objects.to_owned());
            }
            return Ok(None);
        }
        let (start_tree, started) = start.unwrap();
        let objects = objects.to_owned();
        let git = Git::new(self, 5);
        // Source git_turns.go records the immutable trees even if summary
        // extraction fails, with zero counts and a logged diagnostic.
        let summary = match git.for_turn(&root, &objects, false).await {
            Ok(git) => git.diff(&root, &root, Some((&start_tree, &tree))).await,
            Err(error) => Err(error),
        };
        let (diff, diff_error) = match summary {
            Ok(diff) => (diff, None),
            Err(error) => {
                let detail = serde_json::from_slice::<Value>(&error.body)
                    .ok()
                    .and_then(|v| v["detail"].as_str().map(str::to_owned))
                    .unwrap_or_else(|| "git turn summary failed".into());
                (
                    json!({"ok":true,"git_root":root,"repo_name":root.file_name(),"branch":"","head_hash":"","files":null,"summary":{"files_changed":0,"added":0,"removed":0}}),
                    Some(detail),
                )
            }
        };
        let summary = &diff["summary"];
        let mut state = self.turns.lock().unwrap_or_else(|e| e.into_inner());
        // Whoever removed or replaced this entry also removed its store.
        let s = state
            .sessions
            .get_mut(&binding.session.0)
            .ok_or_else(|| err(409, "stale_binding", "session capture removed"))?;
        if s.binding.incarnation != binding.incarnation {
            return Err(err(409, "stale_binding", "session binding changed"));
        }
        let turn = s.turns.last().map(|s| s.turn + 1).unwrap_or(1);
        let ended = ended_at
            .and_then(super::super::time::parse)
            .unwrap_or_else(Timestamp::now);
        let ended = format_turn_timestamp(ended)?;
        let started = match super::super::time::parse(&started) {
            Some(started) => format_turn_timestamp(started)?,
            None => started,
        };
        let snapshot = GitTurnSnapshot {
            turn,
            started_at: started.clone(),
            ended_at: ended.clone(),
            start_tree,
            end_tree: tree,
            objects,
            files: summary["files_changed"].as_i64().unwrap_or(0),
            added: summary["added"].as_i64().unwrap_or(0),
            removed: summary["removed"].as_i64().unwrap_or(0),
        };
        s.turns.push(snapshot.clone());
        // The dropped turn's objects stay in the shared store, which later
        // turns may still name; the store goes with the session.
        if s.turns.len() > 100 {
            s.turns.remove(0);
        }
        s.start = None;
        drop(state);
        let websocket = json!({"type":"git_turn","session_id":binding.session.0,"turn":turn,"started_at":started,"ended_at":ended,"files_changed":snapshot.files,"added":snapshot.added,"removed":snapshot.removed});
        Ok(Some(GitTurnCompleted {
            snapshot,
            git_root: root,
            diff,
            websocket,
            diff_error,
            _completion: _gate,
        }))
    }
    fn clear_turn_start(&self, binding: SessionBinding) {
        // The start's objects stay in the session's store with the rest.
        let mut state = self.turns.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = state
            .sessions
            .get_mut(&binding.session.0)
            .filter(|s| s.binding.incarnation == binding.incarnation)
        {
            s.start = None;
        }
    }
    pub fn forget_git_session(&self, binding: SessionBinding) {
        let mut dropped = None;
        {
            let mut state = self.turns.lock().unwrap_or_else(|e| e.into_inner());
            if state
                .sessions
                .get(&binding.session.0)
                .is_some_and(|s| s.binding.incarnation == binding.incarnation)
                && let Some(s) = state.sessions.remove(&binding.session.0)
            {
                dropped = Some(s.objects);
            }
            if state
                .awaiting
                .get(&binding.session.0)
                .is_some_and(|s| s.binding.incarnation == binding.incarnation)
            {
                state.awaiting.remove(&binding.session.0);
            }
        }
        self.remove_turn_objects(dropped);
    }
    /// Removes the named turn stores. Best effort: a store that cannot be
    /// removed now is removed with the rest at the next Hub start.
    fn remove_turn_objects(&self, names: impl IntoIterator<Item = String>) {
        let mut names = names.into_iter().filter(|name| !name.is_empty()).peekable();
        if names.peek().is_none() {
            return;
        }
        let Ok(base) = super::super::safe_fs::Dir::open(self.paths.root())
            .and_then(|root| root.child_dir(TURN_OBJECTS, false))
        else {
            return;
        };
        for name in names {
            let _ = base.remove_tree(&name);
        }
    }
    /// Removes a store no session entry names any more. Store names are fresh
    /// random tokens, so no later entry can come to name this one.
    fn remove_unowned_turn_objects(&self, name: String) {
        let owned = self
            .turns
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sessions
            .values()
            .any(|s| s.objects == name);
        if !owned {
            self.remove_turn_objects([name]);
        }
    }
    /// Turn snapshots live only in this Hub's memory, so a new Hub removes
    /// every store a previous one left. Call once, before any session starts.
    pub fn clear_git_turn_objects(&self) {
        if let Ok(root) = super::super::safe_fs::Dir::open(self.paths.root())
            && root.child_dir(TURN_OBJECTS, false).is_ok()
        {
            let _ = root.remove_tree(TURN_OBJECTS);
        }
    }
    pub(super) fn list_turns(
        &self,
        core: &dyn SessionCore,
        sid: i64,
        root: &Path,
    ) -> Result<Value> {
        let details = core
            .details(LiveSessionId(sid))
            .ok_or_else(|| err(400, "bad_session", "session not found"))?;
        let state = self.turns.lock().unwrap_or_else(|e| e.into_inner());
        let turns = state
            .sessions
            .get(&sid)
            .filter(|s| s.binding.incarnation == details.binding.incarnation)
            .map(|s| s.turns.clone())
            .unwrap_or_default();
        Ok(json!({"ok":true,"git_root":root,"repo_name":root.file_name(),"turns":turns}))
    }
    pub(super) fn select_turn(
        &self,
        core: &dyn SessionCore,
        sid: i64,
        turn: i64,
    ) -> Result<GitTurnSnapshot> {
        let details = core
            .details(LiveSessionId(sid))
            .ok_or_else(|| err(400, "bad_session", "session not found"))?;
        let state = self.turns.lock().unwrap_or_else(|e| e.into_inner());
        state
            .sessions
            .get(&sid)
            .filter(|s| s.binding.incarnation == details.binding.incarnation)
            .and_then(|s| s.turns.iter().find(|s| s.turn == turn))
            .cloned()
            .ok_or_else(|| err(404, "not_found", "turn snapshot not found"))
    }
    pub(super) async fn start_ai_commit(
        &self,
        core: &dyn SessionCore,
        sid: i64,
        language: &str,
    ) -> Result<Response> {
        let details = core
            .details(LiveSessionId(sid))
            .ok_or_else(|| err(404, "session_not_found", "session not found"))?;
        if details.snapshot.provider == "shell" || details.snapshot.provider.is_empty() {
            return Err(err(400, "not_ai_session", "session is not an AI agent"));
        }
        if !details.connected {
            return Err(err(409, "no_wrapper", "AI session is not connected"));
        }
        let now = Timestamp::now();
        let binding = details.binding;
        let ja = language.is_empty() || language.eq_ignore_ascii_case("ja");
        {
            let mut state = self.turns.lock().unwrap_or_else(|e| e.into_inner());
            state.awaiting.insert(
                sid,
                AwaitCommit {
                    binding,
                    deadline: now + Duration::from_secs(180),
                    language: language.into(),
                    buffer: String::new(),
                    progressed: false,
                },
            );
        }
        let request = InputRequest {
            bytes: format!("\x1b[200~{}\x1b[201~\r", ai_prompt(ja)).into_bytes(),
            // Same class as audit N05: the button asks for a commit message, not
            // for the answer to an approval prompt the session may be showing.
            authority: InputAuthority::GuardedInternal,
        };
        let cancel = TaskCancellation::default();
        let receipt = core.submit(binding, request, now, &cancel).await;
        if !matches!(
            receipt.disposition,
            InputDisposition::TransportWritten { .. } | InputDisposition::Deferred { .. }
        ) {
            self.turns
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .awaiting
                .remove(&sid);
            if let InputDisposition::Failed { detail, .. } = &receipt.disposition
                && guarded_input_held(detail)
            {
                return Err(if detail == INPUT_BLOCKED_BY_APPROVAL {
                    err(
                        409,
                        "session_waiting_approval",
                        "the AI session is waiting on an approval; answer it first, then ask again",
                    )
                } else {
                    err(
                        409,
                        "session_not_ready",
                        "the AI session is starting, reconnecting or has queued input; ask again shortly",
                    )
                });
            }
            return Err(err(
                409,
                "no_wrapper",
                "AI session input could not be delivered",
            ));
        }
        Ok(Response::json(
            200,
            &json!({"ok":true,"subject":"","body":"","pending":true}),
        ))
    }
    /// The Hub passes ANSI-stripped provider output. Returned messages must be
    /// broadcast by the same ordered Hub output lane, after binding validation.
    pub fn observe_commit_output(
        &self,
        core: &dyn SessionCore,
        binding: SessionBinding,
        clean_text: &str,
        now: Timestamp,
    ) -> Vec<crate::proto::Message> {
        if !core.is_current(binding) {
            return vec![];
        }
        let mut state = self.turns.lock().unwrap_or_else(|e| e.into_inner());
        let Some(p) = state.awaiting.get_mut(&binding.session.0) else {
            return vec![];
        };
        if p.binding.incarnation != binding.incarnation {
            return vec![];
        }
        if now > p.deadline {
            let ja = p.language.is_empty() || p.language.eq_ignore_ascii_case("ja");
            state.awaiting.remove(&binding.session.0);
            return vec![crate::proto::Message {
                r#type: "commit_msg_error".into(),
                session_id: binding.session.0,
                reason: if ja {
                    "AI からの応答がタイムアウトしました。"
                } else {
                    "Timed out waiting for the AI response."
                }
                .into(),
                ..Default::default()
            }];
        }
        p.buffer.push_str(clean_text);
        if p.buffer.len() > 64 * 1024 {
            let mut start = p.buffer.len() - 64 * 1024;
            while !p.buffer.is_char_boundary(start) {
                start += 1;
            }
            p.buffer.drain(..start);
        }
        let progressed = !p.progressed && !clean_text.trim().is_empty();
        p.progressed |= progressed;
        if let Some((subject, body)) = extract_markers(&p.buffer) {
            state.awaiting.remove(&binding.session.0);
            return vec![crate::proto::Message {
                r#type: "commit_msg_suggested".into(),
                session_id: binding.session.0,
                commit_subject: sanitize_message(&mask_reply(&subject), 200),
                commit_body: sanitize_message(&mask_reply(&body), 8192),
                ..Default::default()
            }];
        }
        if progressed {
            vec![crate::proto::Message {
                r#type: "commit_msg_progress".into(),
                session_id: binding.session.0,
                ..Default::default()
            }]
        } else {
            vec![]
        }
    }
}
// Git for Windows interprets GIT_INDEX_FILE itself; the canonical Win32
// verbatim drive spelling is not an accepted Git index filename. Convert only
// a held directory's spelling, and reject any conversion that resolves to a
// different directory before Git receives it.
fn git_index_path(dir: &super::super::safe_fs::Dir, name: &str) -> std::io::Result<PathBuf> {
    super::super::safe_fs::basename(name)?;
    #[cfg(windows)]
    {
        use std::{
            ffi::OsString,
            path::{Component, Prefix},
        };
        let mut components = dir.path().components();
        let prefix = match components.next() {
            Some(Component::Prefix(prefix)) => prefix.kind(),
            _ => {
                return Err(std::io::Error::other(
                    "Git index directory has no Windows prefix",
                ));
            }
        };
        let mut plain = OsString::new();
        match prefix {
            Prefix::VerbatimDisk(drive) => plain.push(format!("{}:", char::from(drive))),
            Prefix::VerbatimUNC(server, share) => {
                plain.push(r"\\");
                plain.push(server);
                plain.push(r"\");
                plain.push(share);
            }
            Prefix::Disk(_) | Prefix::UNC(_, _) => return Ok(dir.path().join(name)),
            _ => {
                return Err(std::io::Error::other(
                    "Git cannot represent this index directory",
                ));
            }
        }
        let mut plain = PathBuf::from(plain);
        for component in components {
            plain.push(component.as_os_str());
        }
        // In particular, never silently normalize a verbatim-only trailing
        // dot/space component into a different ordinary Win32 directory.
        if std::fs::canonicalize(&plain)? != std::fs::canonicalize(dir.path())? {
            return Err(std::io::Error::other(
                "Git index path changes directory identity",
            ));
        }
        Ok(plain.join(name))
    }
    #[cfg(not(windows))]
    Ok(dir.path().join(name))
}

/// One `GIT_ALTERNATE_OBJECT_DIRECTORIES` entry. Git splits the variable on
/// the path separator and unquotes an entry that starts with a double quote,
/// so only such a path is C-quoted.
fn alternate_entry(path: &Path) -> std::ffi::OsString {
    let separator = if cfg!(windows) { ';' } else { ':' };
    match path.to_str() {
        Some(text) if text.contains(separator) || text.starts_with('"') => {
            let mut quoted = String::from("\"");
            for c in text.chars() {
                match c {
                    '\\' => quoted.push_str("\\\\"),
                    '"' => quoted.push_str("\\\""),
                    c => quoted.push(c),
                }
            }
            quoted.push('"');
            quoted.into()
        }
        _ => path.as_os_str().into(),
    }
}

impl<'a> Git<'a> {
    /// The same operation budget, with Git writing new objects only to this
    /// turn's private store (audit U4-S2). The repository's objects stay
    /// readable as an alternate; nothing is written to them. `create` opens a
    /// new store; otherwise the store must still exist.
    pub(super) async fn for_turn(&self, root: &Path, name: &str, create: bool) -> Result<Git<'a>> {
        let failed = |e| super::super::io_error(e, "snapshot_failed");
        let base = super::super::safe_fs::Dir::open(self.service.paths.root())
            .and_then(|root| root.child_dir(TURN_OBJECTS, create))
            .map_err(failed)?;
        let turn = base.child_dir(name, create).map_err(failed)?;
        drop(turn.child_dir("objects", create).map_err(failed)?);
        let objects = git_index_path(&turn, "objects").map_err(failed)?;
        // Asked without any store override, so the answer is the repository's.
        let plain = Git {
            service: self.service,
            until: self.until,
            objects: BTreeMap::new(),
        };
        let repository = plain
            .run(root, &["rev-parse", "--git-path", "objects"])
            .await
            .map_err(command_error)?;
        let repository = PathBuf::from(repository.trim_end_matches(['\r', '\n']));
        if repository.as_os_str().is_empty() {
            return Err(command_error(
                "git rev-parse returned no object directory".into(),
            ));
        }
        // A relative answer is relative to the `-C` directory.
        let repository = if repository.is_absolute() {
            repository
        } else {
            root.join(repository)
        };
        Ok(Git {
            service: self.service,
            until: self.until,
            objects: BTreeMap::from([
                (
                    "GIT_OBJECT_DIRECTORY".into(),
                    Some(objects.into_os_string()),
                ),
                (
                    "GIT_ALTERNATE_OBJECT_DIRECTORIES".into(),
                    Some(alternate_entry(&repository)),
                ),
            ]),
        })
    }
    pub(super) async fn worktree_tree(&self, root: &Path) -> Result<String> {
        // `git add -A` writes every file it does not ignore as an object; only
        // a turn's private store (`for_turn`) may receive them.
        if !self
            .objects
            .contains_key(std::ffi::OsStr::new("GIT_OBJECT_DIRECTORY"))
        {
            return Err(err(
                500,
                "snapshot_failed",
                "turn snapshot has no private object store",
            ));
        }
        let base = super::super::safe_fs::Dir::open(self.service.paths.root())
            .map_err(|e| super::super::io_error(e, "snapshot_failed"))?;
        let temporary = base
            .child_dir("tmp", true)
            .map_err(|e| super::super::io_error(e, "snapshot_failed"))?;
        let name = format!(
            "many-ai-cli-git-turn-{}",
            crate::process::random_token()
                .map_err(|e| super::super::io_error(e, "snapshot_failed"))?
        );
        let dir = temporary
            .child_dir(&name, true)
            .map_err(|e| super::super::io_error(e, "snapshot_failed"))?;
        let result = async {
            let index = git_index_path(&dir, "index")
                .map_err(|_| "Git cannot represent the private index path".to_owned())?;
            let env = BTreeMap::from([("GIT_INDEX_FILE".into(), Some(index.as_os_str().into()))]);
            // One tree for both reads below, so a commit in between cannot
            // bring in a submodule the second read did not list.
            let head = match self
                .run(root, &["rev-parse", "--verify", "HEAD^{tree}"])
                .await
            {
                Ok(tree) if valid_revision(tree.trim()) => Some(tree.trim().to_owned()),
                Ok(_) => return Err("git rev-parse returned an invalid tree id".into()),
                Err(_) => None,
            };
            self.env(
                root,
                &match &head {
                    Some(tree) => vec!["read-tree", tree.as_str()],
                    None => vec!["read-tree", "--empty"],
                },
                env.clone(),
                false,
                false,
            )
            .await?;
            // Audit K02: `add` looks inside every submodule it is given whose
            // checked-out commit did not change, through a Git started there
            // that reads the submodule's own config (a clean filter it names
            // runs). `add` has no option against that, so the submodules stay
            // out of it and keep HEAD's commit in the snapshot. A repository
            // nested in the work tree that HEAD does not have is added without
            // looking inside it.
            let submodules = match &head {
                Some(tree) => self.submodules(root, tree).await?,
                None => Vec::new(),
            };
            let mut add = vec!["add".to_owned(), "-A".into(), "--".into(), ".".into()];
            add.extend(
                submodules
                    .iter()
                    .map(|path| format!(":(exclude,literal){path}")),
            );
            let mut add_env = env.clone();
            if !submodules.is_empty() {
                // Pathspec magic must stay on for the exclusions to exclude.
                add_env.insert("GIT_LITERAL_PATHSPECS".into(), None);
                self.exclusions_select_themselves(root, &submodules, &add_env)
                    .await?;
            }
            let add: Vec<&str> = add.iter().map(String::as_str).collect();
            self.env(root, &add, add_env, false, false).await?;
            let out = self.env(root, &["write-tree"], env, false, false).await?;
            let tree = out.trim();
            if !valid_revision(tree) {
                return Err("git write-tree returned an invalid object id".into());
            }
            Ok(tree.to_owned())
        }
        .await;
        drop(dir);
        let cleanup = temporary.remove_tree(&name);
        if let Err(e) = cleanup {
            return Err(super::super::io_error(e, "snapshot_cleanup_failed"));
        }
        result.map_err(command_error)
    }
    /// The paths of the submodules (gitlinks) in `tree`, as Git spells them
    /// from the repository root. `-d` leaves files out of the listing.
    async fn submodules(
        &self,
        root: &Path,
        tree: &str,
    ) -> std::result::Result<Vec<String>, String> {
        let listed = self.run(root, &["ls-tree", "-r", "-d", "-z", tree]).await?;
        let mut paths = Vec::new();
        for entry in listed.split('\0').filter(|entry| !entry.is_empty()) {
            let (meta, path) = entry
                .split_once('\t')
                .ok_or_else(|| "git ls-tree returned an unreadable entry".to_owned())?;
            if !meta.starts_with("160000 ") {
                continue;
            }
            // A name that is not UTF-8 arrives changed and would exclude
            // nothing: no snapshot rather than one that looks inside.
            if path.is_empty() || path.contains(char::REPLACEMENT_CHARACTER) {
                return Err("git ls-tree returned a submodule path that is not UTF-8".into());
            }
            paths.push(path.to_owned());
        }
        Ok(paths)
    }
    /// Audit K02: each exclusion must select its own gitlink in the index, as
    /// Git spells it there. A pathspec is not always read as written: Git for
    /// Windows reads `\` in one as `/`, so a gitlink named `a\b` (which a
    /// repository whose config turns `core.protectNTFS` off can hold) would not
    /// be left out, and `add` would look inside it. No snapshot rather than one
    /// that looks inside.
    async fn exclusions_select_themselves(
        &self,
        root: &Path,
        submodules: &[String],
        env: &BTreeMap<std::ffi::OsString, Option<std::ffi::OsString>>,
    ) -> std::result::Result<(), String> {
        let mut args = vec!["ls-files".to_owned(), "-s".into(), "-z".into(), "--".into()];
        args.extend(submodules.iter().map(|path| format!(":(literal){path}")));
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let listed = self.env(root, &args, env.clone(), false, false).await?;
        let selected: std::collections::HashSet<&str> = listed
            .split('\0')
            .filter_map(|entry| {
                let (meta, path) = entry.split_once('\t')?;
                meta.starts_with("160000 ").then_some(path)
            })
            .collect();
        if submodules
            .iter()
            .all(|path| selected.contains(path.as_str()))
        {
            Ok(())
        } else {
            Err("a submodule path does not select itself, so it cannot be left out".into())
        }
    }
}
const OPEN: &str = "[MANY-AI-CLI-COMMIT]";
const CLOSE: &str = "[/MANY-AI-CLI-COMMIT]";
pub fn ai_prompt(ja: bool) -> String {
    if ja {
        format!(
            "[many-ai-cli] このリポジトリの未コミットの変更について、`git --no-pager diff HEAD` と `git status --short` で内容を確認し、Conventional Commits 形式（feat/fix/refactor/docs/test/chore など）のコミットメッセージを 1 つ提案してください。前置きや説明は一切付けず、{OPEN} を単独行で出力し、その次の行に subject（1 行）、必要なら空行を挟んで本文（複数行可）、最後に {CLOSE} を単独行で出力してください。各マーカー行は行頭・装飾なし・コードブロックで囲まないこと。"
        )
    } else {
        format!(
            "[many-ai-cli] For the uncommitted changes in this repository, inspect them with `git --no-pager diff HEAD` and `git status --short`, then propose one commit message in Conventional Commits form (feat/fix/refactor/docs/test/chore, etc.). Do not add any preamble or explanation: output {OPEN} on its own line, then the subject on the next line, optionally a blank line and a body (multiple lines allowed), and finally {CLOSE} on its own line. Keep each marker line at the start of the line, undecorated, and not wrapped in a code block."
        )
    }
}
pub fn extract_markers(buffer: &str) -> Option<(String, String)> {
    let lines: Vec<_> = buffer
        .lines()
        .map(|l| {
            l.trim_end_matches('\r').trim_start_matches([
                '│', '┃', '┆', '┊', '╎', '▏', '|', '⏺', '●', '•', '◦', '·', ' ', '\t',
            ])
        })
        .collect();
    let start = lines.iter().rposition(|l| l.trim().starts_with(OPEN))?;
    let remainder = lines[start].trim().strip_prefix(OPEN)?.trim();
    if let Some((head, _)) = remainder.split_once(CLOSE) {
        return if head.trim().is_empty() {
            None
        } else {
            Some((head.trim().into(), String::new()))
        };
    }
    let mut inner = vec![];
    if !remainder.is_empty() {
        inner.push(remainder);
    }
    let mut closed = false;
    for line in &lines[start + 1..] {
        if let Some((leading, _)) = line.split_once(CLOSE) {
            if !leading.trim().is_empty() {
                inner.push(leading.trim());
            }
            closed = true;
            break;
        }
        inner.push(line);
    }
    if !closed {
        return None;
    }
    while inner.first().is_some_and(|s| s.trim().is_empty()) {
        inner.remove(0);
    }
    while inner.last().is_some_and(|s| s.trim().is_empty()) {
        inner.pop();
    }
    let subject = inner.first()?.trim();
    if subject.is_empty() {
        return None;
    }
    Some((subject.into(), inner[1..].join("\n").trim().into()))
}
fn mask_reply(value: &str) -> String {
    crate::storage::mask_secrets(value)
}
