//! Optional remote PIN sessions. Cookies are device-bound and live only while
//! their nonce exists in this Hub instance. No plaintext PIN is stored or logged.
use super::{
    auth::*,
    http::{Request, Response, decode_json, random_hex},
};
use crate::{
    config::{Config, ConfigStore},
    proto::wire::{Field, GoWire, Schema},
};
use hmac::{Hmac, KeyInit, Mac};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, sync::Mutex};

mod ui;
pub(super) use ui::RemotePinUi;

pub const UI_ORIGIN_COOKIE: &str = "MANY_AI_CLI_ui_origin";
/// The cookie of a browser the Hub opened itself (U09).
pub const LOCAL_COOKIE: &str = "MANY_AI_CLI_local";
const LOCAL_COOKIE_TTL: i64 = 7 * 24 * 60 * 60;
/// How many browsers the Hub opened are remembered at once (audit N25).
const MAX_LOCAL_MARKS: usize = 64;
/// The header a CLI on this machine sends to show it read the private config.
pub const LOCAL_PROOF_HEADER: &str = "X-Many-AI-CLI-Local";
/// Legacy CLI-local proof transport. New providers receive a scoped session
/// credential and do not need this Hub-wide proof.
pub const LOCAL_PROOF_ENV: &str = "MANY_AI_CLI_LOCAL_PROOF";
/// The proof a CLI on this machine presents with a PIN set. It is made from
/// the cookie secret in the private config, which a token holder elsewhere
/// does not have; revoking all access renews the secret and so the proof.
pub fn cli_local_proof(config: &Config) -> Option<String> {
    (!config.auth_cookie_secret.is_empty())
        .then(|| sign(&config.auth_cookie_secret, "local-cli-v1"))
}
const PIN_TTL: i64 = 12 * 60 * 60;
fn hex(bytes: impl AsRef<[u8]>) -> String {
    bytes.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}
