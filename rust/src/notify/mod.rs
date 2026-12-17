//! Outbound notifications, retained by the Hub effect owner. Request waiters
//! never own delivery; an aborted delivery releases its deduplication claim.
use crate::{
    config::{NotifyBackendConfig, NotifyConfig, RuntimePaths},
    hub::task_owner::HubTaskHandle,
    proto::{core::SessionError, time::Timestamp},
    storage::mask_secrets,
};
use regex::Regex;
use std::{
    collections::BTreeMap,
    sync::{Arc, LazyLock, Mutex},
    time::Duration,
};

/// Forms hidden on top of `mask_secrets` in a body that leaves the machine
/// (audit K16). The shared table lists fixed prefixes only, and other callers
/// compare its output with its input to refuse or keep a value, so it is not
/// widened there. Here hiding too much only makes a notification harder to
/// read, while a missed form reaches the notification service and anyone who
/// reads the topic. Group 1, when present, is kept and the rest becomes `***`.
static OUTBOUND_SECRETS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        // A private key whose END line is missing (cut off, or still being
        // written): `mask_secrets` only hides a complete block, so everything
        // after the BEGIN line goes.
        r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*",
        // A quoted value may hold spaces (`DB_PASS="my secret pass"`,
        // `--password "foo bar"`). These run before the unquoted forms below,
        // which would stop at the first space. Group 1 ends with the opening
        // quote and group 2 is the closing quote.
        r#"(?i)([A-Za-z0-9_\-]*(?:token|secret|passw(?:or)?d|passphrase|(?:^|[_\-])pass|[A-Za-z0-9_\-]+pwd|credentials?|key|auth|signature|sig)(?:[_\-][A-Za-z0-9_\-]*)?["']?[\t ]*[:=][\t ]*(?:\r?\n[\t ]*)?")[^"\r\n]+(")"#,
        r#"(?i)([A-Za-z0-9_\-]*(?:token|secret|passw(?:or)?d|passphrase|(?:^|[_\-])pass|[A-Za-z0-9_\-]+pwd|credentials?|key|auth|signature|sig)(?:[_\-][A-Za-z0-9_\-]*)?["']?[\t ]*[:=][\t ]*(?:\r?\n[\t ]*)?')[^'\r\n]+(')"#,
        r#"(?i)((?:^|[\t\r\n "'=])--?[A-Za-z0-9_\-]*(?:token|secret|passw(?:or)?d|passphrase|(?:^|[_\-])pass|pwd|credentials?|cookie|key|auth|signature|sig)(?:[\t ]+|[\t ]*\r?\n[\t ]*)")[^"\r\n]+(")"#,
        r#"(?i)((?:^|[\t\r\n "'=])--?[A-Za-z0-9_\-]*(?:token|secret|passw(?:or)?d|passphrase|(?:^|[_\-])pass|pwd|credentials?|cookie|key|auth|signature|sig)(?:[\t ]+|[\t ]*\r?\n[\t ]*)')[^'\r\n]+(')"#,
        // Fixed prefixes that `mask_secrets` does not list.
        r"npm_[A-Za-z0-9]{20,}",
        r"pypi-[A-Za-z0-9_\-]{20,}",
        r"ya29\.[A-Za-z0-9_\-]{20,}",
        r"SG\.[A-Za-z0-9_\-]{16,}\.[A-Za-z0-9_\-]{16,}",
        r"(?:sk|rk|pk)_(?:live|test)_[A-Za-z0-9]{10,}",
        r"whsec_[A-Za-z0-9]{20,}",
        r"(?:xox[a-z]|xapp)-[A-Za-z0-9\-]{10,}",
        r"(?:dop|doo|dor)_v1_[A-Za-z0-9]{20,}",
        // JSON Web Token: base64url of a JSON header, then the payload.
        r"eyJ[A-Za-z0-9_\-]{5,}\.[A-Za-z0-9_\-]{5,}(?:\.[A-Za-z0-9_\-]*)?",
        // Incoming webhook URLs carry their credential in the path.
        r"(?i)(hooks\.slack\.com/(?:services|workflows|triggers)/)[A-Za-z0-9_\-/]+",
        r"(?i)(discord(?:app)?\.com/api/webhooks/)[A-Za-z0-9_\-/]+",
        // An Authorization header, whatever its scheme (Basic, token, ...).
        r#"(?i)((?:proxy-)?authorization["']?[\t ]*[:=][\t ]*(?:\r?\n[\t ]*)?["']?)(?:[A-Za-z][A-Za-z0-9_\-]*[\t ]+)?[^\t\n\f\r "',;]+"#,
        // URL userinfo credentials (`https://user:pass@host`, `postgres://u:p@host`).
        // Group 1 is the scheme prefix, group 2 is the `@` delimiter kept intact.
        // The userinfo may itself hold `@` (`https://user@corp:pw@host`), so it
        // runs up to the last `@` before the path.
        r#"([a-zA-Z][a-zA-Z0-9+.\-]*://)[^\t\n\f\r "'/]+(@)"#,
        // Cookie / Set-Cookie headers often hold multiple `;`-separated values.
        r#"(?i)((?:set-)?cookie["']?[\t ]*[:=][\t ]*(?:\r?\n[\t ]*)?["']?)[^\r\n"']+"#,
        // `NAME=value` / `name: value` / `"name":"value"` where the name ends
        // in a secret word (GH_TOKEN, x-api-key, client_secret, DB_PASS, DB_PWD).
        // A value starting with `:` or `=` is a path (`a::b`) or `==`.
        // The secret word may be followed by more name (`DB_PASS_PROD`, `API_KEY_ID`).
        r#"(?i)([A-Za-z0-9_\-]*(?:token|secret|passw(?:or)?d|passphrase|(?:^|[_\-])pass|[A-Za-z0-9_\-]+pwd|credentials?|key|auth|signature|sig)(?:[_\-][A-Za-z0-9_\-]*)?["']?[\t ]*[:=][\t ]*(?:\r?\n[\t ]*)?["']?)[^\t\n\f\r "',;&:=][^\t\n\f\r "',;&]*"#,
        // `--token value` / `--password value`. A value that looks like a
        // path, a variable, a redirection, or the next option is kept.
        r#"(?i)((?:^|[\t\r\n "'=])--?[A-Za-z0-9_\-]*(?:token|secret|passw(?:or)?d|passphrase|(?:^|[_\-])pass|pwd|credentials?|cookie|key|auth|signature|sig)(?:[\t ]+|[\t ]*\r?\n[\t ]*)["']?)[^\t\n\f\r "',;&|<>\-/~.$][^\t\n\f\r "',;&|<>]*"#,
        // `-u user:password` / `-uuser:password` / `--user=user:password` (curl and similar).
        r#"((?:^|[\t\r\n ])(?:-u[\t ]*|--user(?:[\t ]+|=))["']?[^\t\n\f\r "':]+:)[^\t\n\f\r "']+"#,
    ]
    .iter()
    .map(|p| Regex::new(p).expect("fixed outbound secret regex"))
    .collect()
});
/// A long unbroken run of letters and digits, hidden by `looks_random`.
static LONG_RUN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[A-Za-z0-9]{24,}").expect("fixed long run regex"));
/// A key with no known prefix: mixed case with digits, or 32+ hex digits.
/// Words, snake_case names, paths, and short commit ids are not such runs.
fn looks_random(run: &str) -> bool {
    let any = |test: fn(&u8) -> bool| run.as_bytes().iter().any(test);
    let digit = any(u8::is_ascii_digit);
    let upper = any(u8::is_ascii_uppercase);
    let lower = any(u8::is_ascii_lowercase);
    let hex = run.bytes().all(|byte| byte.is_ascii_hexdigit());
    digit && ((upper && lower) || (hex && run.len() >= 32 && (upper || lower)))
}
/// Bare `PWD=value` (masked only when `value` is not a filesystem path) and
/// inline `-p<password>` (masked only when not purely numeric like a port).
static BARE_PWD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)((?:^|[\t "',;{])pwd["']?[\t ]*[:=][\t ]*(?:\r?\n[\t ]*)?["']?)([^\t\n\f\r "',;&:=][^\t\n\f\r "',;&]*)"#)
        .expect("fixed bare pwd regex")
});
/// `-p"password"` / `-p'password'` (no space before the quote).
static INLINE_DASH_P_QUOTED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"((?:^|[\t\r\n ])-p)(?:"([^"\r\n]+)"|'([^'\r\n]+)')"#)
        .expect("fixed quoted inline -p regex")
});
static INLINE_DASH_P: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"((?:^|[\t\r\n "'\[,])-p)([^\t\n\f\r "',;&|<>\-/~.$][^\t\n\f\r "',;&|<>]{2,})"#)
        .expect("fixed inline -p regex")
});

