//! `/api/board-runs`: work the board's owner handed to this Hub's assignee,
//! which its picker (Many Iris) took and asks this Hub to open
//! (`application::board_runs`, many-iris #46).
//!
//! These routes take the picker's writer key, not the Hub's token: exactly one
//! `Authorization: Bearer <key>` that matches `picker_key_file` in
//! board-runs.json. They answer only a program on this machine: a loopback
//! connection with a local Host, no forwarding headers, no Origin or Cookie
//! (no page in a browser), and no query. No other route of the Hub takes that
//! key, and the Hub's token opens nothing here.
//!
//! - `POST /api/board-runs` `{project, item_id, request_id}` opens the card,
//!   once, after the board confirmed the assignee took that request.
//! - `GET /api/board-runs/<request_id>` says where the card's conversation is.
use super::auth;
use super::http::{Request, Response};
use crate::application::acp_sessions::AcpSessionError;
use crate::application::board_runs::{BoardRunError, BoardRuns, StartRequest};
use serde_json::json;
use std::sync::Arc;

pub const PATH: &str = "/api/board-runs";
pub const PREFIX: &str = "/api/board-runs/";
/// The longest request id taken in a path.
const ID_MAX: usize = 200;

/// The request id in `/api/board-runs/<request_id>`.
fn request_id(path: &str) -> Option<&str> {
    let id = path.strip_prefix(PREFIX)?;
    (!id.is_empty() && id.len() <= ID_MAX && !id.contains('/') && !id.chars().any(char::is_control))
        .then_some(id)
}

pub fn is_route(path: &str) -> bool {
    path == PATH || request_id(path).is_some()
}

pub fn methods(path: &str) -> Option<&'static [&'static str]> {
    if path == PATH {
        Some(&["POST"])
    } else {
        request_id(path).map(|_| &["GET"][..])
    }
}

pub struct BoardRunHttp {
    runs: Arc<BoardRuns>,
}

fn reject(status: u16, code: &str, detail: &str) -> Response {
    Response::error(status, code, detail).no_store()
}

fn refused(error: BoardRunError) -> Response {
    let (status, code) = match &error {
        BoardRunError::NotConfigured => (503, "board_runs_not_configured"),
        BoardRunError::BadRequest(_) => (400, "bad_request"),
        BoardRunError::NotTaken => (409, "not_taken"),
        BoardRunError::Paused => (409, "board_paused"),
        BoardRunError::Unreached => (502, "board_unreached"),
        BoardRunError::AlreadyStarted => (409, "already_started"),
        BoardRunError::NotFound => (404, "not_found"),
        BoardRunError::Ledger => (503, "ledger_unavailable"),
        BoardRunError::Folder(_) => (500, "folder_failed"),
        BoardRunError::Agent(AcpSessionError::Refused(_)) => (403, "refused"),
        BoardRunError::Agent(_) => (502, "agent_failed"),
        BoardRunError::AllowanceUsedUp => (409, "allowance_used_up"),
    };
    reject(
        status,
        code,
        &crate::notify::mask_outbound(&error.to_string()),
    )
}

impl BoardRunHttp {
    pub fn new(runs: Arc<BoardRuns>) -> Arc<Self> {
        Arc::new(Self { runs })
    }

    /// Header-only: run before the body is read, and again at the handler.
    pub fn preflight(&self, request: &Request) -> Result<(), Response> {
        if !self.runs.configured() {
            return Err(reject(
                503,
                "board_runs_not_configured",
                "board runs are not set up on this Hub (board-runs.json)",
            ));
        }
        let mut authorization = request
            .headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("authorization"));
        let presented = match (authorization.next(), authorization.next()) {
            (Some((_, value)), None) => value.strip_prefix("Bearer ").unwrap_or_default(),
            _ => "",
        };
        if !self.runs.picker_key_matches(presented) {
            return Err(reject(
                401,
                "unauthorized",
                "the picker's writer key named in board-runs.json is required",
            ));
        }
        if auth::logically_remote(request)
            || !request.query.is_empty()
            || request.headers.iter().any(|(name, _)| {
                name.eq_ignore_ascii_case("origin") || name.eq_ignore_ascii_case("cookie")
            })
        {
            return Err(reject(
                403,
                "board_run_origin",
                "only a program on this machine may ask (loopback, no browser, no query)",
            ));
        }
        let Some(methods) = methods(&request.path) else {
            return Err(reject(404, "not_found", "not found"));
        };
        if !methods.contains(&request.method.as_str()) {
            return Err(reject(405, "method_not_allowed", "method not allowed"));
        }
        Ok(())
    }

    pub async fn handle_authenticated(&self, request: &Request) -> Response {
        if let Err(error) = self.preflight(request) {
            return error;
        }
        if request.path == PATH {
            let Ok(start) = serde_json::from_slice::<StartRequest>(&request.body) else {
                return reject(
                    400,
                    "bad_request",
                    "the body is {project, item_id, request_id}",
                );
            };
            return match self.runs.start(&start).await {
                Ok(opened) => Response::json(200, &json!({"ok": true, "run": opened})).no_store(),
                Err(error) => refused(error),
            };
        }
        let id = request_id(&request.path).unwrap_or_default();
        match self.runs.state(id) {
            Ok(view) => Response::json(200, &json!({"ok": true, "run": view})).no_store(),
            Err(error) => refused(error),
        }
    }
}

#[cfg(test)]
mod tests;