fn sign(secret: &str, payload: &str) -> String {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC arbitrary key length");
    mac.update(payload.as_bytes());
    hex(mac.finalize().into_bytes())
}
pub(crate) fn signed(secret: &str, payload: &str, purpose: &str) -> String {
    format!("{payload}.{}", sign(secret, &format!("{purpose}{payload}")))
}
fn verify_signed<'a>(secret: &str, value: &'a str, purpose: &str) -> Option<&'a str> {
    if secret.is_empty() {
        return None;
    }
    let (payload, sig) = value.rsplit_once('.')?;
    if payload.is_empty() || !valid_token(sig, &sign(secret, &format!("{purpose}{payload}"))) {
        return None;
    }
    Some(payload)
}
pub fn valid_pin_format(pin: &str) -> bool {
    (6..=32).contains(&pin.len()) && pin.bytes().all(|b| b.is_ascii_digit())
}
fn user_agent_bucket(ua: &str) -> String {
    let ua = ua.to_lowercase();
    let brand = [
        "edg/",
        "chrome/",
        "firefox/",
        "safari/",
        "curl/",
        "many-ai-cli",
    ]
    .into_iter()
    .find(|v| ua.contains(v))
    .unwrap_or("other")
    .trim_end_matches('/');
    let os = ["windows", "android", "iphone", "ipad", "mac os", "linux"]
        .into_iter()
        .find(|v| ua.contains(v))
        .unwrap_or("other");
    format!("{brand}/{os}")
}
pub fn device_hash(request: &Request) -> String {
    // Only a login `tailscale serve` set counts; the header alone is what any
    // local program can send (audit C06).
    let identity = if let Some(login) = verified_tailscale_login(request) {
        format!("tailscale:{login}")
    } else {
        remote_ip(&request.remote_addr)
            .map(|v| v.to_string())
            .unwrap_or_else(|| request.remote_addr.trim().into())
    };
    hex(Sha256::digest(
        format!(
            "{identity}\0{}",
            user_agent_bucket(request.header("User-Agent"))
        )
        .as_bytes(),
    ))[..16]
        .into()
}
fn rate_key(request: &Request) -> String {
    if is_loopback(&request.remote_addr) && logically_remote(request) {
        let Some(login) = verified_tailscale_login(request) else {
            // Behind a proxy that names no verified Tailscale user, every
            // remote client arrives from the same loopback address. They share
            // one staged lock (60, 300, 1800 s) instead of only the global one
            // (U08). A `Tailscale-User-Login` that `tailscaled` did not set is
            // no name: a client could change it on every attempt (audit C06).
            return "remote:anon".into();
        };
        return format!(
            "ts:{}",
            &hex(Sha256::digest(format!("tailscale:{login}").as_bytes()))[..16]
        );
    }
    remote_ip(&request.remote_addr)
        .map(|v| v.to_string())
        .unwrap_or_else(|| request.remote_addr.trim().into())
}
const SECOND_NANOS: i128 = 1_000_000_000;
/// Each further lock of the same key, and of the global counter, lasts longer.
/// A key or the global counter starts again from the first step after an hour
/// without attempts.
const LOCK_SECONDS: [i128; 3] = [60, 300, 1800];
fn unix_nanos(at: crate::proto::time::Timestamp) -> i128 {
    match at.duration_since(crate::proto::time::UNIX_EPOCH) {
        Ok(d) => d.as_nanos() as i128,
        Err(e) => -(e.duration().as_nanos() as i128),
    }
}
#[derive(Default)]
struct Attempt {
    fails: u32,
    level: usize,
    until: Option<i128>,
    last: i128,
}
/// A lock that one attempt has just started: for its own key, or for every
/// key at once (the global counter).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lockout {
    pub seconds: i64,
    pub global: bool,
}
#[derive(Default)]
pub struct Limiter {
    ips: BTreeMap<String, Attempt>,
    global_fails: u32,
    global_level: usize,
    /// The level before the last global lock started, to take it back.
    global_level_before: usize,
    global_until: Option<i128>,
    global_seen: Option<i128>,
    started: Vec<Lockout>,
}
impl Limiter {
    pub fn retry_after(&mut self, key: &str, now: i64) -> i64 {
        self.retry_after_nanos(key, i128::from(now) * SECOND_NANOS)
    }
    pub fn retry_after_at(&mut self, key: &str, at: crate::proto::time::Timestamp) -> i64 {
        self.retry_after_nanos(key, unix_nanos(at))
    }
    fn retry_after_nanos(&mut self, key: &str, now: i128) -> i64 {
        self.ips.retain(|_, a| {
            now - a.last <= 3600 * SECOND_NANOS || a.until.is_some_and(|until| now <= until)
        });
        if let Some(until) = self.global_until.filter(|until| now < *until) {
            return ((until - now) / SECOND_NANOS + 1) as i64;
        }
        self.ips
            .get(key)
            .and_then(|a| a.until)
            .filter(|until| now < *until)
            .map(|until| ((until - now) / SECOND_NANOS + 1) as i64)
            .unwrap_or(0)
    }
    pub fn begin(&mut self, key: &str, now: i64) -> i64 {
        self.begin_nanos(key, i128::from(now) * SECOND_NANOS)
    }
    pub fn begin_at(&mut self, key: &str, at: crate::proto::time::Timestamp) -> i64 {
        self.begin_nanos(key, unix_nanos(at))
    }
    fn begin_nanos(&mut self, key: &str, now: i128) -> i64 {
        let retry = self.retry_after_nanos(key, now);
        if retry > 0 {
            return retry;
        }
        if !key.is_empty() {
            let a = self.ips.entry(key.into()).or_default();
            a.last = now;
            a.fails += 1;
            if a.fails >= 5 {
                let seconds = LOCK_SECONDS[a.level.min(2)];
                a.until = Some(now + seconds * SECOND_NANOS);
                a.level = (a.level + 1).min(2);
                a.fails = 0;
                self.started.push(Lockout {
                    seconds: seconds as i64,
                    global: false,
                });
            }
        }
        // The global counter covers clients that each present a new key (a
        // proxy can forward any Tailscale-User-Login), so it is staged too.
        if self
            .global_seen
            .is_none_or(|seen| now - seen > 3600 * SECOND_NANOS)
        {
            self.global_fails = 0;
            self.global_level = 0;
        }
        self.global_seen = Some(now);
        self.global_fails += 1;
        if self.global_fails >= GLOBAL_ATTEMPTS {
            let seconds = LOCK_SECONDS[self.global_level];
            self.global_level_before = self.global_level;
            self.global_until = Some(now + seconds * SECOND_NANOS);
            self.global_level = (self.global_level + 1).min(2);
            self.global_fails = 0;
            self.started.push(Lockout {
                seconds: seconds as i64,
                global: true,
            });
        }
        // Callers take these right after `begin`; the cap only matters for a
        // caller that never does.
        if self.started.len() > 8 {
            self.started.drain(..self.started.len() - 8);
        }
        0
    }
    /// Locks started since the last call (U08: the owner is told).
    pub fn take_started(&mut self) -> Vec<Lockout> {
        std::mem::take(&mut self.started)
    }
    /// A right PIN. `started_global` says this attempt's `begin` started the
    /// lock that covers every client. A right PIN is no failed attempt (audit
    /// U1-B2): it comes off the global count, and a global lock it started is
    /// taken back. Without the PIN nobody makes a success, so the limit for
    /// guesses stays the same.
    pub fn success(&mut self, key: &str, started_global: bool) {
        if !key.is_empty() {
            self.ips.remove(key);
        }
        if started_global {
            self.global_until = None;
            self.global_level = self.global_level_before;
            self.global_fails = GLOBAL_ATTEMPTS - 1;
        } else {
            self.global_fails = self.global_fails.saturating_sub(1);
        }
    }
}
/// Failed attempts from all clients within an hour that start the global lock.
const GLOBAL_ATTEMPTS: u32 = 30;
/// A PIN lock to report to the owner, with where the attempts came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LockoutAlert {
    pub source: String,
    pub device: String,
    pub seconds: i64,
    pub global: bool,
}
fn lockout_source(request: &Request) -> String {
    if is_loopback(&request.remote_addr) && logically_remote(request) {
        let Some(login) = verified_tailscale_login(request) else {
            return "a client through the local proxy".into();
        };
        let login: String = login.chars().filter(|c| !c.is_control()).take(64).collect();
        return format!("Tailscale user {login}");
    }
    remote_ip(&request.remote_addr)
        .map(|v| v.to_string())
        .unwrap_or_else(|| "unknown".into())
}
#[derive(Clone)]
struct Session {
    expiry: i64,
    device: String,
    issued: u64,
    policy: [u8; 32],
}
/// A browser the Hub opened itself, as the Hub remembers it (audit N25). The
/// cookie alone proves nothing: it must name a mark that is still here, so
/// logging out, changing the PIN, revoking all access and restarting the Hub
/// each end it.
struct LocalMark {
    expiry: i64,
    device: String,
}
#[derive(Default)]
struct State {
    sessions: BTreeMap<String, Session>,
    /// Local cookies handed out and still valid, by their nonce.
    local_marks: BTreeMap<String, LocalMark>,
    remote_uis: BTreeMap<crate::proto::core::UiConnectionId, ui::RemoteUi>,
    limiter: Limiter,
    alerts: Vec<LockoutAlert>,
    /// One-time launch codes and when each expires (U04).
    launch_codes: BTreeMap<String, i64>,
    /// The key the dashboard's UI cookie is signed with. It lives only in this
    /// Hub's memory: a program that reads `config.yaml` cannot sign a cookie
    /// without asking the Hub, and a restart ends every cookie handed out.
    ui_secret: String,
    /// UI cookies handed out and still valid, by their nonce, with their expiry
    /// (followups stage 0). A cookie the Hub does not remember proves nothing.
    ui_marks: BTreeMap<String, i64>,
    sequence: u64,
}
/// How many UI cookies the Hub remembers at once. Each dashboard load that
/// comes with the token gets one; the oldest is forgotten first.
const MAX_UI_MARKS: usize = 512;
/// How long a launch code in a browser's command line stays usable.
const LAUNCH_CODE_TTL: i64 = 60;
const MAX_LAUNCH_CODES: usize = 16;
#[derive(Default)]
pub struct AuthService {
    state: Mutex<State>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct PinRequest {
    pin: String,
    clear: bool,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct LoginRequest {
    pin: String,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct LaunchRequest {
    code: String,
}
impl GoWire for LaunchRequest {
    const GO_TYPE: &'static str = "LaunchRequest";
    const SCHEMAS: &'static [Schema] = &[Schema {
        name: "LaunchRequest",
        fields: &[Field {
            name: "code",
            kind: "string",
        }],
    }];
}
impl GoWire for LoginRequest {
    const GO_TYPE: &'static str = "LoginRequest";
    const SCHEMAS: &'static [Schema] = &[Schema {
        name: "LoginRequest",
        fields: &[Field {
            name: "pin",
            kind: "string",
        }],
    }];
}
impl GoWire for PinRequest {
    const GO_TYPE: &'static str = "PinRequest";
    const SCHEMAS: &'static [Schema] = &[Schema {
        name: "PinRequest",
        fields: &[
            Field {
                name: "pin",
                kind: "string",
            },
            Field {
                name: "clear",
                kind: "bool",
            },
        ],
    }];
}