/// `-p <password>` with a space. `-p` also means a port or "parents"
/// (`mkdir -p dir`), so the value is hidden only when the same line runs a
/// command that takes its password this way, or names a user with `-u`.
static SPACED_DASH_P: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"((?:^|[\t\r\n ])-p[\t ]+)(?:"([^"\r\n]+)"|'([^'\r\n]+)'|([^\t\n\f\r "'|;&<>\-][^\t\n\f\r "'|;&<>]*))"#)
        .expect("fixed spaced -p regex")
});
fn line_takes_dash_p_password(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    ["sshpass", "mysql", "mariadb", "mongo", "redis-cli", "pg_"]
        .iter()
        .any(|command| lower.contains(command))
}
fn line_names_user(line: &str) -> bool {
    line.split([' ', '\t'])
        .any(|word| matches!(word, "-u" | "--user"))
}
/// The line context is worked out once per line, not once per match, so a
/// line with very many `-p` stays linear.
fn mask_spaced_dash_p(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    // (start of the line, end of the line, takes a -p password, names a user)
    let mut line: Option<(usize, usize, bool, bool)> = None;
    for captures in SPACED_DASH_P.captures_iter(text) {
        let whole = captures.get(0).expect("matched regex has capture zero");
        let start = whole.start();
        let (by_command, names_user) = match line {
            Some((from, to, by_command, names_user)) if start >= from && start <= to => {
                (by_command, names_user)
            }
            _ => {
                let from = text[..start].rfind('\n').map_or(0, |at| at + 1);
                let to = text[start..].find('\n').map_or(text.len(), |at| start + at);
                let flags = (
                    line_takes_dash_p_password(&text[from..to]),
                    line_names_user(&text[from..to]),
                );
                line = Some((from, to, flags.0, flags.1));
                flags
            }
        };
        let quote = if captures.get(2).is_some() {
            "\""
        } else if captures.get(3).is_some() {
            "'"
        } else {
            ""
        };
        let value = (2..=4)
            .find_map(|group| captures.get(group))
            .expect("one value group matches")
            .as_str();
        let hide = !value.bytes().all(|b| b.is_ascii_digit())
            && (by_command || (names_user && !looks_like_fs_path(value)));
        if hide {
            out.push_str(&text[last..start]);
            out.push_str(&format!("{}{quote}***{quote}", &captures[1]));
            last = whole.end();
        }
    }
    out.push_str(&text[last..]);
    out
}

