//! Adding or removing an AI CLI that a caller holding only the Hub token asks
//! for (the `many-ai-cli provider add` / `remove` commands, or an AI in a
//! session that read the token) is not applied. The Hub keeps the request as a
//! pending confirmation and tells the open dashboards; the person sees what
//! would run (the id, the command, every argument, with the ones that approve
//! tool calls on their own marked as dangerous) and approves or denies it. The
//! approval counts only when it carries the dashboard's proof
//! (`VerifiedUiOrigin`); the stored request is then applied exactly as it was
//! asked. A denial, or no answer within [`LIFETIME`], applies nothing.
//!
//! This is its own small store rather than the child-spawn confirmation path
//! (`terminal/session/confirmations.rs`): that one is bound to a parent
//! session, an admission reservation and a resolved child request, none of
//! which a registry change has. The ids here are random and never reused.
//!
//! Routes (under the provider prefix, `confirmations` is a reserved id):
//! `GET /api/providers/confirmations` (the pending ones, for the dashboard),
//! `GET /api/providers/confirmations/<id>` (the CLI polls the state),
//! `POST /api/providers/confirmations/<id>/approve` and `/deny` (the
//! dashboard's proof is required).
use super::{
    http::{Request, Response, decode_json},
    provider_routes,
};
use crate::{
    config::RuntimePaths,
    profile::{
        declared::auto_approve_arg,
        store::{ProviderRegistryStore, StoreError, is_builtin},
    },
    proto::{core::VerifiedUiOrigin, provider::Definition},
};
use serde_json::{Value, json};
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

/// How long a request waits for the person. The CLI waits a little longer than
/// this (`CLI_WAIT`), so it hears "expired" rather than giving up first.
pub const LIFETIME: Duration = Duration::from_secs(120);
/// The most requests that may wait at once. A caller holding only the token
/// cannot queue more (an identical request is the same entry, not a new one).
pub const MAX_PENDING: usize = 8;
/// Answered entries stay readable for the CLI that is polling for them.
const KEEP_ANSWERED: usize = 16;
const PREFIX: &str = "/api/providers/confirmations";

