//! WebSocket framing and callers. Core owns sessions, input FIFO, authorization
//! generations and UI replay/live ordering; the socket table owns only writers.
use super::{
    ServiceRouter, auth,
    http::{Request, Response},
    sockets::{FrameWriter, SocketRegistry, WireFrame},
};
use crate::proto::time::{Timestamp, UNIX_EPOCH};
use crate::{
    config::Config,
    process::Cancellation,
    proto::{self, core::*},
};
use axum::extract::ws::{Message as WsMessage, WebSocket};
use futures_util::{
    Sink, SinkExt, StreamExt,
    stream::{FuturesUnordered, SplitSink, SplitStream},
};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Default)]
struct RunState {
    closing: bool,
    active: usize,
}
#[derive(Default)]
struct RunOwner {
    state: Mutex<RunState>,
    drained: tokio::sync::Notify,
}
struct RunGuard(Arc<RunOwner>);
impl Drop for RunGuard {
    fn drop(&mut self) {
        let mut state = self
            .0
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        state.active -= 1;
        if state.active == 0 {
            self.0.drained.notify_waiters();
        }
    }
}

pub const MAX_PAYLOAD_BYTES: usize = 4 * 1024 * 1024;
pub const UI_PING_INTERVAL: Duration = Duration::from_secs(30);
/// First complete JSON authentication must arrive within this absolute window;
/// control frames do not extend it. Normal authenticated sessions have no such limit.
pub const PREAUTH_TIMEOUT: Duration = Duration::from_secs(10);
/// A shared bound on upgraded or upgrading sockets still awaiting authentication.
/// HTTP connections and authenticated UI/wrapper sockets do not hold a permit.
pub const MAX_PREAUTH_SOCKETS: usize = 64;
/// Upgrades whose request is already fully authorized (the wrapper's Bearer
/// token, the dashboard's token cookie, plus the PIN cookie where a PIN applies)
/// wait for their first frame in this separate pool. Anyone who can reach the
/// port can fill the shared pool without a credential; they cannot fill this
/// one, so registration, reattach and dashboard reconnects still get in (U07).
pub const MAX_AUTHORIZED_PREAUTH_SOCKETS: usize = 256;
type Warning = dyn Fn(&str, &SessionError) + Send + Sync;

/// Preparation which the fixed registration caller completes before allowing
/// a newly registered provider to start. Reattach intentionally runs after ACK.
pub trait RegistrationPreparation: Send + Sync {
    fn restored_metadata(&self, _message: &proto::Message) -> Option<SpawnRegistrationMetadata> {
        None
    }
    fn before_ack<'a>(
        &'a self,
        _binding: SessionBinding,
        _reattach: bool,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async { Ok(()) })
    }
    fn prepare<'a>(&'a self) -> CoreFuture<'a, Result<(), SessionError>>;
}

