//! Session cards: the stopped sessions a person can see and continue after the
//! Hub was closed or stopped (the session-card plan's C2). The router applies
//! the same token, Host, Origin and PIN guards as every API before these run.
//!
//! - `GET /api/session-cards`: the stopped cards, newest first, as many as the
//!   setting keeps (`hub.session_card_limit`). Running sessions are in the live
//!   list (WebSocket), not here.
//! - `POST /api/session-cards/resume` `{"db_session_id", "risk_confirmed",
//!   "client_request_id"}`: ［続ける］. Starts one AI, only from the signed-in
//!   dashboard (this machine's, or a phone's through an allowed host).
//!   An AI CLI that names no conversation to the Hub is looked up in its own
//!   record; several possible ones are refused with `reason`
//!   `ambiguous_conversation` and `candidates`, and the screen sends the chosen
//!   `conversation_id`.
//! - `POST /api/session-cards/dismiss` `{"db_session_id"}`: ×. Takes the row off
//!   the cards for good; the history keeps it. Starts or stops nothing.
//! - `GET /api/session-cards?view=all&limit=&q=`: the recent conversations,
//!   closed ones included, one card each (see `ordinary_spawn::conversations`):
//!   `limit` cards (20) newest first, the pinned ones apart from them, the
//!   counts, and how many records are still being read.
//! - `POST /api/session-cards/pin` `{"db_session_id", "pinned"}`: keeps a
//!   conversation at the top, from the signed-in dashboard only.
//! - `GET /api/session-cards/transcript?session_db_id=&limit=&cursor=`: the
//!   earlier screen. The AI CLI's own conversation record, read and masked the
//!   way `/api/agent-chat` reads a running session's (same reply shape), also
//!   after a Hub restart. Starts nothing. The Hub's own terminal log, when
//!   session logging is on, stays at `/api/session-log?session_db_id=`.
use super::http::{JSON_BODY_LIMIT, Request, Response};
use crate::{
    application::{
        agent_history::AgentHistory,
        ordinary_spawn::{
            OrdinarySpawnService, conversations,
            resume::{self, ResumeError, ResumeOutcome, ResumeRequest},
        },
    },
    config::ConfigStore,
    proto::{
        core::{DbSessionId, HttpWaitCancellation, SessionStorage, VerifiedConfirmationRequest},
        time::Timestamp,
    },
};
use serde_json::json;
use std::sync::Arc;

pub const LIST: &str = "/api/session-cards";
pub const RESUME: &str = "/api/session-cards/resume";
pub const DISMISS: &str = "/api/session-cards/dismiss";
pub const PIN: &str = "/api/session-cards/pin";
pub const TRANSCRIPT: &str = "/api/session-cards/transcript";

pub fn is_route(path: &str) -> bool {
    matches!(path, LIST | RESUME | DISMISS | PIN | TRANSCRIPT)
}
pub fn methods(path: &str) -> &'static [&'static str] {
    match path {
        LIST | TRANSCRIPT => &["GET"],
        RESUME | DISMISS | PIN => &["POST"],
        _ => &[],
    }
}

pub struct SessionCardHttp {
    service: Arc<OrdinarySpawnService>,
    storage: Option<Arc<dyn SessionStorage>>,
    config: Arc<ConfigStore>,
    history: Option<Arc<AgentHistory>>,
}

#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct DismissRequest {
    db_session_id: i64,
}

#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct PinRequest {
    db_session_id: i64,
    pinned: bool,
}

fn body<T: serde::de::DeserializeOwned>(request: &Request) -> Result<T, Response> {
    serde_json::from_slice(&request.body[..request.body.len().min(JSON_BODY_LIMIT)])
        .map_err(|_| Response::error(400, "bad_request", "invalid json"))
}

