use super::*;
use crate::application::{
    chrome_profile::{Registration, inspect},
    owners::transcripts::CLAUDE,
};

pub(super) struct Resume {
    binding: SessionBinding,
    directory: PathBuf,
    id: [u8; 36],
}

fn ready(session: &SessionDetails) -> bool {
    session.connected
        && session.snapshot.state == "standby"
        && !session.prompt_visible
        && crate::core_provider_session::uuid(&session.transcript.agent_session_id)
}

impl Resume {
    pub(super) fn checked_kind(
        self,
        core: &SessionEngine,
        policy: &ResolvedSpawnPolicy,
    ) -> Result<WrappedStartKind, SpawnError> {
        let current = core
            .details(self.binding.session)
            .ok_or_else(|| SpawnError::bad("session ended"))?;
        if current.binding != self.binding
            || !ready(&current)
            || current.transcript.agent_session_id.as_bytes() != self.id
            || !policy.subscription_environment.iter().any(|v| {
                v.strip_prefix("CLAUDE_CONFIG_DIR=")
                    .is_some_and(|p| Path::new(p) == self.directory)
            })
        {
            return Err(SpawnError::bad("session or profile changed"));
        }
        Ok(WrappedStartKind::ChromeResume(self.id))
    }
}

impl OrdinarySpawnService {
    pub(crate) async fn chrome(
        self: &Arc<Self>,
        request: &[u8],
        verified: &VerifiedConfirmationRequest,
        waiter: &HttpWaitCancellation,
        now: Timestamp,
        offset: i32,
    ) -> Result<serde_json::Value, SpawnError> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Action {
            session: i64,
            reopen: bool,
            started_at: String,
        }
        if !verified.from_ui()
            || verified.auth_epoch() != self.core.auth_epoch()
            || self.config.runtime_paths().is_trial()
        {
            return Err(SpawnError {
                status: 403,
                code: "forbidden",
                detail: "local dashboard required",
            });
        }
        let action: Action = serde_json::from_slice(request)
            .map_err(|_| SpawnError::bad("invalid Chrome action"))?;
        let source = self
            .core
            .details(LiveSessionId(action.session))
            .ok_or_else(|| SpawnError::bad("unknown session"))?;
        let s = &source.snapshot;
        let profile = &s.subscription_profile_id;
        let dir = PathBuf::from(&source.transcript.claude_dir);
        if s.started_at != action.started_at {
            return Err(SpawnError::bad("session changed"));
        }
        if s.provider != CLAUDE
            || profile.is_empty()
            || profile == "auto"
            || !dir.is_absolute()
            || dir != Path::new(&source.transcript.profile_dir)
            || s.parent_session_id.0 != 0
            || !s.orchestration_id.0.is_empty()
            || config::is_headless_execution_mode(&s.execution_mode)
        {
            if !action.reopen {
                return Ok(serde_json::json!({"status":"unsupported"}));
            }
            return Err(SpawnError::bad("unsupported session"));
        }
        if !action.reopen {
            let home = self.home.clone();
            let status = tokio::task::spawn_blocking(move || inspect(&home, &dir))
                .await
                .unwrap_or(Registration::Unknown);
            return Ok(serde_json::json!({"status":status,"ready":ready(&source)}));
        }
        if !ready(&source) || !Path::new(&s.cwd).is_absolute() {
            return Err(SpawnError::bad("session is not ready"));
        }
        let resume = Resume {
            binding: source.binding,
            directory: dir,
            id: source
                .transcript
                .agent_session_id
                .as_bytes()
                .try_into()
                .map_err(|_| SpawnError::bad("invalid conversation"))?,
        };
        let body = OrdinarySpawnRequest {
            provider: s.provider.clone(),
            cwd: s.cwd.clone(),
            route: s.route.clone(),
            // Let Claude restore its model from the conversation. Do not
            // replay display labels or the previous permission mode as flags.
            subscription_profile_id: profile.clone(),
            isolate_worktree: Some(false),
            execution_mode: config::EXECUTION_MODE_INTERACTIVE.into(),
            permission_mode: "default".into(),
            ..Default::default()
        };
        self.start(
            body,
            verified,
            waiter,
            now,
            offset,
            Some(Reopen::Chrome(resume)),
        )
        .await?;
        Ok(serde_json::json!({"ok":true}))
    }
}