pub struct WebSocketService {
    services: Arc<ServiceRouter>,
    core: Arc<dyn SessionCore>,
    sockets: Arc<SocketRegistry>,
    effects: Arc<dyn CoreEffectSink>,
    shutdown: Cancellation,
    warning: Arc<Warning>,
    startups: Option<Arc<crate::application::wrapped_spawn::ProcessWrappedSpawner>>,
    registration_hook: Option<Arc<dyn crate::application::session_workers::RegistrationHook>>,
    registration_preparation: Option<Arc<dyn RegistrationPreparation>>,
    runs: Arc<RunOwner>,
    ordinary: Option<Arc<crate::application::ordinary_spawn::OrdinarySpawnService>>,
    preauth: Arc<tokio::sync::Semaphore>,
    authorized_preauth: Arc<tokio::sync::Semaphore>,
}
impl WebSocketService {
    pub fn new(
        services: Arc<ServiceRouter>,
        core: Arc<dyn SessionCore>,
        sockets: Arc<SocketRegistry>,
        effects: Arc<dyn CoreEffectSink>,
        shutdown: Cancellation,
        warning: Arc<Warning>,
    ) -> Self {
        Self {
            services,
            core,
            sockets,
            effects,
            shutdown,
            warning,
            startups: None,
            registration_hook: None,
            registration_preparation: None,
            runs: Arc::default(),
            ordinary: None,
            preauth: Arc::new(tokio::sync::Semaphore::new(MAX_PREAUTH_SOCKETS)),
            authorized_preauth: Arc::new(tokio::sync::Semaphore::new(
                MAX_AUTHORIZED_PREAUTH_SOCKETS,
            )),
        }
    }
    pub fn with_startup_owner(
        mut self,
        startups: Arc<crate::application::wrapped_spawn::ProcessWrappedSpawner>,
    ) -> Self {
        self.startups = Some(startups);
        self
    }
    /// Called before upgrade. Unlike HTTP guards, WebSocket token authentication
    /// occurs only after receiving the first complete JSON frame; the request's
    /// own credentials only choose which pool the socket waits in until then.
    pub fn handshake(
        &self,
        request: &Request,
    ) -> Result<tokio::sync::OwnedSemaphorePermit, Response> {
        if auth::presents_child_token(request) {
            return Err(
                Response::error(401, "unauthorized", "session credential refused").no_store(),
            );
        }
        let snapshot = self
            .services
            .config
            .snapshot()
            .map_err(|_| Response::error(500, "internal", "configuration unavailable"))?;
        auth::websocket_origin(
            request,
            &snapshot.config,
            i64::from(self.services.bound_port()),
        )?;
        if authorized_upgrade(
            request,
            &self.services.auth,
            &snapshot.config,
            Timestamp::now(),
        ) {
            reserve_preauth(&self.authorized_preauth)
        } else {
            reserve_preauth(&self.preauth)
        }
    }
    pub async fn run(
        self: Arc<Self>,
        socket: WebSocket,
        request: Request,
        preauth: tokio::sync::OwnedSemaphorePermit,
    ) {
        let guard = {
            let mut state = self
                .runs
                .state
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if state.closing {
                return;
            }
            state.active += 1;
            RunGuard(self.runs.clone())
        };
        if let Err(error) = self.run_inner(socket, request, preauth).await {
            (self.warning)("websocket closed", &error);
        }
        drop(guard);
    }
    pub fn with_registration_hook(
        mut self,
        hook: Arc<dyn crate::application::session_workers::RegistrationHook>,
    ) -> Self {
        self.registration_hook = Some(hook);
        self
    }
    pub fn with_registration_preparation(
        mut self,
        preparation: Arc<dyn RegistrationPreparation>,
    ) -> Self {
        self.registration_preparation = Some(preparation);
        self
    }
    pub fn with_ordinary_spawn_owner(
        mut self,
        ordinary: Arc<crate::application::ordinary_spawn::OrdinarySpawnService>,
    ) -> Self {
        self.ordinary = Some(ordinary);
        self
    }
    /// Close admission before cancellation so delayed upgrade callbacks cannot
    /// create a producer after the caller has drained the effect lane.
    pub async fn shutdown_and_drain(&self) {
        self.runs
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .closing = true;
        self.shutdown.cancel();
        loop {
            let notified = self.runs.drained.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self
                .runs
                .state
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .active
                == 0
            {
                return;
            }
            notified.await;
        }
    }
    async fn run_inner(
        &self,
        socket: WebSocket,
        request: Request,
        preauth: tokio::sync::OwnedSemaphorePermit,
    ) -> Result<(), SessionError> {
        let (writer, mut reader) = socket.split();
        let mut first = receive_first(&mut reader, &self.shutdown)
            .await?
            .ok_or(SessionError::Cancelled)?;
        // Capture before token checking; revoke between authentication and core
        // attach cannot install a UI in a newer authorization generation.
        let epoch = self.core.auth_epoch();
        let config = self
            .services
            .config
            .snapshot()
            .map_err(|_| SessionError::Shutdown)?;
        if !authorize_first(
            &request,
            &self.services.auth,
            &config.config,
            &first,
            Timestamp::now(),
        ) {
            return Err(SessionError::AuthenticationExpired);
        }
        drop(preauth);
        let writer: Box<dyn FrameWriter> = Box::new(WsWriter(writer));
        if first.role == "ui" {
            self.services
                .note_authenticated_remote(&request, "ws", Timestamp::now());
            let binding = UiBinding {
                connection: self.sockets.next_ui()?,
                auth_epoch: epoch,
            };
            // A UI the PIN applies to is bound so a PIN change closes it (U09:
            // with a PIN set, an unproven local UI counts as remote too).
            let now_seconds = Timestamp::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_secs() as i64);
            let pin_applies = self.services.config.snapshot().map_or(true, |snapshot| {
                self.services
                    .auth
                    .treated_remote(&request, &snapshot.config, now_seconds)
            });
            // The dashboard's proof on this socket (followups stage 0). Without
            // it the socket still works, but does not answer a high-risk
            // approval (`ui_loop`).
            let proven = ui_socket_proof(
                &request,
                &first,
                &self.services.auth,
                &config.config,
                i64::from(self.services.bound_port()),
                now_seconds,
            );
            let pin = if pin_applies {
                Some(self.services.auth.bind_remote_ui(
                    &request,
                    &self.services.config,
                    binding,
                    Timestamp::now(),
                )?)
            } else {
                None
            };
            let writer: Box<dyn FrameWriter> = match &pin {
                Some(pin) => Box::new(PinUiWriter {
                    inner: writer,
                    authorization: pin.authorization(),
                }),
                None => writer,
            };
            let closed = self.sockets.insert_ui(binding, writer)?;
            let result = self
                .ui_loop(binding, first, &mut reader, &closed, pin.as_ref(), proven)
                .await;
            // Exact binding only. A revoke may already have detached/closed it.
            let detached = self.core.detach_ui(binding);
            if let Err(failure) = self.effects.apply(detached).await {
                (self.warning)("UI detach effects", &failure.error);
            }
            self.sockets.close_ui(binding).await?;
            result
        } else {
            if !matches!(first.r#type.as_str(), "register" | "reattach") {
                return Err(SessionError::InvalidRequest(
                    "unknown WebSocket role".into(),
                ));
            }
            // A wrapper is a process on this machine: it connects to 127.0.0.1
            // and, with a PIN set, shows the proof made from the private
            // config. A wrapper-role socket is not closed when access is
            // revoked (running sessions stay connected), so one opened from
            // elsewhere with a token and a PIN session would outlive both
            // and go on receiving input and painting output (audit N26).
            // Such a connection is not taken as a wrapper at all.
            let now_seconds = Timestamp::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_secs() as i64);
            if self
                .services
                .auth
                .treated_remote(&request, &config.config, now_seconds)
            {
                return Err(SessionError::InvalidRequest(
                    "wrapper connections are accepted only from this machine".into(),
                ));
            }
            let spawn_proof = registration_proof(&request)?;
            if first.r#type == "reattach" && spawn_proof.is_some() {
                return Err(SessionError::InvalidRequest(
                    "registration proof is only valid for initial registration".into(),
                ));
            }
            let connection = self.sockets.next_wrapper()?;
            let closed = self.sockets.reserve_wrapper(connection, writer)?;
            let requested = first.session_id;
            let reattach = first.r#type == "reattach";
            let has_master = auth::valid_token(&first.token, &config.config.token)
                || auth::valid_token(&auth::request_token(&request), &config.config.token);
            // This private envelope is for the authenticated wrapper transport
            // only. Do not pass the credential to the session or its observers.
            let previous_token = if reattach && !first.data.is_empty() {
                #[derive(serde::Deserialize)]
                struct ReattachCredential {
                    child_credential: String,
                }
                let data = std::mem::take(&mut first.data);
                (data.len() <= 512)
                    .then(|| serde_json::from_slice::<ReattachCredential>(&data).ok())
                    .flatten()
                    .map(|value| value.child_credential)
            } else {
                None
            };
            // The provider name comes from the wrapper: only the shape the
            // registration check allows reaches the session, its log file
            // names, history or the screen.
            let provider_ok = crate::profile::validation::valid_session_provider(&first.provider);
            let restored_metadata = if reattach && provider_ok {
                self.registration_preparation
                    .as_ref()
                    .and_then(|owner| owner.restored_metadata(&first))
            } else {
                None
            };
            let registration = if !provider_ok {
                Err(SessionError::InvalidRequest(INVALID_PROVIDER.into()))
            } else if reattach {
                self.core
                    .reattach(
                        ReattachRequest {
                            restored_metadata,
                            message: first,
                        },
                        connection,
                        Timestamp::now(),
                    )
                    .await
                    .map(|r| (r.binding, r.reattached, r.after_reattached, None, None))
            } else {
                SessionCore::register(
                    self.core.as_ref(),
                    RegisterRequest {
                        message: first,
                        spawn_proof,
                    },
                    connection,
                    Timestamp::now(),
                )
                .await
                .map(|r| {
                    (
                        r.binding,
                        r.registered,
                        r.after_registered,
                        r.startup_receipt,
                        Some(r.startup_metadata),
                    )
                })
            };
            let (binding, mut ack, effects, receipt, metadata) = match registration {
                Ok(registration) => registration,
                Err(error) => {
                    let rejection = if reattach {
                        reattach_rejection(requested, &error)
                    } else {
                        register_rejection(&error)
                    };
                    if let Some(rejection) = rejection {
                        let sent = self
                            .sockets
                            .reject_pending_wrapper(connection, rejection)
                            .await;
                        if let Err(error) = sent {
                            (self.warning)("registration rejection", &error);
                        }
                    }
                    self.sockets.close_pending_wrapper(connection).await?;
                    return Err(error);
                }
            };
            let prepared = async {
                if let Some(preparation) = &self.registration_preparation {
                    preparation.before_ack(binding, reattach).await?;
                    if !reattach {
                        preparation.prepare().await?;
                    }
                }
                Ok::<(), SessionError>(())
            }
            .await;
            if let Err(error) = prepared {
                drop(effects);
                self.sockets.close_pending_wrapper(connection).await?;
                if let Ok(effects) = self.core.disconnected(binding, Timestamp::now())
                    && let Err(failure) = self.apply(effects).await
                {
                    (self.warning)("failed registration preparation cleanup", &failure);
                }
                return Err(error);
            }
            let mut startup = if let Some(receipt) = receipt {
                let prepared = if let Some(owner) = &self.startups {
                    owner.prepare_registration(receipt).await.map_err(|_| {
                        SessionError::Transport("wrapper startup ownership transfer failed".into())
                    })
                } else {
                    Err(SessionError::Transport(
                        "wrapper startup owner is unavailable".into(),
                    ))
                };
                match prepared {
                    Ok(guard) => Some(guard),
                    Err(error) => {
                        drop(effects);
                        self.sockets.close_pending_wrapper(connection).await?;
                        if let Ok(effects) = self.core.disconnected(binding, Timestamp::now())
                            && let Err(failure) = self.apply(effects).await
                        {
                            (self.warning)("failed startup transfer cleanup", &failure);
                        }
                        return Err(error);
                    }
                }
            } else {
                None
            };
            if let Err(error) = self.sockets.bind_wrapper(binding) {
                drop(effects);
                if let Some(guard) = startup.take() {
                    guard.reject_before_ack();
                }
                self.sockets.close_pending_wrapper(connection).await?;
                if let Ok(effects) = self.core.disconnected(binding, Timestamp::now())
                    && let Err(failure) = self.apply(effects).await
                {
                    (self.warning)("failed registration cleanup", &failure);
                }
                return Err(error);
            }
            let result = async {
                if has_master {
                    let tokens = &self.services.child_tokens;
                    let token_error =
                        |_| SessionError::Transport("child credential unavailable".into());
                    if !reattach {
                        ack.token = tokens
                            .issue(&config.config.token, binding)
                            .map_err(token_error)?;
                    } else if let Some(token) = previous_token
                        && tokens
                            .restore(&token, &config.config.token, binding)
                            .map_err(token_error)?
                    {
                        ack.token = token;
                    }
                }
                let sent = self.sockets.acknowledge_wrapper(binding, ack).await;
                if let Some(guard) = startup.take() {
                    // Transfer is already disarmed before the first ACK byte.
                    // A write error does not prove the wrapper missed that ACK.
                    if sent.is_ok() {
                        guard.acknowledged();
                    } else {
                        guard.delivery_uncertain();
                    }
                }
                sent?;
                if reattach && let Some(preparation) = &self.registration_preparation {
                    preparation.prepare().await?;
                }
                if let (Some(hook), Some(metadata)) = (&self.registration_hook, &metadata) {
                    hook.registered(binding, metadata)?;
                }
                self.apply(effects).await?;
                // The baseline starts flushPendingInput only after reattach_ack.
                // Keep it owned by this socket lifecycle and poll the reader in
                // parallel so ACK/output frames can advance the input gate.
                let flush_cancel = TaskCancellation::default();
                let read = async {
                    let result = self.wrapper_loop(binding, &mut reader, &closed).await;
                    flush_cancel.cancel();
                    result
                };
                let flush = async {
                    if reattach {
                        let effects = self.core.flush(binding, &flush_cancel).await;
                        if let Err(error) = self.apply(effects).await {
                            (self.warning)("reattach input flush", &error);
                        }
                    }
                };
                let (result, ()) = tokio::join!(read, flush);
                result
            }
            .await;
            self.services.child_tokens.disconnect(binding);
            self.sockets.close_wrapper(binding).await?;
            match self.core.disconnected(binding, Timestamp::now()) {
                Ok(effects) => {
                    if let Err(error) = self.apply(effects).await {
                        (self.warning)("wrapper disconnect effects", &error);
                    }
                }
                Err(SessionError::StaleBinding | SessionError::NotFound(_)) => {}
                Err(error) => (self.warning)("wrapper disconnect", &error),
            }
            result
        }
    }
    async fn apply(&self, effects: CoreEffects) -> Result<(), SessionError> {
        self.effects
            .apply(effects)
            .await
            .map_err(|failure| failure.error)
    }
    async fn ui_loop(
        &self,
        binding: UiBinding,
        first: proto::Message,
        reader: &mut SplitStream<WebSocket>,
        closed: &Cancellation,
        pin: Option<&super::pin::RemotePinUi<'_>>,
        proven: bool,
    ) -> Result<(), SessionError> {
        let active =
            (first.ui_active_session_id > 0).then_some(LiveSessionId(first.ui_active_session_id));
        let priming = match pin {
            Some(pin) => self.core.attach_ui_authorized(
                binding,
                active,
                size(&first),
                pin.authorization(),
            )?,
            None => self.core.attach_ui(binding, active, size(&first))?,
        };
        if let Some(session) = active {
            match self
                .core
                .claim_ui_session(binding, session, size(&first), Timestamp::now())
            {
                Ok(effects) => self.apply(effects).await?,
                Err(SessionError::NotFound(_)) => {}
                Err(error) => return Err(error),
            }
        }
        self.sockets.send_ui_value(binding, &serde_json::json!({"type":"snapshot","hub_instance":priming.hub_instance,"sessions":priming.sessions})).await?;
        for frame in priming.ordered_frames {
            self.sockets.send_ui(binding, frame).await?;
        }
        loop {
            let batch = self.core.finish_ui_priming(binding)?;
            if batch.0.is_empty() {
                break;
            }
            self.apply(batch).await?;
        }
        let cancel = TaskCancellation::default();
        let ended = Cancellation::default();
        let (inputs, receiver) = tokio::sync::mpsc::unbounded_channel();
        let expiry = async {
            match pin {
                Some(pin) => pin.expiry().await,
                None => std::future::pending().await,
            }
        };
        tokio::pin!(expiry);
        let receive_loop = async {
            let result = loop {
                tokio::select! {
                    _ = self.shutdown.cancelled() => break Ok(()),
                    _ = closed.cancelled() => break Ok(()),
                    _ = ended.cancelled() => break Ok(()),
                    _ = &mut expiry => break Err(SessionError::AuthenticationExpired),
                incoming = receive(reader, &self.shutdown) => {
                    let message = match incoming { Ok(Some(message)) => message, Ok(None) => break Ok(()), Err(error) => break Err(error) };
                    if self.core.auth_epoch() != binding.auth_epoch { break Err(SessionError::AuthenticationExpired); }
                    if pin.is_some_and(|pin| !pin.is_valid()) { break Err(SessionError::AuthenticationExpired); }
                    let session = LiveSessionId(message.session_id);
                    let at = Timestamp::now();
                    let _accepted = if message.r#type == "pty_input" { None } else {
                        match self.core.authorize_ui_work(binding) {
                            Ok(permit) => Some(permit),
                            Err(error) => break Err(error),
                        }
                    };
                    let dismissed_snapshot = if message.r#type == "session_dismiss" { self.core.details(session).map(|details| details.snapshot) } else { None };
                    let effects = match message.r#type.as_str() {
                        "pty_input" => {
                            match self.core.claim_ui_session(binding, session, None, at) {
                                Ok(effects) => if let Err(error) = self.apply(effects).await { break Err(error); },
                                Err(SessionError::NotFound(_)) => continue,
                                Err(error) => break Err(error),
                            }
                            // A socket without the dashboard's proof (a program that
                            // holds only the token, or a dashboard let in without
                            // it) does not answer a high-risk approval: not with the
                            // card's button and not by typing (followups stage 0).
                            if !proven && self.core.high_risk_approval_open(session) {
                                let refused = serde_json::json!({"type":"input_refused","session_id":session.0,"reason":"proof_required"});
                                if let Err(error) = self.sockets.send_ui_value(binding, &refused).await { break Err(error); }
                                continue;
                            }
                            if let Some(details) = self.core.details(session) {
                                let authority = if !message.approval_candidate_key.is_empty()
                                    || message.approval_source_epoch != 0
                                {
                                    InputAuthority::UiApproval {
                                        ui: binding,
                                        answer: if message.sent_text.is_empty() { message.text.clone() } else { message.sent_text },
                                        identity: CandidateIdentity {
                                            key: message.approval_candidate_key,
                                            source_epoch: ApprovalSourceEpoch(message.approval_source_epoch),
                                            shape: String::new(),
                                        },
                                    }
                                } else {
                                    InputAuthority::Ui(binding)
                                };
                                // Invocation reserves the FIFO ticket synchronously;
                                // polling concurrent futures cannot reorder the frames.
                                if inputs.send(self.core.submit(details.binding, InputRequest { bytes: message.text.into_bytes(), authority }, at, &cancel)).is_err() {
                                    break Err(SessionError::Shutdown);
                                }
                            }
                            continue;
                        }
                        "ui_active_session" => self.core.claim_ui_session(binding, session, size(&message), at),
                        "approval_consumed" => self.core.consume_approval(binding, message, at),
                        "approval_resync" => self.core.resync_approval(binding, session, at),
                        "pty_resize" => {
                            let (_, effects) = self.core.resize(binding, session, TerminalSize { cols: message.cols, rows: message.rows }, at);
                            Ok(effects)
                        }
                        "session_history_reset" => self.core.reset_history_from_ui(binding, session, at),
                        "session_dismiss" => self.core.dismiss_from_ui(binding, session, at),
                        "attach_request" => self.services.record_ws_attachment(&message).map(|_| CoreEffects::default()),
                        _ => continue,
                    };
                    match effects {
                        Ok(effects) => {
                            let dismissed = effects.0.iter().any(|effect| matches!(effect, CoreEffect::Notify(CoreEvent::Dismissed(id)) if *id == session));
                            if let Err(error) = self.apply(effects).await { break Err(error); }
                            if dismissed && let (Some(ordinary), Some(snapshot)) = (&self.ordinary, dismissed_snapshot) { ordinary.dismissed(&snapshot).await; }
                        },
                        Err(SessionError::NotFound(_)) => {},
                        Err(SessionError::AuthenticationExpired) => break Err(SessionError::AuthenticationExpired),
                        Err(error) => (self.warning)("UI message", &error),
                    }
                }
                }
            };
            ended.cancel();
            // Detach membership first. The independent pump continues polling
            // accepted jobs while DrainUi waits, so their delayed Enter is not
            // vetoed by disconnect or a slow write to this browser.
            let detached = self.core.detach_ui(binding);
            if self.shutdown.is_cancelled() {
                cancel.cancel();
            }
            drop(inputs);
            if let Err(error) = self.apply(detached).await {
                (self.warning)("UI detach effects", &error);
            }
            result
        };
        let (result, _, _) = tokio::join!(
            receive_loop,
            pump_inputs(receiver, self.warning.as_ref()),
            self.ping_loop(binding, &ended),
        );
        result
    }
    async fn ping_loop(&self, binding: UiBinding, ended: &Cancellation) {
        let mut ping = tokio::time::interval_at(
            tokio::time::Instant::now() + UI_PING_INTERVAL,
            UI_PING_INTERVAL,
        );
        ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = ended.cancelled() => return,
                _ = self.shutdown.cancelled() => return,
                _ = ping.tick() => {
                    let value = serde_json::json!({"type":"ping"});
                    let sent = tokio::select! {
                        _ = ended.cancelled() => return,
                        sent = self.sockets.send_ui_value(binding, &value) => sent,
                    };
                    if let Err(error) = sent {
                        (self.warning)("UI keepalive", &error);
                        ended.cancel();
                        return;
                    }
                }
            }
        }
    }
    async fn wrapper_loop(
        &self,
        binding: SessionBinding,
        reader: &mut SplitStream<WebSocket>,
        closed: &Cancellation,
    ) -> Result<(), SessionError> {
        loop {
            let message = tokio::select! {
                _ = closed.cancelled() => return Ok(()),
                incoming = receive(reader, &self.shutdown) => match incoming? { Some(message) => message, None => return Ok(()) },
            };
            let effects = match message.r#type.as_str() {
                "headless_progress" => {
                    if message.session_id != 0 && message.session_id != binding.session.0 {
                        return Err(SessionError::InvalidRequest(
                            "invalid headless progress identity".into(),
                        ));
                    }
                    // Progress is best effort. A snapshot this Hub cannot read or
                    // refuses (another run, a regressed clock, after the end) is
                    // dropped with a warning, never fatal: the run keeps
                    // streaming its terminal output either way.
                    let observed =
                        crate::orchestration::headless_progress::decode_progress(&message.data)
                            .map_err(|_| {
                                SessionError::InvalidRequest("invalid headless progress".into())
                            })
                            .and_then(|progress| {
                                self.core.observe_headless_progress(binding, progress)
                            });
                    match observed {
                        Ok(effects) => effects,
                        Err(error) => {
                            (self.warning)("Headless progress", &error);
                            continue;
                        }
                    }
                }
                "pty_data" => {
                    // Audit U23: Claude writes the call before drawing the prompt;
                    // read it now so the record carries the whole command.
                    if crate::approval::shell_authority::mentions_command_heading(&message.data) {
                        self.core.refresh_pending_shell(binding.session).await;
                    }
                    self.core.observe_output(
                        binding,
                        OutputChunk {
                            bytes: message.data,
                            total_pty_bytes: message.pty_bytes,
                        },
                        Timestamp::now(),
                    )?
                }
                "pty_input_ack" => {
                    self.core.acknowledge(binding, InputSeq(message.input_seq));
                    continue;
                }
                "session_end" => self.core.observe_end(
                    binding,
                    SessionEnd {
                        declared_state: message.state,
                        exit_code: message.exit_code,
                        reason: message.reason,
                    },
                    Timestamp::now(),
                )?,
                _ => continue,
            };
            self.apply(effects).await?;
        }
    }
}
async fn pump_inputs(
    mut receiver: tokio::sync::mpsc::UnboundedReceiver<CoreFuture<'_, InputReceipt>>,
    warning: &Warning,
) {
    let mut jobs = FuturesUnordered::new();
    let mut receiving = true;
    while receiving || !jobs.is_empty() {
        tokio::select! {
            input = receiver.recv(), if receiving => match input {
                Some(input) => jobs.push(input),
                None => receiving = false,
            },
            Some(receipt) = jobs.next(), if !jobs.is_empty() => {
                let receipt: InputReceipt = receipt;
                if matches!(receipt.disposition, InputDisposition::Failed { .. }) {
                    warning("UI input delivery", &SessionError::Transport("input delivery incomplete".into()));
                }
            }
        }
    }
}
fn registration_proof(request: &Request) -> Result<Option<String>, SessionError> {
    let mut values = request
        .headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case(SPAWN_PROOF_HEADER));
    let Some((_, claim)) = values.next() else {
        return Ok(None);
    };
    if values.next().is_some()
        || claim.len() != 64
        || !claim
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(SessionError::InvalidRequest(
            "invalid internal registration proof".into(),
        ));
    }
    Ok(Some(claim.clone()))
}
/// The refusal of a register or reattach whose provider name does not have the
/// shape of a provider id. A reattaching wrapper gets it as `reattach_reject`,
/// so it stops retrying a name the Hub will never take.
const INVALID_PROVIDER: &str = "invalid provider";
fn reattach_rejection(requested: i64, error: &SessionError) -> Option<proto::Message> {
    let SessionError::InvalidRequest(reason) = error else {
        return None;
    };
    if !matches!(
        reason.as_str(),
        "invalid session_id" | "session dismissed" | "invalid replay_b64" | INVALID_PROVIDER
    ) {
        return None;
    }
    Some(proto::Message {
        r#type: "reattach_reject".into(),
        session_id: if reason == "invalid session_id" {
            0
        } else {
            requested
        },
        reason: reason.clone(),
        ..Default::default()
    })
}
/// The refusal of a first registration that the person who ran the wrapper
/// can act on (an AI only the dashboard starts): the wrapper prints its reason
/// in that terminal instead of a bare transport failure. Only this fixed reason
/// is sent; any other refusal still just closes the socket.
fn register_rejection(error: &SessionError) -> Option<proto::Message> {
    let SessionError::InvalidRequest(reason) = error else {
        return None;
    };
    (reason == crate::profile::declared::HUMAN_ONLY_DASHBOARD).then(|| proto::Message {
        r#type: REGISTER_REJECT.into(),
        reason: reason.clone(),
        ..Default::default()
    })
}
/// The frame type of [`register_rejection`]; the wrapper reads it in
/// `wrapper::transport::register`.
pub(crate) const REGISTER_REJECT: &str = "register_reject";
fn size(message: &proto::Message) -> Option<TerminalSize> {
    (message.cols > 0 && message.rows > 0).then_some(TerminalSize {
        cols: message.cols,
        rows: message.rows,
    })
}
fn pin_satisfied(
    request: &Request,
    auth_service: &super::pin::AuthService,
    config: &Config,
    now: Timestamp,
) -> bool {
    let seconds = now.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
    let pin_required = !config.remote_pin_hash.trim().is_empty()
        && auth_service.treated_remote(request, config, seconds);
    !pin_required
        || auth_service.has_valid_pin(
            request,
            config,
            now.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64,
        )
}
/// The dashboard's proof on a UI WebSocket (followups stage 0): the Hub token
/// in the first frame (not a source the config trusts without it), a UI cookie
/// this Hub handed out and still remembers, and an allowed Origin, which a
/// browser always sends on a WebSocket. A program holding only the token has to
/// ask the Hub for a cookie and forge the Origin; one let in without the token
/// gets no cookie at all.
fn ui_socket_proof(
    request: &Request,
    first: &proto::Message,
    auth_service: &super::pin::AuthService,
    config: &Config,
    port: i64,
    now: i64,
) -> bool {
    let origin = request.header("Origin").trim();
    !auth::presents_child_token(request)
        && auth::valid_token(&first.token, &config.token)
        && !origin.is_empty()
        && auth::request_origin_allowed(request, origin, port, &config.hub.allowed_hosts)
        && auth_service.valid_ui_cookie(request, config, now)
}
fn authorize_first(
    request: &Request,
    auth_service: &super::pin::AuthService,
    config: &Config,
    first: &proto::Message,
    now: Timestamp,
) -> bool {
    if super::child_token::is_child(&first.token) || auth::presents_child_token(request) {
        return false;
    }
    (auth::valid_token(&first.token, &config.token) || auth::token_or_trusted(request, config))
        && pin_satisfied(request, auth_service, config, now)
}
/// The upgrade request alone would pass `authorize_first`. Such a socket waits
/// in the authorized pool; the first frame is still checked as before. A
/// browser cannot put a header on a WebSocket, so the dashboard shows its
/// asset ticket in the URL instead: that only picks the pool (U05, U07).
fn authorized_upgrade(
    request: &Request,
    auth_service: &super::pin::AuthService,
    config: &Config,
    now: Timestamp,
) -> bool {
    let seconds = now
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64);
    (auth::token_or_trusted(request, config)
        || auth::valid_asset_ticket(&request.query("ticket"), &config.token, seconds))
        && pin_satisfied(request, auth_service, config, now)
}
struct WsWriter(SplitSink<WebSocket, WsMessage>);
struct PinUiWriter {
    inner: Box<dyn FrameWriter>,
    authorization: Arc<dyn UiAuthorization>,
}
impl FrameWriter for PinUiWriter {
    fn write<'a>(&'a mut self, frame: WireFrame) -> CoreFuture<'a, Result<(), SessionError>> {
        self.write_guarded(frame, Box::new(|dispatch| dispatch()))
    }
    fn write_guarded<'a>(
        &'a mut self,
        frame: WireFrame,
        guard: InputSendGuard<'a>,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        if matches!(frame, WireFrame::Close) {
            return self.inner.write_guarded(frame, guard);
        }
        let authorization = self.authorization.clone();
        self.inner.write_guarded(
            frame,
            Box::new(move |dispatch| {
                if !authorization.is_valid() {
                    return Err(SessionError::AuthenticationExpired);
                }
                guard(dispatch)
            }),
        )
    }
}
impl FrameWriter for WsWriter {
    fn write<'a>(&'a mut self, frame: WireFrame) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async move {
            let message = match frame {
                WireFrame::Text(text) => WsMessage::Text(text.into()),
                WireFrame::Close => WsMessage::Close(None),
            };
            self.0
                .send(message)
                .await
                .map_err(|error| SessionError::Transport(error.to_string()))
        })
    }
    fn write_guarded<'a>(
        &'a mut self,
        frame: WireFrame,
        guard: InputSendGuard<'a>,
    ) -> CoreFuture<'a, Result<(), SessionError>> {
        Box::pin(async move {
            let message = match frame {
                WireFrame::Text(text) => WsMessage::Text(text.into()),
                WireFrame::Close => WsMessage::Close(None),
            };
            std::future::poll_fn(|cx| std::pin::Pin::new(&mut self.0).poll_ready(cx))
                .await
                .map_err(|error| SessionError::Transport(error.to_string()))?;
            // The core validates and calls start_send under one state lock.
            // Only this synchronous dispatch is inside that critical section;
            // flushing the network occurs after the core releases its lock.
            {
                let mut message = Some(message);
                let mut dispatch = || {
                    let message = message.take().ok_or_else(|| {
                        SessionError::InvalidRequest("approval frame dispatched twice".into())
                    })?;
                    std::pin::Pin::new(&mut self.0)
                        .start_send(message)
                        .map_err(|error| SessionError::Transport(error.to_string()))
                };
                guard(&mut dispatch)?;
            }
            self.0
                .flush()
                .await
                .map_err(|error| SessionError::Transport(error.to_string()))
        })
    }
}
fn reserve_preauth(
    capacity: &Arc<tokio::sync::Semaphore>,
) -> Result<tokio::sync::OwnedSemaphorePermit, Response> {
    capacity.clone().try_acquire_owned().map_err(|_| {
        Response::error(
            429,
            "too_many_unauthenticated_sockets",
            "WebSocket authentication capacity is full",
        )
    })
}
async fn receive_first<S>(
    reader: &mut S,
    cancel: &Cancellation,
) -> Result<Option<proto::Message>, SessionError>
where
    S: futures_util::Stream<Item = Result<WsMessage, axum::Error>> + Unpin,
{
    tokio::time::timeout(PREAUTH_TIMEOUT, receive(reader, cancel))
        .await
        .map_err(|_| SessionError::AuthenticationExpired)?
}
async fn receive<S>(
    reader: &mut S,
    cancel: &Cancellation,
) -> Result<Option<proto::Message>, SessionError>
where
    S: futures_util::Stream<Item = Result<WsMessage, axum::Error>> + Unpin,
{
    loop {
        let frame = tokio::select! { _ = cancel.cancelled() => return Ok(None), frame = reader.next() => match frame { Some(Ok(frame)) => frame, Some(Err(error)) => return Err(SessionError::Transport(error.to_string())), None => return Ok(None) } };
        let bytes = match frame {
            WsMessage::Text(text) => text.as_bytes().to_vec(),
            WsMessage::Binary(bytes) => bytes.to_vec(),
            WsMessage::Close(_) => return Ok(None),
            WsMessage::Ping(_) | WsMessage::Pong(_) => {
                // A continuously-ready control stream must still yield to the
                // absolute authentication deadline and shutdown cancellation.
                tokio::task::yield_now().await;
                continue;
            }
        };
        if bytes.len() > MAX_PAYLOAD_BYTES {
            return Err(SessionError::InvalidRequest(
                "WebSocket message exceeds limit".into(),
            ));
        }
        return decode_payload(&bytes).map(Some);
    }
}