impl SessionCardHttp {
    pub fn new(
        service: Arc<OrdinarySpawnService>,
        storage: Option<Arc<dyn SessionStorage>>,
        config: Arc<ConfigStore>,
    ) -> Self {
        Self {
            service,
            storage,
            config,
            history: None,
        }
    }
    /// The reader of the AI CLIs' own conversation records (the earlier screen).
    pub fn with_history(mut self, history: Arc<AgentHistory>) -> Self {
        self.history = Some(history);
        self
    }
    pub async fn handle_authenticated(
        &self,
        request: &Request,
        verified: &VerifiedConfirmationRequest,
        waiter: &HttpWaitCancellation,
        now: Timestamp,
        offset_seconds: i32,
    ) -> Response {
        match request.path.as_str() {
            LIST if request.query("view") == "all" => self.conversations(request).await,
            LIST => self.list(),
            PIN => self.pin(request, verified).await,
            RESUME => {
                self.resume(request, verified, waiter, now, offset_seconds)
                    .await
            }
            DISMISS => self.dismiss(request, verified),
            TRANSCRIPT => self.transcript(request).await,
            _ => Response::error(404, "not_found", "not found"),
        }
    }
    /// Reads files, so it runs off the async workers, like `/api/agent-chat`.
    async fn transcript(&self, request: &Request) -> Response {
        let (Some(storage), Some(history)) = (self.storage.clone(), self.history.clone()) else {
            return Response::error(503, "storage_unavailable", "saved sessions are unavailable");
        };
        let Some(id) = request
            .query("session_db_id")
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|id| *id > 0)
        else {
            return Response::error(400, "bad_request", "invalid session_db_id");
        };
        let service = self.service.clone();
        let query = (
            request.query("limit"),
            request.query("cursor"),
            request.query("offset"),
        );
        tokio::task::spawn_blocking(move || {
            read_transcript(&service, storage.as_ref(), &history, DbSessionId(id), query)
        })
        .await
        .unwrap_or_else(|_| {
            Response::error(500, "session_card_failed", "failed to read the session")
        })
    }
}
fn read_transcript(
    service: &OrdinarySpawnService,
    storage: &dyn SessionStorage,
    history: &AgentHistory,
    id: DbSessionId,
    (limit, cursor, offset): (String, String, String),
) -> Response {
    let row = match storage.session_card_row(id) {
        Ok(Some(row)) => row,
        Ok(None) => return Response::error(404, "session_not_found", "not_found"),
        Err(_) => {
            return Response::error(500, "session_card_failed", "failed to read the session");
        }
    };
    // A session the Hub still holds is read as it runs; a stopped one from
    // what its row keeps.
    // A held session that has stopped with no conversation of its own is read
    // as a stopped one, so the one it held is looked for.
    let held = service.held_session(row.id).filter(|_| {
        row.ended_at.is_empty()
            || !row.agent_session_id.is_empty()
            || crate::application::agent_history::ResumeSource::of(&row.provider).is_none()
    });
    let result = match held {
        Some(live) => history.chat(live, &limit, &cursor, &offset),
        None => match service.recorded_identity(storage, history, &row) {
            Some(identity) => history.chat_for(&identity, &limit, &cursor, &offset),
            None => Ok(AgentHistory::unlocated()),
        },
    };
    match result {
        Ok(value) => Response::json(200, &value),
        Err(error) => Response::error(error.status, error.code, error.detail),
    }
}
impl SessionCardHttp {
    async fn conversations(&self, request: &Request) -> Response {
        let limit = match request.query("limit").as_str() {
            "" => Some(conversations::DEFAULT_LIMIT),
            raw => raw
                .parse()
                .ok()
                .filter(|v| (1..=conversations::MAX_LIMIT).contains(v)),
        };
        let query = request.query("q");
        let Some(limit) = limit else {
            return Response::error(400, "bad_request", "invalid limit");
        };
        if query.chars().count() > conversations::MAX_QUERY {
            return Response::error(400, "bad_request", "invalid q");
        }
        let Some(storage) = self.storage.clone() else {
            return Response::json(
                200,
                &json!({"ok":true,"view":"all","limit":limit,"total":0,"matched":0,"pending":0,"pinned":[],"cards":[]}),
            );
        };
        let service = self.service.clone();
        let history = self.history.clone();
        let listed = tokio::task::spawn_blocking(move || {
            service.conversations(storage, history, limit, &query)
        })
        .await;
        match listed {
            Ok(Ok(list)) => Response::json(200, &list),
            _ => Response::error(
                500,
                "session_cards_failed",
                "failed to list recent conversations",
            ),
        }
    }
    async fn pin(&self, request: &Request, verified: &VerifiedConfirmationRequest) -> Response {
        if !verified.from_ui() {
            return Response::error(
                403,
                "dashboard_required",
                "the signed-in dashboard is required",
            );
        }
        let body: PinRequest = match body(request) {
            Ok(body) => body,
            Err(response) => return response,
        };
        let Some(storage) = self.storage.clone() else {
            return Response::error(503, "storage_unavailable", "saved sessions are unavailable");
        };
        let service = self.service.clone();
        let done = tokio::task::spawn_blocking(move || {
            service.pin_conversation(
                storage.as_ref(),
                DbSessionId(body.db_session_id),
                body.pinned,
            )
        })
        .await;
        match done {
            Ok(Ok(true)) => Response::json(200, &json!({"ok":true,"pinned":body.pinned})),
            Ok(Ok(false)) => Response::error(404, "session_not_found", "not_found"),
            _ => Response::error(
                500,
                "session_card_pin_failed",
                "failed to save the pinned conversation",
            ),
        }
    }
    fn list(&self) -> Response {
        let limit = self
            .config
            .snapshot()
            .map(|s| crate::config::session_card_limit(s.config.hub.session_card_limit))
            .unwrap_or(crate::config::SESSION_CARD_LIMIT_DEFAULT);
        let Some(storage) = &self.storage else {
            // No saved history (the database is unavailable): no cards.
            return Response::json(200, &json!({"ok":true,"limit":limit,"cards":[]}));
        };
        match self
            .service
            .session_cards(storage.as_ref(), usize::try_from(limit).unwrap_or(0))
        {
            Ok(cards) => Response::json(200, &json!({"ok":true,"limit":limit,"cards":cards})),
            Err(_) => Response::error(
                500,
                "session_cards_failed",
                "failed to list stopped sessions",
            ),
        }
    }
    async fn resume(
        &self,
        request: &Request,
        verified: &VerifiedConfirmationRequest,
        waiter: &HttpWaitCancellation,
        now: Timestamp,
        offset_seconds: i32,
    ) -> Response {
        let body: ResumeRequest = match body(request) {
            Ok(body) => body,
            Err(response) => return response,
        };
        let Some(storage) = &self.storage else {
            return Response::error(503, "storage_unavailable", "saved sessions are unavailable");
        };
        match self
            .service
            .resume_stopped(
                storage.clone(),
                self.history.clone(),
                body,
                verified,
                waiter,
                now,
                offset_seconds,
            )
            .await
        {
            Ok(ResumeOutcome::Started) => {
                Response::json(200, &json!({"ok":true,"status":"started"}))
            }
            Ok(ResumeOutcome::AlreadyRunning(live)) => Response::json(
                200,
                &json!({"ok":true,"status":"already_running","session_id":live.0}),
            ),
            Ok(ResumeOutcome::Starting) => {
                Response::json(200, &json!({"ok":true,"status":"starting"}))
            }
            // The same answers as `/api/spawn` (`risk_confirmation_required`
            // asks the screen to confirm and send `risk_confirmed: true`).
            Err(ResumeError::Spawn(error)) => {
                Response::error(error.status, error.code, error.detail)
            }
            Err(ResumeError::Ambiguous(candidates)) => Response::json(
                409,
                &json!({"ok":false,"error":"resume_unavailable",
                    "detail":resume::AMBIGUOUS_CONVERSATION,
                    "reason":resume::AMBIGUOUS_CONVERSATION,"candidates":candidates}),
            ),
            Err(ResumeError::Refused {
                status,
                code,
                reason,
                session,
            }) => {
                let mut value = json!({"ok":false,"error":code,"detail":reason,"reason":reason});
                if let Some(live) = session {
                    value["session_id"] = live.0.into();
                }
                Response::json(status, &value)
            }
        }
    }
    fn dismiss(&self, request: &Request, verified: &VerifiedConfirmationRequest) -> Response {
        // × is the person's own choice on the screen.
        if !verified.from_ui() {
            return Response::error(
                403,
                "dashboard_required",
                "the signed-in dashboard is required",
            );
        }
        let body: DismissRequest = match body(request) {
            Ok(body) => body,
            Err(response) => return response,
        };
        let Some(storage) = &self.storage else {
            return Response::error(503, "storage_unavailable", "saved sessions are unavailable");
        };
        match storage.dismiss_session_card(DbSessionId(body.db_session_id)) {
            Ok(true) => Response::json(200, &json!({"ok":true})),
            Ok(false) => Response::error(404, "session_not_found", "not_found"),
            Err(_) => Response::error(
                500,
                "session_card_dismiss_failed",
                "failed to take the session off the cards",
            ),
        }
    }
}