fn looks_like_fs_path(value: &str) -> bool {
    value.starts_with('/')
        || value.starts_with('~')
        || value.starts_with("./")
        || value.starts_with("../")
        || (value.len() >= 3
            && value.as_bytes()[0].is_ascii_alphabetic()
            && value.as_bytes()[1] == b':'
            && matches!(value.as_bytes()[2], b'/' | b'\\'))
}

/// Mask text before it leaves the machine: an ntfy server or webhook, the MCP
/// board, or a Web Push message. Use it for every title and body sent out.
pub fn mask_outbound(value: &str) -> String {
    let mut out = mask_secrets(value);
    for regex in OUTBOUND_SECRETS.iter() {
        out = regex
            .replace_all(&out, |captures: &regex::Captures<'_>| {
                let complete = captures.get(0).expect("matched regex has capture zero");
                let suffix = captures.get(2).map_or("", |m| {
                    &complete.as_str()[m.start() - complete.start()..m.end() - complete.start()]
                });
                match captures.get(1) {
                    Some(prefix) => format!(
                        "{}***{suffix}",
                        &complete.as_str()[..prefix.end() - complete.start()]
                    ),
                    None => format!("***{suffix}"),
                }
            })
            .into_owned();
    }
    out = BARE_PWD
        .replace_all(&out, |captures: &regex::Captures<'_>| {
            let val = &captures[2];
            if looks_like_fs_path(val) {
                captures[0].to_owned()
            } else {
                format!("{}***", &captures[1])
            }
        })
        .into_owned();
    out = mask_spaced_dash_p(&out);
    out = INLINE_DASH_P_QUOTED
        .replace_all(&out, |captures: &regex::Captures<'_>| {
            let (value, quote) = match captures.get(2) {
                Some(value) => (value.as_str(), '"'),
                None => (&captures[3], '\''),
            };
            if value.bytes().all(|b| b.is_ascii_digit()) {
                captures[0].to_owned()
            } else {
                format!("{}{quote}***{quote}", &captures[1])
            }
        })
        .into_owned();
    out = INLINE_DASH_P
        .replace_all(&out, |captures: &regex::Captures<'_>| {
            let val = &captures[2];
            if val.bytes().all(|b| b.is_ascii_digit()) {
                captures[0].to_owned()
            } else {
                format!("{}***", &captures[1])
            }
        })
        .into_owned();
    LONG_RUN
        .replace_all(&out, |captures: &regex::Captures<'_>| {
            let run = &captures[0];
            if looks_random(run) {
                "***".to_owned()
            } else {
                run.to_owned()
            }
        })
        .into_owned()
}