fn decode_payload(bytes: &[u8]) -> Result<proto::Message, SessionError> {
    if bytes.len() > MAX_PAYLOAD_BYTES {
        return Err(SessionError::InvalidRequest(
            "WebSocket message exceeds limit".into(),
        ));
    }
    proto::decode_wire(bytes)
        .map_err(|_| SessionError::InvalidRequest("invalid WebSocket JSON".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::pin::AuthService;
    // Followups stage 0: a UI socket has the dashboard's proof only with the
    // Hub token in its first frame (not a source trusted without it), a cookie
    // this Hub handed out, and an allowed Origin.
    #[test]
    fn stage0_a_ui_socket_needs_the_token_a_remembered_cookie_and_its_origin() {
        let auth = AuthService::default();
        let config = Config {
            token: "synthetic-token".into(),
            ..Default::default()
        };
        let now = 1_000;
        let page = Request {
            method: "GET".into(),
            path: "/".into(),
            query: "token=synthetic-token".into(),
            host: "127.0.0.1:47777".into(),
            remote_addr: "127.0.0.1:50000".into(),
            ..Default::default()
        };
        let cookie = auth.issue_ui_cookie(&page, &config, now).unwrap();
        let pair = cookie.split(';').next().unwrap().trim().to_owned();
        let upgrade = |headers: &[(&str, &str)]| Request {
            method: "GET".into(),
            path: "/ws".into(),
            host: "127.0.0.1:47777".into(),
            remote_addr: "127.0.0.1:50001".into(),
            headers: headers
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            ..Default::default()
        };
        let first = |token: &str| proto::Message {
            r#type: "register".into(),
            role: "ui".into(),
            token: token.into(),
            ..Default::default()
        };
        let origin = "http://127.0.0.1:47777";
        let proof = |request: &Request, message: &proto::Message| {
            ui_socket_proof(request, message, &auth, &config, 47777, now)
        };
        let token = first("synthetic-token");
        assert!(proof(
            &upgrade(&[("Cookie", &pair), ("Origin", origin)]),
            &token
        ));
        assert!(!proof(&upgrade(&[("Origin", origin)]), &token), "no cookie");
        assert!(!proof(&upgrade(&[("Cookie", &pair)]), &token), "no Origin");
        assert!(
            !proof(
                &upgrade(&[("Cookie", &pair), ("Origin", "http://evil.example")]),
                &token
            ),
            "another origin"
        );
        assert!(
            !proof(
                &upgrade(&[("Cookie", &pair), ("Origin", origin)]),
                &first("")
            ),
            "let in without the token"
        );
        assert!(
            !proof(
                &upgrade(&[("Cookie", &pair), ("Origin", origin)]),
                &first("another-token")
            ),
            "a wrong token"
        );
    }
    #[test]
    fn audit_a01_preauth_capacity_is_released_by_permit_drop() {
        let capacity = Arc::new(tokio::sync::Semaphore::new(MAX_PREAUTH_SOCKETS));
        let mut permits = (0..MAX_PREAUTH_SOCKETS)
            .map(|_| reserve_preauth(&capacity).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(reserve_preauth(&capacity).unwrap_err().status, 429);
        drop(permits.pop());
        assert!(reserve_preauth(&capacity).is_ok());
        drop(permits);
        assert_eq!(capacity.available_permits(), MAX_PREAUTH_SOCKETS);
    }
    #[tokio::test(start_paused = true)]
    async fn audit_a01_first_message_keeps_payload_and_cancellation_guards() {
        let cancel = Cancellation::default();
        let mut valid = futures_util::stream::iter([Ok(WsMessage::Text(
            "{\"type\":\"auth\",\"role\":\"ui\"}".into(),
        ))]);
        assert_eq!(
            receive_first(&mut valid, &cancel)
                .await
                .unwrap()
                .unwrap()
                .role,
            "ui"
        );
        let mut large = futures_util::stream::iter([Ok(WsMessage::Binary(
            vec![b' '; MAX_PAYLOAD_BYTES + 1].into(),
        ))]);
        assert!(matches!(
            receive_first(&mut large, &cancel).await,
            Err(SessionError::InvalidRequest(_))
        ));
        cancel.cancel();
        let mut silent = futures_util::stream::pending();
        assert!(receive_first(&mut silent, &cancel).await.unwrap().is_none());
    }
    #[tokio::test(start_paused = true)]
    async fn audit_a01_silent_and_control_only_peers_have_an_absolute_deadline() {
        let cancel = Cancellation::default();
        let mut silent = futures_util::stream::pending();
        let result =
            tokio::time::timeout(PREAUTH_TIMEOUT * 2, receive_first(&mut silent, &cancel)).await;
        assert!(
            matches!(result, Ok(Err(SessionError::AuthenticationExpired))),
            "silent peer outlived authentication deadline"
        );
        let mut controls = Box::pin(futures_util::stream::unfold((), |()| async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            Some((Ok(WsMessage::Ping(Vec::new().into())), ()))
        }));
        let started = tokio::time::Instant::now();
        let result =
            tokio::time::timeout(PREAUTH_TIMEOUT * 2, receive_first(&mut controls, &cancel)).await;
        assert!(
            matches!(result, Ok(Err(SessionError::AuthenticationExpired))),
            "control peer extended authentication deadline"
        );
        assert_eq!(tokio::time::Instant::now() - started, PREAUTH_TIMEOUT);
    }
    fn request() -> Request {
        Request {
            method: "GET".into(),
            path: "/ws".into(),
            host: "127.0.0.1:49200".into(),
            remote_addr: "127.0.0.1:54321".into(),
            ..Default::default()
        }
    }
    #[test]
    fn audit_u07_only_a_fully_authorized_upgrade_leaves_the_shared_pool() {
        let config = Config {
            token: "synthetic-hub-token".into(),
            ..Default::default()
        };
        let auth = AuthService::default();
        let mut request = request();
        assert!(!authorized_upgrade(&request, &auth, &config, UNIX_EPOCH));
        request.headers = vec![("Authorization".into(), "Bearer stale-token".into())];
        assert!(!authorized_upgrade(&request, &auth, &config, UNIX_EPOCH));
        request.headers = vec![("Authorization".into(), format!("Bearer {}", config.token))];
        assert!(authorized_upgrade(&request, &auth, &config, UNIX_EPOCH));
        // The token cookie of an earlier version no longer counts (U05).
        request.headers = vec![(
            "Cookie".into(),
            format!("{}={}", auth::TOKEN_COOKIE, config.token),
        )];
        assert!(!authorized_upgrade(&request, &auth, &config, UNIX_EPOCH));
        request.headers = vec![("Authorization".into(), format!("Bearer {}", config.token))];
        // A remote token holder without the PIN still waits in the shared pool.
        request
            .headers
            .push(("X-Forwarded-For".into(), "203.0.113.9".into()));
        assert!(authorized_upgrade(&request, &auth, &config, UNIX_EPOCH));
        let pinned = Config {
            remote_pin_hash: "synthetic-nonempty-hash".into(),
            ..config.clone()
        };
        assert!(!authorized_upgrade(&request, &auth, &pinned, UNIX_EPOCH));
    }
    #[test]
    fn child_credential_is_never_a_websocket_login_even_on_trusted_loopback() {
        let config = Config {
            token: "synthetic-hub-token".into(),
            hub: crate::config::HubConfig {
                allow_loopback_without_token: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let auth = AuthService::default();
        let mut request = request();
        let child = "child-v1.synthetic";
        let first = proto::Message {
            token: child.into(),
            ..Default::default()
        };
        assert!(!authorize_first(
            &request, &auth, &config, &first, UNIX_EPOCH
        ));
        request
            .headers
            .push(("Authorization".into(), format!("Bearer {child}")));
        assert!(!authorize_first(
            &request,
            &auth,
            &config,
            &Default::default(),
            UNIX_EPOCH
        ));
    }
    #[test]
    fn first_message_token_or_http_header_fallback() {
        let config = Config {
            token: "synthetic-hub-token".into(),
            ..Default::default()
        };
        let auth = AuthService::default();
        let mut request = request();
        let mut first = proto::Message {
            token: config.token.clone(),
            ..Default::default()
        };
        assert!(authorize_first(
            &request, &auth, &config, &first, UNIX_EPOCH
        ));
        first.token = "stale-local-storage-value".into();
        assert!(!authorize_first(
            &request, &auth, &config, &first, UNIX_EPOCH
        ));
        // The token cookie of an earlier version no longer counts (U05).
        request.headers.push((
            "Cookie".into(),
            format!("{}={}", auth::TOKEN_COOKIE, config.token),
        ));
        assert!(!authorize_first(
            &request, &auth, &config, &first, UNIX_EPOCH
        ));
        request
            .headers
            .push(("Authorization".into(), format!("Bearer {}", config.token)));
        assert!(authorize_first(
            &request, &auth, &config, &first, UNIX_EPOCH
        ));
    }
    #[test]
    fn remote_first_frame_also_requires_live_pin_cookie() {
        let config = Config {
            token: "synthetic-hub-token".into(),
            remote_pin_hash: "synthetic-nonempty-hash".into(),
            auth_cookie_secret: "synthetic-cookie-secret".into(),
            ..Default::default()
        };
        let auth = AuthService::default();
        let first = proto::Message {
            token: config.token.clone(),
            ..Default::default()
        };
        let mut request = request();
        // A loopback socket must prove it is on this machine (U09).
        assert!(!authorize_first(
            &request, &auth, &config, &first, UNIX_EPOCH
        ));
        request.headers.push((
            super::super::pin::LOCAL_PROOF_HEADER.into(),
            super::super::pin::cli_local_proof(&config).unwrap(),
        ));
        assert!(authorize_first(
            &request, &auth, &config, &first, UNIX_EPOCH
        ));
        // The proof does not make a proxied request local.
        request
            .headers
            .push(("X-Forwarded-Proto".into(), "https".into()));
        assert!(!authorize_first(
            &request, &auth, &config, &first, UNIX_EPOCH
        ));
    }
    #[test]
    fn websocket_uses_whole_frame_decoder_and_go_byte_rules() {
        let frame =
            decode_payload(br#"{"type":"pty_data","data":[0,255],"unknown":1e999}"#).unwrap();
        assert_eq!(frame.data, [0, 255]);
        assert!(decode_payload(br#"{"type":"pty_data"} {}"#).is_err());
        assert!(decode_payload(br#"{"type":"pty_data","data":"invalid!"}"#).is_err());
        let bytes = vec![b' '; MAX_PAYLOAD_BYTES + 1];
        assert!(decode_payload(&bytes).is_err());
    }
    #[test]
    fn reattach_rejections_match_wire_reasons_without_internal_details() {
        let invalid = reattach_rejection(
            -1,
            &SessionError::InvalidRequest("invalid session_id".into()),
        )
        .unwrap();
        assert_eq!(invalid.r#type, "reattach_reject");
        assert_eq!(invalid.session_id, 0);
        let dismissed =
            reattach_rejection(7, &SessionError::InvalidRequest("session dismissed".into()))
                .unwrap();
        assert_eq!(dismissed.session_id, 7);
        assert!(
            reattach_rejection(7, &SessionError::Transport("private diagnostic".into())).is_none()
        );
    }
    /// A first registration refused for a reason the person can act on (an AI
    /// only the dashboard starts) tells the wrapper why; other refusals do not.
    #[test]
    fn a_registration_refused_for_the_dashboard_tells_the_wrapper_why() {
        let reason = crate::profile::declared::HUMAN_ONLY_DASHBOARD;
        let rejection = register_rejection(&SessionError::InvalidRequest(reason.into())).unwrap();
        assert_eq!(
            (rejection.r#type.as_str(), rejection.reason.as_str()),
            (REGISTER_REJECT, reason)
        );
        for other in [
            SessionError::InvalidRequest("invalid startup process identity".into()),
            SessionError::InvalidRequest(INVALID_PROVIDER.into()),
            SessionError::Transport("private diagnostic".into()),
        ] {
            assert!(register_rejection(&other).is_none());
        }
    }
    #[test]
    fn internal_registration_header_is_bounded_one_claim_and_never_disclosed() {
        let mut request = request();
        assert!(registration_proof(&request).unwrap().is_none());
        let proof = "a".repeat(64);
        request
            .headers
            .push((SPAWN_PROOF_HEADER.into(), proof.clone()));
        assert_eq!(registration_proof(&request).unwrap(), Some(proof.clone()));
        request
            .headers
            .push((SPAWN_PROOF_HEADER.to_uppercase(), proof));
        assert!(registration_proof(&request).is_err());
        for invalid in [
            String::new(),
            "b".repeat(65),
            "A".repeat(64),
            "z".repeat(64),
        ] {
            request.headers.truncate(1);
            request.headers[0].1 = invalid.clone();
            let error = registration_proof(&request).unwrap_err();
            assert_eq!(
                error,
                SessionError::InvalidRequest("invalid internal registration proof".into())
            );
        }
    }
}

#[cfg(test)]
#[path = "ws_transport_tests.rs"]
mod transport_tests;

#[cfg(test)]
#[path = "ws_pin_writer_tests.rs"]
mod pin_writer_tests;