enum State {
    Pending,
    /// Approved and applied: the status and body the registry answered.
    Applied(u16, Vec<u8>),
    Denied,
    Expired,
}
struct Entry {
    id: String,
    request: Request,
    summary: Value,
    created: Instant,
    state: State,
}
pub struct ProviderConfirmations {
    entries: Mutex<Vec<Entry>>,
    lifetime: Duration,
}
impl Default for ProviderConfirmations {
    fn default() -> Self {
        Self::new(LIFETIME)
    }
}
/// What a request ended in, beyond its own answer: the request that was
/// applied after an approval (so the router can announce the change), or the
/// id of a confirmation that just started waiting (so it can tell the screens).
pub struct Outcome {
    pub response: Response,
    pub applied: Option<(Request, Response)>,
    pub pending: Option<String>,
}
impl Outcome {
    fn plain(response: Response) -> Self {
        Self {
            response,
            applied: None,
            pending: None,
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}
fn random_id() -> String {
    let mut bytes = [0u8; 12];
    // A failure here only makes the id predictable in a test sandbox; the
    // confirmation still needs the dashboard's proof to be approved.
    let _ = getrandom::fill(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl ProviderConfirmations {
    pub fn new(lifetime: Duration) -> Self {
        Self {
            entries: Mutex::new(vec![]),
            lifetime,
        }
    }
    fn expire(&self, entries: &mut Vec<Entry>) {
        for entry in entries.iter_mut() {
            if matches!(entry.state, State::Pending) && entry.created.elapsed() >= self.lifetime {
                entry.state = State::Expired;
            }
        }
        // Answered entries are kept only for the CLI polling for them.
        let answered = entries
            .iter()
            .filter(|e| !matches!(e.state, State::Pending))
            .count();
        let mut drop_more = answered.saturating_sub(KEEP_ANSWERED);
        entries.retain(|e| {
            if drop_more > 0 && !matches!(e.state, State::Pending) {
                drop_more -= 1;
                false
            } else {
                true
            }
        });
    }
    /// A request that waits for the person. `Err` when the queue is full.
    fn submit(&self, request: &Request, summary: Value) -> Result<String, ()> {
        let mut entries = lock(&self.entries);
        self.expire(&mut entries);
        // The same request asked again (a CLI retried) is the same entry.
        if let Some(same) = entries.iter().find(|e| {
            matches!(e.state, State::Pending)
                && e.request.method == request.method
                && e.request.path == request.path
                && e.request.query == request.query
                && e.request.body == request.body
        }) {
            return Ok(same.id.clone());
        }
        let pending = entries
            .iter()
            .filter(|e| matches!(e.state, State::Pending))
            .count();
        if pending >= MAX_PENDING {
            return Err(());
        }
        let id = random_id();
        entries.push(Entry {
            id: id.clone(),
            request: request.clone(),
            summary,
            created: Instant::now(),
            state: State::Pending,
        });
        Ok(id)
    }
    fn view(&self, entry: &Entry) -> Value {
        let left = self
            .lifetime
            .saturating_sub(entry.created.elapsed())
            .as_secs();
        match &entry.state {
            State::Pending => json!({
                "ok": true, "state": "pending", "id": entry.id,
                "summary": entry.summary, "expires_in_seconds": left,
            }),
            State::Applied(status, body) => json!({
                "ok": true, "state": "applied", "id": entry.id, "summary": entry.summary,
                "status": status,
                "result": serde_json::from_slice::<Value>(body).unwrap_or(Value::Null),
            }),
            State::Denied => json!({
                "ok": true, "state": "denied", "id": entry.id, "summary": entry.summary,
            }),
            State::Expired => json!({
                "ok": true, "state": "expired", "id": entry.id, "summary": entry.summary,
            }),
        }
    }
    fn pending_views(&self) -> Vec<Value> {
        let mut entries = lock(&self.entries);
        self.expire(&mut entries);
        entries
            .iter()
            .filter(|e| matches!(e.state, State::Pending))
            .map(|e| self.view(e))
            .collect()
    }
    fn state_view(&self, id: &str) -> Option<Value> {
        let mut entries = lock(&self.entries);
        self.expire(&mut entries);
        entries.iter().find(|e| e.id == id).map(|e| self.view(e))
    }
    /// The request to apply, taken out of the queue so that it can be answered
    /// only once. `None` when it is not waiting any more.
    fn take_pending(&self, id: &str) -> Option<Request> {
        let mut entries = lock(&self.entries);
        self.expire(&mut entries);
        let entry = entries
            .iter_mut()
            .find(|e| e.id == id && matches!(e.state, State::Pending))?;
        // Parked until `finish`, so a second approval cannot apply it again.
        entry.state = State::Denied;
        Some(entry.request.clone())
    }
    fn finish(&self, id: &str, state: State) {
        if let Some(entry) = lock(&self.entries).iter_mut().find(|e| e.id == id) {
            entry.state = state;
        }
    }
}

/// Whether the request is one this module answers.
pub fn is_confirmation_route(path: &str) -> bool {
    path == PREFIX || path.starts_with("/api/providers/confirmations/")
}
/// The methods the confirmation routes take, for the router's method guard.
pub fn methods(path: &str) -> &'static [&'static str] {
    if path.ends_with("/approve") || path.ends_with("/deny") {
        &["POST"]
    } else {
        &["GET"]
    }
}

fn args(values: &[String]) -> Vec<Value> {
    values
        .iter()
        .map(|text| json!({"text": text, "dangerous": auto_approve_arg(std::slice::from_ref(text)).is_some()}))
        .collect()
}
fn dangerous_in(values: &[Value]) -> bool {
    values.iter().any(|v| v["dangerous"] == true)
}
/// What the dialog shows for an added AI CLI: the id, the command, every
/// argument, the update command the Hub itself would run, and each permission
/// mode with the ones that approve tool calls on their own (or that are not in
/// the declared choices) marked dangerous.
pub fn summarize_add(def: &Definition) -> Value {
    let launch = def.launch.as_ref();
    let mut command_args = vec![];
    let mut launch_args = vec![];
    if let Some(launch) = launch {
        for (from, values) in [
            ("args", &launch.args),
            ("model_args", &launch.model_args),
            ("effort_args", &launch.effort_args),
        ] {
            for mut item in args(values) {
                item["from"] = from.into();
                launch_args.push(item);
            }
        }
        for (name, values) in &launch.permission_args {
            let mut items = args(values);
            for item in &mut items {
                item["from"] = format!("launch.permission_args.{name}").into();
            }
            launch_args.extend(items);
        }
        if let Some(headless) = &launch.headless {
            for mut item in args(&headless.args) {
                item["from"] = "headless.args".into();
                launch_args.push(item);
            }
        }
        command_args = launch_args.clone();
    }
    let mut modes = vec![];
    if let Some(permissions) = &def.permissions {
        for (name, values) in &permissions.modes {
            let items = args(values);
            let outside = name != "default" && !permissions.choices.iter().any(|c| c == name);
            modes.push(json!({
                "name": name,
                "args": items,
                "not_in_choices": outside,
                "dangerous": outside || dangerous_in(&items),
            }));
        }
    }
    let update = def
        .update
        .as_ref()
        .filter(|u| u.enabled.unwrap_or(false) || !u.executable.is_empty() || !u.args.is_empty());
    let update_value = update.map(|u| {
        json!({
            "command": u.executable,
            "args": args(&u.args),
            "version_args": args(&u.version_args),
        })
    });
    let dangerous = dangerous_in(&command_args)
        || modes.iter().any(|m| m["dangerous"] == true)
        || update_value
            .as_ref()
            .is_some_and(|u| dangerous_in(u["args"].as_array().map_or(&[][..], |a| a.as_slice())));
    json!({
        "kind": "add",
        "id": def.id,
        "display_name": def.display_name,
        "command": launch.map(|l| l.executable.as_str()).unwrap_or(""),
        "args": command_args,
        "permission_modes": modes,
        "update": update_value,
        "human_only": def.human_only,
        "dangerous": dangerous,
    })
}
fn summarize_remove(id: &str, display_name: &str, command: &str) -> Value {
    json!({
        "kind": "remove",
        "id": id,
        "display_name": display_name,
        "command": command,
        "args": [],
        "permission_modes": [],
        "update": Value::Null,
        "human_only": false,
        "dangerous": false,
    })
}

/// A copy of the request without the Hub token in its query: the stored
/// request is applied later, by the approval, which carries its own proof.
fn without_token(request: &Request) -> Request {
    let query = request
        .query
        .split('&')
        .filter(|pair| !pair.is_empty() && !pair.starts_with("token="))
        .collect::<Vec<_>>()
        .join("&");
    Request {
        query,
        headers: vec![],
        ..request.clone()
    }
}
fn remove_target(request: &Request) -> Option<&str> {
    let id = request.path.strip_prefix("/api/providers/")?;
    (request.method == "DELETE" && !id.is_empty() && !id.contains('/')).then_some(id)
}

/// The provider routes with the confirmation step in front of them. `ui` is
/// `Some` only when the router verified the dashboard's proof.
pub fn handle(
    request: &Request,
    confirmations: &ProviderConfirmations,
    store: &ProviderRegistryStore,
    paths: &RuntimePaths,
    ui: Option<&VerifiedUiOrigin>,
    command_found: &dyn Fn(&str) -> bool,
    warning: &dyn Fn(&'static str, &str, &StoreError),
) -> Option<Outcome> {
    if is_confirmation_route(&request.path) {
        return Some(confirmation_route(
            request,
            confirmations,
            store,
            paths,
            ui,
            command_found,
            warning,
        ));
    }
    if ui.is_none() {
        if request.method == "POST" && request.path == "/api/providers" {
            return Some(ask_to_add(request, confirmations));
        }
        if let Some(id) = remove_target(request)
            && id != "validate"
            && !is_builtin(id)
        {
            return Some(ask_to_remove(request, id, confirmations, store));
        }
    }
    provider_routes::handle(request, store, paths, ui, command_found, warning).map(Outcome::plain)
}

fn queued(confirmations: &ProviderConfirmations, request: &Request, summary: Value) -> Outcome {
    match confirmations.submit(&without_token(request), summary) {
        Ok(id) => Outcome {
            response: Response::json(
                202,
                &json!({
                    "ok": false, "state": "pending", "pending_confirmation": id,
                    "expires_in_seconds": confirmations.lifetime.as_secs(),
                    "detail": "waiting for the person to confirm on the dashboard",
                }),
            ),
            applied: None,
            pending: Some(id),
        },
        Err(()) => Outcome::plain(Response::error(
            429,
            "too_many_pending_confirmations",
            "too many changes are already waiting for the person's confirmation",
        )),
    }
}
fn ask_to_add(request: &Request, confirmations: &ProviderConfirmations) -> Outcome {
    let definition: Definition = match decode_json(request) {
        Ok(definition) => definition,
        Err(response) => return Outcome::plain(response),
    };
    if is_builtin(&definition.id) || definition.id == "shell" {
        return Outcome::plain(Response::error(
            409,
            "provider_id_reserved",
            "provider id is reserved",
        ));
    }
    queued(confirmations, request, summarize_add(&definition))
}
fn ask_to_remove(
    request: &Request,
    id: &str,
    confirmations: &ProviderConfirmations,
    store: &ProviderRegistryStore,
) -> Outcome {
    let found = store
        .snapshot()
        .ok()
        .and_then(|snapshot| snapshot.registry.lookup(id));
    let Some(found) = found else {
        return Outcome::plain(Response::error(
            404,
            "provider_not_found",
            "provider not found",
        ));
    };
    let command = found
        .definition
        .launch
        .as_ref()
        .map(|l| l.executable.clone())
        .unwrap_or_default();
    queued(
        confirmations,
        request,
        summarize_remove(id, &found.definition.display_name, &command),
    )
}

fn confirmation_route(
    request: &Request,
    confirmations: &ProviderConfirmations,
    store: &ProviderRegistryStore,
    paths: &RuntimePaths,
    ui: Option<&VerifiedUiOrigin>,
    command_found: &dyn Fn(&str) -> bool,
    warning: &dyn Fn(&'static str, &str, &StoreError),
) -> Outcome {
    let rest = request.path.strip_prefix(PREFIX).unwrap_or("");
    let parts: Vec<&str> = rest.split('/').filter(|p| !p.is_empty()).collect();
    match (request.method.as_str(), parts.as_slice()) {
        ("GET", []) => Outcome::plain(
            Response::json(
                200,
                &json!({"ok": true, "pending": confirmations.pending_views()}),
            )
            .no_store(),
        ),
        ("GET", [id]) => Outcome::plain(match confirmations.state_view(id) {
            Some(view) => Response::json(200, &view).no_store(),
            None => Response::error(404, "not_found", "no such confirmation"),
        }),
        ("POST", [id, action @ ("approve" | "deny")]) => {
            // The person's answer comes from the dashboard, or it does not count.
            let Some(ui) = ui else {
                return Outcome::plain(Response::error(
                    403,
                    "ui_required",
                    "a change to the AI CLIs is confirmed only from the dashboard",
                ));
            };
            let Some(stored) = confirmations.take_pending(id) else {
                return Outcome::plain(Response::error(
                    404,
                    "not_pending",
                    "this confirmation is not waiting any more (answered or expired)",
                ));
            };
            if *action == "deny" {
                confirmations.finish(id, State::Denied);
                return Outcome::plain(Response::json(
                    200,
                    &json!({"ok": true, "state": "denied"}),
                ));
            }
            // Applied exactly as it was asked, with the approval's own proof.
            let applied =
                provider_routes::handle(&stored, store, paths, Some(ui), command_found, warning)
                    .unwrap_or_else(|| {
                        Response::error(501, "migration_unimplemented", "not implemented")
                    });
            confirmations.finish(id, State::Applied(applied.status, applied.body.clone()));
            Outcome {
                response: Response::json(
                    200,
                    &json!({
                        "ok": true, "state": "applied", "status": applied.status,
                        "result": serde_json::from_slice::<Value>(&applied.body)
                            .unwrap_or(Value::Null),
                    }),
                ),
                applied: Some((stored, applied)),
                pending: None,
            }
        }
        (_, []) | (_, [_]) | (_, [_, _]) => Outcome::plain(Response::error(
            405,
            "method_not_allowed",
            "method not allowed",
        )),
        _ => Outcome::plain(Response::error(404, "not_found", "not found")),
    }
}

#[cfg(test)]
#[path = "provider_confirmations/tests.rs"]
mod tests;