#[derive(Clone, Default)]
pub struct ApprovalPayload {
    pub id: String,
    pub session_id: i64,
    pub title: String,
    pub body: String,
    pub risk: String,
    pub approve_url: String,
    pub reject_url: String,
    pub open_url: String,
}
#[derive(Clone, Default)]
pub struct DonePayload {
    pub id: String,
    pub session_id: i64,
    pub title: String,
    pub summary: String,
    pub kind: String,
}
#[derive(Default)]
struct State {
    sent: BTreeMap<String, Timestamp>,
    pending: std::collections::BTreeSet<String>,
}
pub type Warning = dyn Fn(&str, &'static str) + Send + Sync;
#[derive(Clone, Copy, PartialEq, Eq)]
enum DeliveryPolicy {
    Production,
    TrialDenied,
}
pub struct Manager {
    config: Mutex<NotifyConfig>,
    // Runtime isolation is fixed at construction, never configurable in Settings.
    delivery: DeliveryPolicy,
    state: Mutex<State>,
    client: reqwest::Client,
    tasks: HubTaskHandle,
    warning: Arc<Warning>,
}
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|error| error.into_inner())
}
struct Claim {
    owner: Arc<Manager>,
    id: String,
}
impl Drop for Claim {
    fn drop(&mut self) {
        lock(&self.owner.state).pending.remove(&self.id);
    }
}
impl Manager {
    /// Construct an ordinary delivery manager. Runtime owners must use
    /// `new_for_runtime` so trial isolation cannot be lost at composition.
    pub fn new(
        config: NotifyConfig,
        tasks: HubTaskHandle,
        warning: Arc<Warning>,
    ) -> Result<Arc<Self>, reqwest::Error> {
        Self::with_delivery_policy(config, tasks, warning, DeliveryPolicy::Production)
    }
    /// Capture the runtime's delivery policy once. Notification configuration
    /// updates and per-request test backends cannot authorize trial delivery.
    pub fn new_for_runtime(
        config: NotifyConfig,
        tasks: HubTaskHandle,
        warning: Arc<Warning>,
        paths: &RuntimePaths,
    ) -> Result<Arc<Self>, reqwest::Error> {
        let delivery = if paths.is_trial() {
            DeliveryPolicy::TrialDenied
        } else {
            DeliveryPolicy::Production
        };
        Self::with_delivery_policy(config, tasks, warning, delivery)
    }
    fn with_delivery_policy(
        config: NotifyConfig,
        tasks: HubTaskHandle,
        warning: Arc<Warning>,
        delivery: DeliveryPolicy,
    ) -> Result<Arc<Self>, reqwest::Error> {
        Ok(Arc::new(Self {
            config: Mutex::new(config),
            delivery,
            state: Mutex::default(),
            // A redirect would hand the notification, and an ntfy message's
            // one-tap approval links, to a host the user never configured (U32).
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
            tasks,
            warning,
        }))
    }
    pub fn update_config(&self, config: NotifyConfig) {
        *lock(&self.config) = config;
    }
    pub fn send_approval(self: &Arc<Self>, payload: ApprovalPayload) -> Result<bool, SessionError> {
        let config = lock(&self.config).clone();
        if !event(&config, "approval") {
            return Ok(false);
        }
        let body = if config.include_body {
            truncate(&mask_outbound(&payload.body), 200)
        } else {
            format!("session #{}: 承認要求", payload.session_id)
        };
        self.enqueue(
            config,
            payload.id.clone(),
            "approval",
            payload.session_id,
            mask_outbound(&payload.title),
            body,
            Some(payload),
            None,
        )
    }
    pub fn send_done(self: &Arc<Self>, payload: DonePayload) -> Result<bool, SessionError> {
        let config = lock(&self.config).clone();
        if !event(&config, "done") {
            return Ok(false);
        }
        let label = kind_label(&payload.kind);
        let title = format!("[{label}] {}", mask_outbound(&payload.title));
        let body = if config.include_body {
            truncate(&mask_outbound(&payload.summary), 200)
        } else {
            format!("session #{}: {label}", payload.session_id)
        };
        self.enqueue(
            config,
            payload.id,
            "done",
            payload.session_id,
            title,
            body,
            None,
            Some(payload.kind),
        )
    }
    pub fn send_security(
        self: &Arc<Self>,
        title: String,
        body: String,
    ) -> Result<bool, SessionError> {
        let config = lock(&self.config).clone();
        let id = format!("security-{title}-{body}");
        self.enqueue(
            config,
            id,
            "security",
            0,
            title,
            truncate(&body, 200),
            None,
            None,
        )
    }
    #[allow(clippy::too_many_arguments)]
    fn enqueue(
        self: &Arc<Self>,
        config: NotifyConfig,
        id: String,
        prefix: &str,
        session: i64,
        title: String,
        body: String,
        approval: Option<ApprovalPayload>,
        kind: Option<String>,
    ) -> Result<bool, SessionError> {
        // Deny before deduplication state changes or Hub effect admission, even
        // for security events (which deliberately bypass the event filter).
        if self.delivery == DeliveryPolicy::TrialDenied {
            return Ok(false);
        }
        let backends = config.backends.unwrap_or_default();
        if backends.is_empty() {
            return Ok(false);
        }
        let now = Timestamp::now();
        let id = if prefix == "security" {
            id
        } else if id.trim().is_empty() {
            format!(
                "{prefix}-{session}-{}",
                super::hub::http::random_hex(12).map_err(|_| SessionError::Transport(
                    "notification identifier unavailable".into()
                ))?
            )
        } else {
            id.trim().to_owned()
        };
        {
            let mut state = lock(&self.state);
            state.sent.retain(|_, at| {
                now.duration_since(*at)
                    .map_or(true, |age| age <= Duration::from_secs(3600))
            });
            if state.sent.contains_key(&id) || !state.pending.insert(id.clone()) {
                return Ok(false);
            }
        }
        let claim = Claim {
            owner: self.clone(),
            id,
        };
        let permit = self.tasks.effect_permit()?;
        let cancellation = permit.cancellation();
        let _receipt = permit.start(async move {
            let mut sends = futures_util::stream::FuturesUnordered::new();
            for backend in backends { sends.push(claim.owner.send(backend, title.clone(), body.clone(), approval.clone(), kind.clone())); }
            use futures_util::StreamExt;
            let mut successful = false;
            loop {
                tokio::select! {
                    _ = cancellation.token().cancelled() => break,
                    next = sends.next() => match next { Some(ok) => successful |= ok, None => break },
                }
            }
            if successful { lock(&claim.owner.state).sent.insert(claim.id.clone(), Timestamp::now()); }
            drop(sends);
            drop(claim);
        });
        Ok(true)
    }
    async fn send(
        &self,
        backend: NotifyBackendConfig,
        title: String,
        body: String,
        approval: Option<ApprovalPayload>,
        kind: Option<String>,
    ) -> bool {
        // The Settings test-send path bypasses enqueue. Guard the common native
        // transport before building a request, including loopback destinations.
        if self.delivery == DeliveryPolicy::TrialDenied {
            return false;
        }
        let request = match backend.r#type.trim().to_ascii_lowercase().as_str() {
            "webhook" => {
                let mut json = serde_json::json!({"title":title,"body":body});
                if let Some(kind) = &kind {
                    json["kind"] = kind.clone().into();
                }
                self.client.post(&backend.url).json(&json)
            }
            "ntfy" => {
                let url = format!(
                    "{}/{}",
                    backend.url.trim_end_matches('/'),
                    backend.topic.trim()
                );
                let (priority, tags) = match kind
                    .as_deref()
                    .map(|value| value.trim().to_ascii_lowercase())
                    .as_deref()
                {
                    Some("success") => ("default", "white_check_mark"),
                    Some("failure") => ("high", "x"),
                    Some("aborted") => ("default", "pause_button"),
                    Some("needs_action") => ("high", "warning"),
                    Some(_) => ("default", "white_check_mark"),
                    None => ("high", "bell"),
                };
                let mut request = self
                    .client
                    .post(url)
                    .header("Title", title)
                    .header("Priority", priority)
                    .header("Tags", tags)
                    .header("Content-Type", "text/plain; charset=utf-8")
                    .body(body);
                if let Some(payload) = approval {
                    let secure = reqwest::Url::parse(backend.url.trim())
                        .is_ok_and(|url| url.scheme() == "https");
                    let actions = approval_actions(&payload, secure);
                    if !actions.is_empty() {
                        request = request.header("Actions", actions);
                    }
                }
                request
            }
            _ => {
                (self.warning)(&backend.r#type, "unsupported notification backend");
                return false;
            }
        };
        match request.send().await {
            Ok(response) if response.status().is_success() => true,
            Ok(_) => {
                (self.warning)(&backend.r#type, "notification HTTP status failed");
                false
            }
            Err(_) => {
                (self.warning)(&backend.r#type, "notification request failed");
                false
            }
        }
    }
    pub async fn send_test(
        &self,
        backend: NotifyBackendConfig,
        title: String,
        body: String,
    ) -> bool {
        self.send(backend, title, body, None, None).await
    }
}
fn event(config: &NotifyConfig, target: &str) -> bool {
    config
        .events
        .as_deref()
        .unwrap_or_default()
        .iter()
        .any(|event| event.trim().eq_ignore_ascii_case(target))
}
pub fn kind_label(kind: &str) -> &'static str {
    match kind.trim().to_ascii_lowercase().as_str() {
        "success" => "成功",
        "failure" => "失敗",
        "aborted" => "中断",
        "needs_action" => "要判断",
        _ => "完了",
    }
}
fn truncate(value: &str, max: usize) -> String {
    if value.len() <= max {
        return value.to_owned();
    }
    let mut cut = max;
    while !value.is_char_boundary(cut) {
        cut -= 1;
    }
    value[..cut].trim().to_owned()
}
fn safe_action(value: &str) -> bool {
    let value = value.trim();
    let userinfo = value
        .split_once("://")
        .map(|(_, rest)| {
            rest.split(['/', '?', '#'])
                .next()
                .unwrap_or_default()
                .contains('@')
        })
        .unwrap_or(false);
    !userinfo
        && reqwest::Url::parse(value).is_ok_and(|url| {
            matches!(url.scheme(), "http" | "https")
                && url.host_str().is_some()
                && url.username().is_empty()
                && url.password().is_none()
                && url.fragment().is_none_or(str::is_empty)
        })
}
/// The Approve and Reject buttons carry one-tap links that answer without the
/// Hub token or PIN for 120 seconds. They go only to an https ntfy server:
/// over plain http anyone on the path could read or swap them (U32). The Open
/// button stays, since it only opens the dashboard.
pub fn approval_actions(payload: &ApprovalPayload, secure_backend: bool) -> String {
    let mut actions = Vec::new();
    if secure_backend
        && safe_action(&payload.approve_url)
        && !payload.risk.trim().eq_ignore_ascii_case("high")
    {
        actions.push(format!(
            "http, Approve, {}, method=POST",
            payload.approve_url
        ));
    }
    if secure_backend && safe_action(&payload.reject_url) {
        actions.push(format!("http, Reject, {}, method=POST", payload.reject_url));
    }
    if safe_action(&payload.open_url) {
        actions.push(format!("view, Open, {}", payload.open_url));
    }
    actions.join("; ")
}
pub fn random_topic() -> std::io::Result<String> {
    super::hub::http::random_hex(12)
        .map(|value| format!("anyaicli-{value}"))
        .map_err(|_| std::io::Error::other("notification topic randomness unavailable"))
}
pub fn validate_backend(backend: &NotifyBackendConfig) -> Result<(), &'static str> {
    if !matches!(backend.r#type.trim(), "ntfy" | "webhook") {
        return Err("backend type must be ntfy or webhook");
    }
    if backend.url.trim().is_empty() {
        return Err("backend URL is required");
    }
    let url = reqwest::Url::parse(backend.url.trim()).map_err(|_| "backend URL is invalid")?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("backend URL scheme must be http or https");
    }
    if url.host_str().is_none() {
        return Err("backend URL must have a host");
    }
    if backend.r#type.trim() == "ntfy" && backend.topic.trim().is_empty() {
        return Err("ntfy backend requires a non-empty topic");
    }
    Ok(())
}
impl crate::proto::wire::GoWire for NotifyConfig {
    const GO_TYPE: &'static str = "NotifyConfig";
    const SCHEMAS: &'static [crate::proto::wire::Schema] = &[
        crate::proto::wire::Schema {
            name: "NotifyConfig",
            fields: &[
                crate::proto::wire::Field {
                    name: "backends",
                    kind: "[]NotifyBackendConfig",
                },
                crate::proto::wire::Field {
                    name: "events",
                    kind: "[]string",
                },
                crate::proto::wire::Field {
                    name: "include_body",
                    kind: "bool",
                },
            ],
        },
        crate::proto::wire::Schema {
            name: "NotifyBackendConfig",
            fields: &[
                crate::proto::wire::Field {
                    name: "type",
                    kind: "string",
                },
                crate::proto::wire::Field {
                    name: "url",
                    kind: "string",
                },
                crate::proto::wire::Field {
                    name: "topic",
                    kind: "string",
                },
            ],
        },
    ];
}
#[cfg(test)]
mod tests;