pub fn cookie(name: &str, value: &str, strict: bool, max_age: i64, request: &Request) -> String {
    format!(
        "{name}={value}; Path=/; Max-Age={max_age}; HttpOnly{}; SameSite={}",
        if uses_https(request) { "; Secure" } else { "" },
        if strict { "Strict" } else { "Lax" }
    )
}
impl AuthService {
    pub fn has_valid_pin(&self, request: &Request, config: &Config, now: i64) -> bool {
        self.pin_session(request, config, now).is_some()
    }
    fn pin_session(&self, request: &Request, config: &Config, now: i64) -> Option<(String, i64)> {
        let value = request.cookie(PIN_COOKIE)?;
        let payload = verify_signed(&config.auth_cookie_secret, value, "")?;
        let parts: Vec<_> = payload.split('.').collect();
        if parts.len() != 3 || parts[1].is_empty() {
            return None;
        }
        let Ok(expiry) = parts[0].parse::<i64>() else {
            return None;
        };
        if expiry <= now || !valid_token(parts[2], &device_hash(request)) {
            return None;
        }
        let Ok(mut s) = self.state.lock() else {
            return None;
        };
        s.sessions.retain(|_, v| v.expiry > now);
        let valid = s.sessions.get(parts[1]).is_some_and(|v| {
            v.expiry == expiry
                && valid_token(&v.device, parts[2])
                && v.policy == ui::policy_key(&config.auth_cookie_secret, &config.remote_pin_hash)
        });
        valid.then(|| (parts[1].to_owned(), expiry))
    }
    /// Whether a request counts as remote for the PIN. With a PIN set, a
    /// request from this machine must also prove it: Host and proxy headers
    /// alone are what a relay (socat, nginx, a port forward) passes through
    /// unchanged, so they cannot tell a relayed stranger from the user (U09).
    /// The proof is the cookie the Hub gives a browser it opened itself, or the
    /// header the CLI makes from the private config.
    pub fn treated_remote(&self, request: &Request, config: &Config, now: i64) -> bool {
        logically_remote(request)
            || (!config.remote_pin_hash.trim().is_empty()
                && !self.proven_local(request, config, now))
    }
    fn proven_local(&self, request: &Request, config: &Config, now: i64) -> bool {
        if let Some(proof) = cli_local_proof(config) {
            let sent = request.header(LOCAL_PROOF_HEADER).trim();
            if !sent.is_empty() && valid_token(sent, &proof) {
                return true;
            }
        }
        let Some(value) = request.cookie(LOCAL_COOKIE) else {
            return false;
        };
        let Some(payload) = verify_signed(&config.auth_cookie_secret, value.trim(), "local-v1:")
        else {
            return false;
        };
        let Some((expiry, nonce)) = payload.split_once('.') else {
            return false;
        };
        let Ok(expiry) = expiry.parse::<i64>() else {
            return false;
        };
        if nonce.is_empty() || expiry <= now {
            return false;
        }
        // The cookie goes to every port of 127.0.0.1 (a browser does not keep
        // cookies apart by port), so its signature and date are not enough
        // (audit N25): the Hub must still remember having handed it out, to a
        // browser that looks the same.
        let device = device_hash(request);
        self.state.lock().is_ok_and(|mut s| {
            s.local_marks.retain(|_, mark| mark.expiry > now);
            s.local_marks
                .get(nonce)
                .is_some_and(|mark| mark.expiry == expiry && valid_token(&mark.device, &device))
        })
    }
    /// The cookie that marks a browser the Hub opened itself (through a
    /// launch code) as on this machine. It proves nothing without the token,
    /// and nothing once the Hub has forgotten the mark it names.
    fn local_cookie(&self, request: &Request, config: &Config, now: i64) -> Option<String> {
        if config.auth_cookie_secret.is_empty() {
            return None;
        }
        let expiry = now + LOCAL_COOKIE_TTL;
        let nonce = random_hex(16).ok()?;
        {
            let mut s = self.state.lock().ok()?;
            s.local_marks.retain(|_, mark| mark.expiry > now);
            while s.local_marks.len() >= MAX_LOCAL_MARKS {
                let oldest = s
                    .local_marks
                    .iter()
                    .min_by_key(|(_, mark)| mark.expiry)
                    .map(|(nonce, _)| nonce.clone())?;
                s.local_marks.remove(&oldest);
            }
            s.local_marks.insert(
                nonce.clone(),
                LocalMark {
                    expiry,
                    device: device_hash(request),
                },
            );
        }
        let payload = format!("{expiry}.{nonce}");
        Some(cookie(
            LOCAL_COOKIE,
            &signed(&config.auth_cookie_secret, &payload, "local-v1:"),
            true,
            LOCAL_COOKIE_TTL,
            request,
        ))
    }
    pub fn guard(
        &self,
        request: &Request,
        config: &Config,
        port: i64,
        methods: &[&str],
        now: i64,
    ) -> Result<(), Response> {
        guard_base(request, config, port, methods)?;
        if self.treated_remote(request, config, now)
            && !config.remote_pin_hash.trim().is_empty()
            && !self.has_valid_pin(request, config, now)
        {
            return Err(Response::error(401, "pin_required", "remote pin required").no_store());
        }
        Ok(())
    }
    fn issue(
        &self,
        request: &Request,
        secret: &str,
        pin_hash: &str,
        now: i64,
    ) -> Result<String, Response> {
        let nonce = random_hex(16)
            .map_err(|_| Response::error(500, "internal", "failed to create pin session"))?;
        let expiry = now + PIN_TTL;
        let device = device_hash(request);
        let mut s = self
            .state
            .lock()
            .map_err(|_| Response::error(500, "internal", "authentication unavailable"))?;
        s.sessions.retain(|_, v| v.expiry > now);
        while s.sessions.len() >= 256 {
            let key = s
                .sessions
                .iter()
                .min_by_key(|(_, v)| v.issued)
                .map(|(k, _)| k.clone())
                .unwrap();
            s.sessions.remove(&key);
        }
        s.sequence = s.sequence.saturating_add(1);
        let issued = s.sequence;
        s.sessions.insert(
            nonce.clone(),
            Session {
                expiry,
                device: device.clone(),
                issued,
                policy: ui::policy_key(secret, pin_hash),
            },
        );
        Ok(signed(secret, &format!("{expiry}.{nonce}.{device}"), ""))
    }
    pub fn status(&self, request: &Request, config: &Config, now: i64) -> Response {
        self.status_nanos(request, config, now, i128::from(now) * SECOND_NANOS)
    }
    pub fn status_at(
        &self,
        request: &Request,
        config: &Config,
        at: crate::proto::time::Timestamp,
    ) -> Response {
        let nanos = unix_nanos(at);
        self.status_nanos(
            request,
            config,
            nanos.div_euclid(SECOND_NANOS) as i64,
            nanos,
        )
    }
    fn status_nanos(&self, request: &Request, config: &Config, now: i64, nanos: i128) -> Response {
        let enabled = !config.remote_pin_hash.trim().is_empty();
        let remote = self.treated_remote(request, config, now);
        let authed = !enabled || !remote || self.has_valid_pin(request, config, now);
        let retry = if enabled && remote {
            self.state
                .lock()
                .map(|mut s| s.limiter.retry_after_nanos(&rate_key(request), nanos))
                .unwrap_or(1)
        } else {
            0
        };
        Response::json(200,&json!({"pin_enabled":enabled,"remote":remote,"remote_exposed":!config.hub.allowed_hosts.is_empty()||!config.hub.trusted_networks.is_empty(),"authed":authed,"locked":retry>0,"retry_after":retry})).no_store()
    }
    pub fn login(&self, request: &Request, config: &Config, now: i64) -> Response {
        self.login_nanos(request, config, now, i128::from(now) * SECOND_NANOS)
    }
    pub fn login_at(
        &self,
        request: &Request,
        config: &Config,
        at: crate::proto::time::Timestamp,
    ) -> Response {
        let nanos = unix_nanos(at);
        self.login_nanos(
            request,
            config,
            nanos.div_euclid(SECOND_NANOS) as i64,
            nanos,
        )
    }
    fn login_nanos(&self, request: &Request, config: &Config, now: i64, nanos: i128) -> Response {
        let mut started = Vec::new();
        let result = (|| {
            if config.remote_pin_hash.trim().is_empty() {
                return Response::json(200, &json!({"ok":true,"pin_enabled":false}));
            }
            if config.auth_cookie_secret.is_empty() {
                return Response::error(500, "internal", "pin not configured");
            }
            let body = match decode_json::<LoginRequest>(request) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let key = rate_key(request);
            let retry = self
                .state
                .lock()
                .map(|mut s| {
                    let retry = s.limiter.begin_nanos(&key, nanos);
                    started = s.limiter.take_started();
                    retry
                })
                .unwrap_or(1);
            if retry > 0 {
                return locked(retry);
            }
            if !valid_pin_format(&body.pin) {
                return Response::error(401, "bad_pin", "incorrect pin");
            }
            if !bcrypt::verify(&body.pin, &config.remote_pin_hash).unwrap_or(false) {
                let retry = self
                    .state
                    .lock()
                    .map(|mut s| s.limiter.retry_after_nanos(&key, nanos))
                    .unwrap_or(1);
                return if retry > 0 {
                    locked(retry)
                } else {
                    Response::error(401, "bad_pin", "incorrect pin")
                };
            }
            let started_global = started.iter().any(|lock| lock.global);
            if let Ok(mut s) = self.state.lock() {
                s.limiter.success(&key, started_global);
            }
            let value = match self.issue(
                request,
                &config.auth_cookie_secret,
                &config.remote_pin_hash,
                now,
            ) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let mut response = Response::json(200, &json!({"ok":true}));
            response
                .cookies
                .push(cookie(PIN_COOKIE, &value, true, PIN_TTL, request));
            response
        })();
        // A right PIN on the attempt that reached a limit takes that lock back
        // (the key's, and the global one since audit U1-B2), so none is reported.
        if result.status == 200 {
            started.clear();
        }
        if !started.is_empty()
            && let Ok(mut s) = self.state.lock()
        {
            let source = lockout_source(request);
            let device = user_agent_bucket(request.header("User-Agent"));
            for lock in started {
                if s.alerts.len() < 16 {
                    s.alerts.push(LockoutAlert {
                        source: source.clone(),
                        device: device.clone(),
                        seconds: lock.seconds,
                        global: lock.global,
                    });
                }
            }
        }
        result.no_store()
    }
    /// A code for opening the dashboard. It goes into the browser's command
    /// line instead of the token, which other users can read there on Linux
    /// and macOS; it works once, for a minute, and only for a connection this
    /// OS user opens (U04).
    pub fn mint_launch_code(&self, now: i64) -> Option<String> {
        let code = random_hex(16).ok()?;
        let mut s = self.state.lock().ok()?;
        s.launch_codes.retain(|_, expiry| *expiry > now);
        while s.launch_codes.len() >= MAX_LAUNCH_CODES {
            let oldest = s
                .launch_codes
                .iter()
                .min_by_key(|(_, expiry)| **expiry)
                .map(|(code, _)| code.clone())?;
            s.launch_codes.remove(&oldest);
        }
        s.launch_codes.insert(code.clone(), now + LAUNCH_CODE_TTL);
        Some(code)
    }
    /// `POST /api/auth/launch-code`: a client that holds the token and runs on
    /// this machine (the CLI, the tray, the launcher through its tunnel) asks
    /// for a code to open the dashboard with.
    pub fn launch_code(&self, request: &Request, now: i64) -> Response {
        if logically_remote(request) {
            return Response::error(403, "forbidden", "launch codes are issued only locally")
                .no_store();
        }
        match self.mint_launch_code(now) {
            Some(code) => {
                Response::json(200, &json!({"code": code, "expires_in": LAUNCH_CODE_TTL}))
                    .no_store()
            }
            None => Response::error(500, "internal", "launch code unavailable").no_store(),
        }
    }
    /// `POST /api/auth/launch`: the dashboard trades a launch code for the
    /// token. The code is spent on the first try, right or wrong. The
    /// connection must come from this machine, addressed as itself, and be
    /// opened by the Hub's own OS user, so another user who read the code in
    /// a process list cannot use it.
    pub fn launch(&self, request: &Request, config: &Config, port: u16, now: i64) -> Response {
        self.launch_with(request, config, now, |peer| {
            crate::process::listener::loopback_peer_is_own(peer, port).unwrap_or(false)
        })
    }
    /// `launch` with the OS's answer about the connection given.
    #[cfg(test)]
    pub fn launch_for_test(
        &self,
        request: &Request,
        config: &Config,
        now: i64,
        own_peer: bool,
    ) -> Response {
        self.launch_with(request, config, now, |_| own_peer)
    }
    fn launch_with(
        &self,
        request: &Request,
        config: &Config,
        now: i64,
        own_peer: impl FnOnce(u16) -> bool,
    ) -> Response {
        let refused = || Response::error(401, "launch_refused", "launch code refused").no_store();
        let body = match decode_json::<LaunchRequest>(request) {
            Ok(body) => body,
            Err(error) => return error.no_store(),
        };
        let valid = self.state.lock().is_ok_and(|mut s| {
            s.launch_codes.retain(|_, expiry| *expiry > now);
            s.launch_codes.remove(body.code.trim()).is_some()
        });
        if !valid || logically_remote(request) || config.token.is_empty() {
            return refused();
        }
        let Ok(peer) = request.remote_addr.trim().parse::<std::net::SocketAddr>() else {
            return refused();
        };
        if !is_loopback(&request.remote_addr) || !own_peer(peer.port()) {
            return refused();
        }
        let mut response = Response::json(200, &json!({"token": config.token})).no_store();
        // The browser the Hub opened counts as on this machine for the PIN (U09).
        if let Some(cookie) = self.local_cookie(request, config, now) {
            response.cookies.push(cookie);
        }
        response
    }
    /// `POST /api/auth/tailscale`: a browser on another device of the owner,
    /// reaching the Hub through `tailscale serve`, receives the token without
    /// typing it. Off unless `hub.tailscale_logins` names the login. Trusted
    /// only when all of these hold:
    /// - the connection is loopback and its client end belongs to root, which
    ///   is `tailscaled` (another local user cannot pose as the proxy);
    /// - tailscaled's serve configuration puts the Hub's port behind its own
    ///   HTTP(S) reverse proxy and nothing else: a raw TCP forward
    ///   (`--tcp`, `--tls-terminated-tcp`) passes every header the client
    ///   wrote, Funnel lets anyone in, and another app on the Hub's
    ///   `host:port` shares its origin (`tailscale_serve`);
    /// - it arrived over HTTPS (one `X-Forwarded-Proto`) and not through Funnel
    ///   (Funnel requests carry `Tailscale-Funnel-Request` and no identity);
    /// - it is the dashboard's own same-origin fetch (Fetch Metadata and an
    ///   allowed Origin), and the client address in `X-Forwarded-For` is
    ///   another device's, not this machine's own;
    /// - `Tailscale-User-Login`, which `tailscale serve` sets after removing any
    ///   the client sent, names a listed login. Tagged devices, this machine
    ///   itself when tagged, and shared-in users without a listed login get none.
    ///
    /// A PIN, when set, is still asked for afterwards like for any remote browser.
    pub fn tailscale(&self, request: &Request, config: &Config, port: u16) -> Response {
        tailscale_with(
            request,
            config,
            port,
            |peer| {
                crate::process::listener::loopback_peer_is_superuser(peer, port).unwrap_or(false)
            },
            crate::process::listener::tailscale_serve_fronts_only_the_hub,
            crate::process::listener::is_this_machine,
        )
    }
    /// `tailscale` with the OS's answers about the connection and this
    /// machine's addresses given, behind the serve configuration the setup
    /// wizard leaves (`tailscale serve --bg <port>`).
    #[cfg(test)]
    pub fn tailscale_for_test(
        &self,
        request: &Request,
        config: &Config,
        port: u16,
        root_peer: bool,
        this_machine: &[std::net::IpAddr],
    ) -> Response {
        let status = crate::process::tailscale_serve::tests::wizard_status(port);
        self.tailscale_served_for_test(
            request,
            config,
            port,
            root_peer,
            this_machine,
            Some(&status),
        )
    }
    /// `tailscale` with the text `tailscale serve status --json` printed
    /// (`None`: it could not be read) given as well.
    #[cfg(test)]
    pub fn tailscale_served_for_test(
        &self,
        request: &Request,
        config: &Config,
        port: u16,
        root_peer: bool,
        this_machine: &[std::net::IpAddr],
        serve_status: Option<&str>,
    ) -> Response {
        tailscale_with(
            request,
            config,
            port,
            |_| root_peer,
            |port| crate::process::tailscale_serve::fronts_only_the_hub(serve_status, port),
            |ip| this_machine.contains(&ip),
        )
    }
    /// PIN locks started since the last call, for the security notification.
    pub fn take_lockout_alerts(&self) -> Vec<LockoutAlert> {
        self.state
            .lock()
            .map(|mut s| std::mem::take(&mut s.alerts))
            .unwrap_or_default()
    }
    pub fn logout(&self, request: &Request, config: &Config) -> Response {
        if let Some(value) = request.cookie(PIN_COOKIE)
            && let Some(payload) = verify_signed(&config.auth_cookie_secret, value, "")
            && let Some(nonce) = payload.split('.').nth(1)
            && let Ok(mut s) = self.state.lock()
        {
            s.sessions.remove(nonce);
        }
        // Logging out also ends this browser's standing as one the Hub opened
        // (audit N25).
        if let Some(value) = request.cookie(LOCAL_COOKIE)
            && let Some(payload) =
                verify_signed(&config.auth_cookie_secret, value.trim(), "local-v1:")
            && let Some((_, nonce)) = payload.split_once('.')
            && let Ok(mut s) = self.state.lock()
        {
            s.local_marks.remove(nonce);
        }
        let mut response = Response::json(200, &json!({"ok":true})).no_store();
        response
            .cookies
            .push(cookie(TOKEN_COOKIE, "", false, 0, request));
        response
            .cookies
            .push(cookie(PIN_COOKIE, "", true, 0, request));
        response
            .cookies
            .push(cookie(LOCAL_COOKIE, "", true, 0, request));
        response
    }
    pub fn set_pin(&self, request: &Request, store: &ConfigStore, now: i64) -> Response {
        let result = (|| {
            let mut snapshot = match store.snapshot() {
                Ok(s) => s,
                Err(_) => return Response::error(500, "internal", "configuration unavailable"),
            };
            if self.treated_remote(request, &snapshot.config, now)
                && !self.has_valid_pin(request, &snapshot.config, now)
            {
                return Response::error(
                    403,
                    "forbidden",
                    "set-pin from a remote address requires existing PIN authentication or a local (loopback) session",
                );
            }
            let body = match decode_json::<PinRequest>(request) {
                Ok(v) => v,
                Err(e) => return e,
            };
            if body.clear || body.pin.trim().is_empty() {
                snapshot.config.remote_pin_hash.clear();
                return match store.persist(snapshot.revision, snapshot.config) {
                    Ok(_) => {
                        if let Ok(mut state) = self.state.lock() {
                            state.sessions.clear();
                            state.local_marks.clear();
                        }
                        Response::json(200, &json!({"ok":true,"pin_enabled":false}))
                    }
                    Err(_) => Response::error(500, "internal", "failed to persist config"),
                };
            }
            if !valid_pin_format(&body.pin) {
                return Response::error(400, "bad_pin_format", "pin must be 6 or more digits");
            }
            // golang.org/x/crypto/bcrypt.DefaultCost is 10; crate default is 12.
            let hash = match bcrypt::hash(&body.pin, 10) {
                Ok(v) => v,
                Err(_) => return Response::error(500, "internal", "failed to hash pin"),
            };
            let candidate = match random_hex(32) {
                Ok(v) => v,
                Err(_) => return Response::error(500, "internal", "failed to init secret"),
            };
            snapshot.config.remote_pin_hash = hash;
            if snapshot.config.auth_cookie_secret.is_empty() {
                snapshot.config.auth_cookie_secret = candidate;
            }
            let secret = snapshot.config.auth_cookie_secret.clone();
            let pin_hash = snapshot.config.remote_pin_hash.clone();
            if store.persist(snapshot.revision, snapshot.config).is_err() {
                return Response::error(500, "internal", "failed to persist config");
            }
            // A new PIN ends what the old one let through, the browsers the
            // Hub opened included (audit N25). The browser that set it goes on
            // with the PIN session issued below.
            if let Ok(mut state) = self.state.lock() {
                state.sessions.clear();
                state.local_marks.clear();
            }
            let value = match self.issue(request, &secret, &pin_hash, now) {
                Ok(v) => v,
                Err(e) => return e,
            };
            let mut response = Response::json(200, &json!({"ok":true,"pin_enabled":true}));
            response
                .cookies
                .push(cookie(PIN_COOKIE, &value, true, PIN_TTL, request));
            response
        })();
        result.no_store()
    }
    /// Core UI invalidation must follow a successful disk rotation; the caller
    /// cannot acknowledge revocation before receiving `Ok` from this method.
    pub fn rotate(
        &self,
        request: &Request,
        store: &ConfigStore,
        now: i64,
    ) -> Result<Response, Response> {
        let mut snap = store
            .snapshot()
            .map_err(|_| Response::error(500, "internal", "configuration unavailable"))?;
        if self.treated_remote(request, &snap.config, now)
            && !self.has_valid_pin(request, &snap.config, now)
        {
            return Err(Response::error(403,"forbidden","revoke-all from a remote address requires existing PIN authentication or a local (loopback) session").no_store());
        }
        let token = random_hex(32)
            .map_err(|_| Response::error(500, "internal", "failed to generate token"))?;
        let secret = random_hex(32)
            .map_err(|_| Response::error(500, "internal", "failed to generate secret"))?;
        snap.config.token = token.clone();
        snap.config.auth_cookie_secret = secret;
        store
            .persist(snap.revision, snap.config)
            .map_err(|_| Response::error(500, "internal", "failed to persist config"))?;
        if let Ok(mut s) = self.state.lock() {
            s.sessions.clear();
            s.local_marks.clear();
            s.ui_secret.clear();
            s.ui_marks.clear();
        }
        // The new token is returned in the body only. A fixed
        // `http://127.0.0.1:<port>/?token=...` address was wrong wherever the
        // browser is not on the Hub's machine at that port (it would send the
        // new token to whatever listens there, or leave it in the history); the
        // dashboard keeps the token in its own origin's storage instead
        // (audit C03).
        Ok(Response::json(200, &json!({"token":token})).no_store())
    }
    /// The in-memory key of the UI cookie (followups stage 0). It is never the
    /// `auth_cookie_secret` of `config.yaml`: whoever can read that file could
    /// otherwise sign the dashboard's proof without the Hub.
    fn ui_secret(&self) -> Option<String> {
        let mut s = self.state.lock().ok()?;
        if s.ui_secret.is_empty() {
            s.ui_secret = random_hex(32).ok()?;
        }
        Some(s.ui_secret.clone())
    }
    /// A new signed UI cookie, remembered by its nonce. Only a request that
    /// presents the Hub token itself gets one: a request let in without it
    /// (`allow_loopback_without_token`, `trusted_networks`) is not the
    /// dashboard the person opened with the token, so it gets no proof
    /// (followups stage 0).
    pub fn issue_ui_cookie(&self, request: &Request, config: &Config, now: i64) -> Option<String> {
        if !presents_hub_token(request, config) {
            return None;
        }
        let secret = self.ui_secret()?;
        let expiry = now + 86400;
        let nonce = random_hex(16).ok()?;
        {
            let mut s = self.state.lock().ok()?;
            s.ui_marks.retain(|_, until| *until > now);
            while s.ui_marks.len() >= MAX_UI_MARKS {
                let oldest = s
                    .ui_marks
                    .iter()
                    .min_by_key(|(_, until)| **until)
                    .map(|(nonce, _)| nonce.clone())?;
                s.ui_marks.remove(&oldest);
            }
            s.ui_marks.insert(nonce.clone(), expiry);
        }
        let payload = format!("{expiry}.{nonce}");
        Some(cookie(
            UI_ORIGIN_COOKIE,
            &signed(&secret, &payload, "ui-origin-v1:"),
            false,
            86400,
            request,
        ))
    }
    /// A UI cookie value signed with this Hub's in-memory key for `payload`,
    /// without remembering it (a test of the remembered-nonce check).
    #[cfg(test)]
    pub fn sign_ui_payload_for_test(&self, payload: &str) -> String {
        signed(&self.ui_secret().unwrap(), payload, "ui-origin-v1:")
    }
    /// The signed UI cookie for a request that presents the Hub token and has
    /// none that works. For the calls a dashboard makes after it loaded without
    /// the token in its address (audit C02), and after a Hub restart.
    pub fn renew_ui_cookie(&self, request: &Request, config: &Config, now: i64) -> Option<String> {
        if self.valid_ui_cookie(request, config, now) {
            return None;
        }
        self.issue_ui_cookie(request, config, now)
    }
    /// Whether the request carries a UI cookie this Hub signed and still
    /// remembers handing out.
    pub fn valid_ui_cookie(&self, request: &Request, _config: &Config, now: i64) -> bool {
        let Some(secret) = self.ui_secret() else {
            return false;
        };
        let Some(value) = request.cookie(UI_ORIGIN_COOKIE) else {
            return false;
        };
        let Some(payload) = verify_signed(&secret, value.trim(), "ui-origin-v1:") else {
            return false;
        };
        let Some((expiry, nonce)) = payload.split_once('.') else {
            return false;
        };
        let Ok(expiry) = expiry.parse::<i64>() else {
            return false;
        };
        if nonce.is_empty() || nonce.contains('.') || expiry <= now {
            return false;
        }
        self.state.lock().is_ok_and(|mut s| {
            s.ui_marks.retain(|_, until| *until > now);
            s.ui_marks.get(nonce).is_some_and(|until| *until == expiry)
        })
    }
}
/// The request presents the Hub token itself (in the query or a Bearer
/// header), not a child's token, and was not let in only because of where it
/// came from.
pub fn presents_hub_token(request: &Request, config: &Config) -> bool {
    !presents_child_token(request) && valid_token(&request_token(request), &config.token)
}
pub const TAILSCALE_LOGIN_HEADER: &str = "Tailscale-User-Login";
pub const TAILSCALE_FUNNEL_HEADER: &str = "Tailscale-Funnel-Request";
fn tailscale_with(
    request: &Request,
    config: &Config,
    port: u16,
    root_peer: impl FnOnce(u16) -> bool,
    served: impl FnOnce(u16) -> bool,
    this_machine: impl FnOnce(std::net::IpAddr) -> bool,
) -> Response {
    let refused =
        || Response::error(401, "tailscale_refused", "tailscale sign-in refused").no_store();
    if config.hub.tailscale_logins.is_empty() || config.token.is_empty() {
        return refused();
    }
    if !is_loopback(&request.remote_addr)
        || !uses_https(request)
        || request
            .headers
            .iter()
            .any(|(k, _)| k.trim().eq_ignore_ascii_case(TAILSCALE_FUNNEL_HEADER))
    {
        return refused();
    }
    // Only the dashboard's own fetch asks: same-origin Fetch Metadata and an
    // allowed Origin, which a browser sets and a page on another origin cannot.
    // A program that merely forwards the headers has to forge both.
    if !dashboard_fetch(request, i64::from(port), &config.hub.allowed_hosts) {
        return refused();
    }
    let logins: Vec<&str> = request
        .headers
        .iter()
        .filter(|(k, _)| k.trim().eq_ignore_ascii_case(TAILSCALE_LOGIN_HEADER))
        .map(|(_, v)| v.trim())
        .collect();
    let [login] = logins.as_slice() else {
        return refused();
    };
    if login.is_empty()
        || !config
            .hub
            .tailscale_logins
            .iter()
            .any(|allowed| allowed.trim().eq_ignore_ascii_case(login))
    {
        return refused();
    }
    let Ok(peer) = request.remote_addr.trim().parse::<std::net::SocketAddr>() else {
        return refused();
    };
    if !root_peer(peer.port()) {
        return refused();
    }
    // Root opened the connection, but only tailscaled's HTTP(S) proxy writes
    // the headers read here; a TCP forward or Funnel to the Hub's port, or
    // another app on its origin, and they are not Tailscale's.
    if !served(port) {
        return refused();
    }
    // The browser must be on another device. `tailscale serve` puts the
    // client's tailnet address in `X-Forwarded-For`. This machine's own
    // address there means the connection went out and came back through the
    // proxy: another OS user here can do that, and Tailscale names the
    // machine's owner for it. An address that is missing or unreadable cannot
    // be told apart, so it is refused as well.
    if remote_forwarded_client(request, this_machine).is_none() {
        return refused();
    }
    Response::json(200, &json!({"token": config.token})).no_store()
}
fn locked(retry: i64) -> Response {
    let mut response = Response::error(429, "locked_out", "too many attempts");
    response
        .headers
        .insert("Retry-After".into(), retry.to_string());
    response
}
