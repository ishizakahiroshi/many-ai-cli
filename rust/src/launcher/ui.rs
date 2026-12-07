//! Authenticated six-route selection UI using the frozen embedded HTML.
//! `POST /api/open` hands out the address of a running connection only when it
//! is opened, after checking that this OS user still holds its port (K18).
use super::{
    ConnectionManager, LauncherError, Profile,
    profile::SCHEMAS,
    ui_deadlines::{DeadlineIo, Deadlines, HeaderTimer, READ_TIMEOUT},
};
use crate::{
    hub::http::{Request, Response},
    process::Cancellation,
    proto::wire::{GoWire, Schema},
};
use serde::Deserialize;
use serde_json::json;
use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicU16, Ordering},
    },
};
use subtle::ConstantTimeEq;

#[derive(Default, Deserialize)]
#[serde(default)]
struct ProfilesRequest {
    profiles: Option<Vec<Profile>>,
}
impl GoWire for ProfilesRequest {
    const GO_TYPE: &'static str = "LauncherProfilesRequest";
    const SCHEMAS: &'static [Schema] = SCHEMAS;
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct ConnectRequest {
    name: String,
}
impl GoWire for ConnectRequest {
    const GO_TYPE: &'static str = "LauncherConnectRequest";
    const SCHEMAS: &'static [Schema] = SCHEMAS;
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct DisconnectRequest {
    name: String,
    mode: String,
}
impl GoWire for DisconnectRequest {
    const GO_TYPE: &'static str = "LauncherDisconnectRequest";
    const SCHEMAS: &'static [Schema] = SCHEMAS;
}
pub struct UiServer {
    pub manager: Arc<ConnectionManager>,
    token: String,
    port: AtomicU16,
    /// Audit N23: the page's address, token included, is on the browser's
    /// command line, which other users of the machine can read. Only
    /// connections this OS user opened are served, so the token is of no use
    /// to them.
    own_peer: super::handoff::PeerCheck,
}
impl UiServer {
    pub fn new(manager: Arc<ConnectionManager>) -> io::Result<Arc<Self>> {
        let token = crate::process::random_token()?[..32].to_owned();
        Ok(Arc::new(Self {
            manager,
            token,
            port: AtomicU16::new(0),
            own_peer: super::handoff::own_peer,
        }))
    }
    pub fn from_token(
        manager: Arc<ConnectionManager>,
        token: String,
        port: u16,
    ) -> io::Result<Arc<Self>> {
        if token.is_empty() {
            return Err(io::Error::other("UI token cannot be empty"));
        }
        Ok(Arc::new(Self {
            manager,
            token,
            port: AtomicU16::new(port),
            own_peer: super::handoff::own_peer,
        }))
    }
    pub fn page_url(&self) -> String {
        format!(
            "http://127.0.0.1:{}/?token={}",
            self.port.load(Ordering::Acquire),
            super::query_escape(&self.token)
        )
    }
    fn valid_token(&self, request: &Request) -> bool {
        let query = request.query("token");
        let header = request.header("Authorization").trim();
        let token = if !query.is_empty() {
            query.as_str()
        } else {
            header.strip_prefix("Bearer ").unwrap_or_default().trim()
        };
        !token.is_empty() && bool::from(token.as_bytes().ct_eq(self.token.as_bytes()))
    }
    pub fn preflight(&self, request: &Request) -> Result<(), Response> {
        if request.path == "/" {
            if !matches!(request.method.as_str(), "GET" | "HEAD") {
                return Err(text_error(405, "method not allowed"));
            }
            return if self.valid_token(request) {
                Ok(())
            } else {
                Err(text_error(401, "unauthorized"))
            };
        }
        if !matches!(
            request.path.as_str(),
            "/api/profiles"
                | "/api/connect"
                | "/api/connect/status"
                | "/api/disconnect"
                | "/api/open"
        ) {
            return Err(text_error(404, "404 page not found"));
        }
        if !self.valid_token(request) {
            return Err(ui_error(401, "unauthorized"));
        }
        if !matches!(request.method.as_str(), "GET" | "HEAD" | "OPTIONS") {
            if !allowed_ui_host(&request.host, self.port.load(Ordering::Acquire)) {
                return Err(ui_error(403, "host not allowed"));
            }
            let origin = request.header("Origin").trim();
            if !origin.is_empty() && !allowed_ui_origin(origin, self.port.load(Ordering::Acquire)) {
                return Err(ui_error(403, "origin not allowed"));
            }
        }
        Ok(())
    }
    pub async fn handle(self: &Arc<Self>, request: &Request, cancel: &Cancellation) -> Response {
        if let Err(response) = self.preflight(request) {
            return response;
        }
        let result: Result<Response, LauncherError> = async {
            match (request.path.as_str(), request.method.as_str()) {
                ("/", "GET" | "HEAD") => Ok(index_response(request)),
                ("/api/profiles", "GET") => {
                    Ok(Response::json(200, &self.manager.profiles().await?))
                }
                ("/api/profiles", "POST") => {
                    let profiles: ProfilesRequest = decode(request, 512 * 1024)?;
                    self.manager.replace_profiles(profiles.profiles).await?;
                    Ok(Response::json(200, &json!({"ok":true})))
                }
                ("/api/connect", "POST") => {
                    let request: ConnectRequest = decode(request, 4 * 1024)?;
                    self.manager.connect(&request.name).await?;
                    Ok(Response::json(
                        200,
                        &json!({"ok":true,"status":"connecting"}),
                    ))
                }
                ("/api/connect/status", "GET") => {
                    Ok(Response::json(200, &self.manager.status().await))
                }
                ("/api/open", "POST") => {
                    let request: ConnectRequest = decode(request, 4 * 1024)?;
                    let url = self.manager.open_url(&request.name).await?;
                    Ok(Response::json(200, &json!({"ok":true,"url":url})).no_store())
                }
                ("/api/disconnect", "POST") => {
                    let request: DisconnectRequest = decode(request, 4 * 1024)?;
                    let warning = self
                        .manager
                        .disconnect(&request.name, &request.mode, cancel, "launcher")
                        .await?;
                    let mut response = json!({"ok":true});
                    if let Some(warning) = warning {
                        response["warning"] = warning.into();
                    }
                    Ok(Response::json(200, &response))
                }
                _ => Ok(ui_error(405, "method not allowed")),
            }
        }
        .await;
        result.unwrap_or_else(|error| ui_error(error.status, &error.detail))
    }
    pub async fn serve(self: &Arc<Self>, cancel: Cancellation) -> io::Result<UiServerHandle> {
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
        self.port
            .store(listener.local_addr()?.port(), Ordering::Release);
        let server = self.clone();
        let url = self.page_url();
        let stop = cancel.clone();
        let task = tokio::spawn(async move {
            let mut connections = tokio::task::JoinSet::new();
            loop {
                tokio::select! {
                    _=stop.cancelled()=>break,
                    Some(_)=connections.join_next(),if !connections.is_empty()=>{},
                    accepted = listener.accept() => {
                        let (stream, peer) = accepted?;
                        if !(server.own_peer)(peer, server.port.load(Ordering::Acquire)) {
                            connections.spawn(async move {
                                super::handoff::refuse(stream).await;
                                Ok(())
                            });
                            continue;
                        }
                        connections.spawn(serve_connection(stream, server.clone()));
                    }
                }
            }
            connections.abort_all();
            while connections.join_next().await.is_some() {}
            server.manager.close_all().await;
            Ok(())
        });
        Ok(UiServerHandle {
            url,
            cancel,
            task: Some(task),
        })
    }
}
async fn serve_connection<T>(stream: T, server: Arc<UiServer>) -> Result<(), hyper::Error>
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let deadlines = Deadlines::new();
    let router = axum::Router::new()
        .fallback(axum::routing::any(transport_handle))
        .layer(axum::Extension(deadlines.clone()))
        .with_state(server);
    let service = hyper_util::service::TowerToHyperService::new(router);
    let mut builder = hyper::server::conn::http1::Builder::new();
    builder
        .timer(HeaderTimer(deadlines.clone()))
        .header_read_timeout(READ_TIMEOUT);
    builder
        .serve_connection(
            hyper_util::rt::TokioIo::new(DeadlineIo::new(stream, deadlines)),
            service,
        )
        .await
}

pub struct UiServerHandle {
    pub url: String,
    cancel: Cancellation,
    task: Option<tokio::task::JoinHandle<io::Result<()>>>,
}
impl UiServerHandle {
    pub fn cancel(&self) {
        self.cancel.cancel();
    }
    pub async fn wait(&mut self) -> io::Result<()> {
        if let Some(task) = self.task.as_mut() {
            let result = task.await.map_err(io::Error::other);
            self.task = None;
            result?
        } else {
            Ok(())
        }
    }
}
impl Drop for UiServerHandle {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}
fn decode<T: GoWire>(request: &Request, cap: usize) -> Result<T, LauncherError> {
    crate::proto::decode_http_json(&request.body[..request.body.len().min(cap)])
        .map_err(|_| LauncherError::new(400, "bad_request", "invalid json"))
}
fn ui_error(status: u16, detail: &str) -> Response {
    Response::json(status, &json!({"ok":false,"error":detail}))
}
fn text_error(status: u16, detail: &str) -> Response {
    Response::bytes(
        status,
        "text/plain; charset=utf-8",
        format!("{detail}\n").into_bytes(),
    )
}
pub fn allowed_ui_host(hostport: &str, port: u16) -> bool {
    let hostport = hostport.trim();
    if hostport.is_empty() {
        return false;
    }
    let (host, raw_port) = if let Some(rest) = hostport.strip_prefix('[') {
        if let Some((host, tail)) = rest.split_once(']') {
            if let Some(port) = tail.strip_prefix(':') {
                (host, port)
            } else {
                (hostport.trim_matches(['[', ']']), "")
            }
        } else {
            (hostport, "")
        }
    } else if hostport.matches(':').count() == 1 {
        hostport.split_once(':').unwrap()
    } else {
        (hostport.trim_matches(['[', ']']), "")
    };
    let host = host.trim().to_ascii_lowercase();
    let host = host.strip_suffix('.').unwrap_or(&host);
    if !matches!(host, "127.0.0.1" | "localhost" | "::1") {
        return false;
    }
    port == 0 || raw_port.is_empty() || raw_port.parse::<u16>().is_ok_and(|p| p == port)
}
pub fn allowed_ui_origin(origin: &str, port: u16) -> bool {
    // net/url preserves an omitted port; url::Url normalizes :80 away. Keep the
    // original authority so explicit wrong ports cannot become implicit success.
    let Some((scheme, rest)) = origin.split_once("://") else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("http") {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if url::Url::parse(origin).is_err() {
        return false;
    }
    let authority = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    allowed_ui_host(authority, port)
}
async fn transport_handle(
    axum::extract::State(server): axum::extract::State<Arc<UiServer>>,
    axum::Extension(deadlines): axum::Extension<Deadlines>,
    raw: axum::extract::Request,
) -> axum::response::Response {
    use axum::body::HttpBody;
    use std::{future::poll_fn, pin::Pin};
    let read_deadline = deadlines.begin_response();
    let (parts, mut body) = raw.into_parts();
    let mut request = Request {
        method: parts.method.to_string(),
        path: parts.uri.path().into(),
        query: parts.uri.query().unwrap_or_default().into(),
        host: parts
            .uri
            .authority()
            .map(|a| a.as_str())
            .unwrap_or_else(|| {
                parts
                    .headers
                    .get("host")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default()
            })
            .into(),
        headers: parts
            .headers
            .iter()
            .map(|(k, v)| {
                (
                    k.to_string(),
                    String::from_utf8_lossy(v.as_bytes()).into_owned(),
                )
            })
            .collect(),
        ..Request::default()
    };
    if let Err(response) = server.preflight(&request) {
        return crate::hub::transport::response(response);
    }
    if request.method == "POST" {
        let cap = if request.path == "/api/profiles" {
            512 * 1024
        } else {
            4 * 1024
        };
        let read = async {
            while let Some(frame) = poll_fn(|cx| Pin::new(&mut body).poll_frame(cx)).await {
                let frame = frame.map_err(io::Error::other)?;
                if let Ok(bytes) = frame.into_data() {
                    let remaining = (cap + 1usize).saturating_sub(request.body.len());
                    request
                        .body
                        .extend_from_slice(&bytes[..bytes.len().min(remaining)]);
                    let repaired = String::from_utf8_lossy(&request.body);
                    let mut decoder = serde_json::Deserializer::from_str(&repaired);
                    if Box::<serde_json::value::RawValue>::deserialize(&mut decoder).is_ok() {
                        break;
                    }
                    if request.body.len() > cap {
                        break;
                    }
                }
            }
            Ok::<_, io::Error>(())
        };
        if !matches!(
            tokio::time::timeout_at(read_deadline, read).await,
            Ok(Ok(()))
        ) {
            return crate::hub::transport::response(ui_error(400, "invalid json"));
        }
    }
    let response = server.handle(&request, &Cancellation::default()).await;
    crate::hub::transport::response(response)
}

fn index_response(request: &Request) -> Response {
    let bytes = crate::assets::LAUNCHER_UI;
    let size = bytes.len();
    let mut response = Response::bytes(200, "text/html; charset=utf-8", Vec::new());
    // The frozen launcher asset has inline scripts; Hub's CSP is inapplicable.
    response.headers.remove("Content-Security-Policy");
    let if_match = request.header("If-Match").trim();
    if !if_match.is_empty() && if_match != "*" {
        response.status = 412;
        response.headers.remove("Content-Type");
        return response;
    }
    if request
        .header("If-None-Match")
        .split(',')
        .any(|tag| tag.trim() == "*")
    {
        response.status = 304;
        response.headers.remove("Content-Type");
        return response;
    }
    let range = if request.header("If-Range").is_empty() {
        request.header("Range")
    } else {
        ""
    };
    let mut ranges = match parse_ranges(range, size) {
        Ok(ranges) => ranges,
        Err(no_overlap) => {
            let mut response = text_error(
                416,
                if no_overlap {
                    "invalid range: failed to overlap"
                } else {
                    "invalid range"
                },
            );
            if no_overlap {
                response
                    .headers
                    .insert("Content-Range".into(), format!("bytes */{size}"));
            }
            return response;
        }
    };
    if ranges.iter().map(|(_, len)| *len).sum::<usize>() > size {
        ranges.clear();
    }
    match ranges.as_slice() {
        [] => response.body = bytes.to_vec(),
        &[(start, len)] => {
            response.status = 206;
            response.headers.insert(
                "Content-Range".into(),
                format!("bytes {start}-{}/{size}", start as i64 + len as i64 - 1),
            );
            response.body = bytes[start..start + len].to_vec();
        }
        _ => {
            let boundary = match crate::process::random_token() {
                Ok(value) => value[..60].to_owned(),
                Err(_) => return text_error(500, "internal error"),
            };
            response.status = 206;
            response.headers.insert(
                "Content-Type".into(),
                format!("multipart/byteranges; boundary={boundary}"),
            );
            for (i, (start, len)) in ranges.iter().enumerate() {
                response.body.extend_from_slice(format!("{}--{boundary}\r\nContent-Range: bytes {start}-{}/{size}\r\nContent-Type: text/html; charset=utf-8\r\n\r\n", if i == 0 { "" } else { "\r\n" }, *start as i64 + *len as i64 - 1).as_bytes());
                response.body.extend_from_slice(&bytes[*start..start + len]);
            }
            response
                .body
                .extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        }
    }
    response
        .headers
        .insert("Accept-Ranges".into(), "bytes".into());
    response
        .headers
        .insert("Content-Length".into(), response.body.len().to_string());
    if request.method == "HEAD" {
        response.body.clear();
    }
    response
}
fn parse_ranges(raw: &str, size: usize) -> Result<Vec<(usize, usize)>, bool> {
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    let Some(raw) = raw.strip_prefix("bytes=") else {
        return Err(false);
    };
    let mut ranges = Vec::new();
    let mut no_overlap = false;
    for part in raw
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
    {
        let Some((start, end)) = part.split_once('-') else {
            return Err(false);
        };
        let (start, end) = (start.trim(), end.trim());
        if start.is_empty() {
            let n = end.parse::<i64>().map_err(|_| false)?;
            if n < 0 {
                return Err(false);
            }
            let len = (n as usize).min(size);
            ranges.push((size - len, len));
        } else {
            let start = start.parse::<i64>().map_err(|_| false)?;
            if start < 0 {
                return Err(false);
            }
            if start as usize >= size {
                no_overlap = true;
                continue;
            }
            let end = if end.is_empty() {
                size as i64 - 1
            } else {
                end.parse::<i64>().map_err(|_| false)?
            };
            if end < start {
                return Err(false);
            }
            ranges.push((
                start as usize,
                (end as usize).min(size - 1) - start as usize + 1,
            ));
        }
    }
    if no_overlap && ranges.is_empty() {
        Err(true)
    } else {
        Ok(ranges)
    }
}

#[cfg(test)]
mod peer_tests {
    use super::*;
    use crate::{
        config::RuntimePaths,
        launcher::{ConnectorConfig, LauncherStore},
    };
    use std::net::SocketAddr;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const TOKEN: &str = "synthetic-peer-token";

    fn stranger(_: SocketAddr, _: u16) -> bool {
        false
    }
    fn server(own_peer: super::super::handoff::PeerCheck) -> (tempfile::TempDir, Arc<UiServer>) {
        let root = tempfile::tempdir().unwrap();
        let trial = root.path().join("trial");
        std::fs::create_dir(&trial).unwrap();
        let paths = RuntimePaths::trial(&trial, 49001, &root.path().join("installed")).unwrap();
        let store = LauncherStore::open(paths.clone()).unwrap();
        let manager =
            ConnectionManager::new(store, ConnectorConfig::new(paths, root.path().into()));
        let server = Arc::new(UiServer {
            manager,
            token: TOKEN.into(),
            port: AtomicU16::new(0),
            own_peer,
        });
        (root, server)
    }
    /// What a holder of the page's address gets for `path` over real TCP.
    async fn get(url: &str, path: &str) -> String {
        let address = url
            .strip_prefix("http://")
            .and_then(|rest| rest.split('/').next())
            .unwrap();
        let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
        let request = format!(
            "GET {path}?token={TOKEN} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut response = Vec::new();
        let _ = stream.read_to_end(&mut response).await;
        String::from_utf8_lossy(&response).into_owned()
    }

    #[tokio::test]
    async fn audit_n23_the_page_token_opens_nothing_for_a_connection_that_is_not_this_users() {
        // The token is on the browser's command line, so another OS user has it.
        let (_root, server) = server(stranger);
        let mut running = server.serve(Cancellation::default()).await.unwrap();
        for path in ["/", "/api/profiles", "/api/connect/status"] {
            let response = get(&running.url, path).await;
            assert!(response.starts_with("HTTP/1.1 403"), "{path}: {response}");
            assert!(!response.contains("profiles"), "{path}: {response}");
        }
        running.cancel();
        running.wait().await.unwrap();
    }

    #[tokio::test]
    async fn audit_n23_the_page_still_opens_for_this_os_user() {
        let (_root, server) = server(super::super::handoff::own_peer);
        let mut running = server.serve(Cancellation::default()).await.unwrap();
        let page = get(&running.url, "/").await;
        assert!(page.starts_with("HTTP/1.1 200"), "{page}");
        let status = get(&running.url, "/api/connect/status").await;
        assert!(status.starts_with("HTTP/1.1 200"), "{status}");
        running.cancel();
        running.wait().await.unwrap();
    }
}

#[cfg(test)]
mod open_tests {
    use super::*;
    use crate::{
        config::RuntimePaths,
        launcher::{ConnectorConfig, LauncherStore},
    };
    use std::sync::Mutex;

    const UI_TOKEN: &str = "synthetic-ui-token";
    const HUB_TOKEN: &str = "synthetic-remote-token";

    /// What the fake Hub was asked: (method, path, Authorization, local proof).
    type Seen = Arc<Mutex<Vec<(String, String, String, String)>>>;

    /// A stand-in for the forwarded Hub on a port this test (this OS user)
    /// holds. It answers the launcher's probe and gives out a launch code.
    async fn fake_hub() -> (u16, Seen, Cancellation, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen: Seen = Arc::default();
        let recorded = seen.clone();
        let stop = Cancellation::default();
        let stopped = stop.clone();
        let task = tokio::spawn(async move {
            let app = axum::Router::new().fallback(axum::routing::any(
                move |request: axum::extract::Request| {
                    let recorded = recorded.clone();
                    async move {
                        let header = |name: &str| {
                            request
                                .headers()
                                .get(name)
                                .and_then(|value| value.to_str().ok())
                                .unwrap_or_default()
                                .to_owned()
                        };
                        let path = request.uri().path().to_owned();
                        recorded.lock().unwrap().push((
                            request.method().to_string(),
                            path.clone(),
                            header("authorization"),
                            header("x-many-ai-cli-local"),
                        ));
                        if path == "/api/auth/launch-code" {
                            r#"{"code":"abcd1234","expires_in":60}"#
                        } else {
                            "{}"
                        }
                    }
                },
            ));
            axum::serve(listener, app)
                .with_graceful_shutdown(async move { stopped.cancelled().await })
                .await
                .unwrap();
        });
        (port, seen, stop, task)
    }

    fn server() -> (tempfile::TempDir, LauncherStore, Arc<UiServer>) {
        let root = tempfile::tempdir().unwrap();
        let trial = root.path().join("trial");
        std::fs::create_dir(&trial).unwrap();
        let paths = RuntimePaths::trial(&trial, 49001, &root.path().join("installed")).unwrap();
        let store = LauncherStore::open(paths.clone()).unwrap();
        let manager = ConnectionManager::new(
            store.clone(),
            ConnectorConfig::new(paths, root.path().into()),
        );
        let server = UiServer::from_token(manager, UI_TOKEN.into(), 49001).unwrap();
        (root, store, server)
    }

    fn call(method: &str, path: &str, body: &str) -> Request {
        Request {
            method: method.into(),
            path: path.into(),
            query: format!("token={UI_TOKEN}"),
            host: "127.0.0.1:49001".into(),
            body: body.as_bytes().to_vec(),
            ..Request::default()
        }
    }

    fn hub_url(port: u16) -> String {
        format!(
            "http://127.0.0.1:{port}/?token={HUB_TOKEN}&via=ssh&host_label=box&env_kind=remote-tunnel#local=fe9876"
        )
    }

    #[tokio::test]
    async fn audit_k18_the_connection_list_carries_neither_the_token_nor_the_proof() {
        let (port, _seen, stop, hub) = fake_hub().await;
        let (_root, store, server) = server();
        store.register_active("remote", &hub_url(port)).unwrap();
        let response = server
            .handle(&call("GET", "/api/profiles", ""), &Cancellation::default())
            .await;
        assert_eq!(response.status, 200);
        let text = String::from_utf8(response.body).unwrap();
        // The page keeps this list for as long as it is open.
        assert!(!text.contains(HUB_TOKEN), "{text}");
        assert!(
            !text.contains("fe9876") && !text.contains("#local"),
            "{text}"
        );
        let body: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            body["active"][0]["hub_url"],
            format!("http://127.0.0.1:{port}/?via=ssh&host_label=box&env_kind=remote-tunnel")
        );
        stop.cancel();
        hub.await.unwrap();
        server.manager.close_all().await;
    }

    #[tokio::test]
    async fn audit_k18_open_checks_the_port_when_pressed_and_hands_out_only_a_launch_code() {
        let (port, seen, stop, hub) = fake_hub().await;
        let (_root, store, server) = server();
        store.register_active("remote", &hub_url(port)).unwrap();
        let response = server
            .handle(
                &call("POST", "/api/open", r#"{"name":"remote"}"#),
                &Cancellation::default(),
            )
            .await;
        assert_eq!(response.status, 200);
        assert_eq!(
            response.headers.get("Cache-Control").map(String::as_str),
            Some("no-store")
        );
        let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
        assert_eq!(
            body["url"],
            format!(
                "http://127.0.0.1:{port}/?launch=abcd1234&via=ssh&host_label=box&env_kind=remote-tunnel"
            )
        );
        // The token and the proof went to the port this user holds, as a
        // header, and only to ask for the code.
        let asked = seen.lock().unwrap().clone();
        assert!(
            asked
                .iter()
                .any(|(method, path, auth, proof)| method == "POST"
                    && path == "/api/auth/launch-code"
                    && auth == &format!("Bearer {HUB_TOKEN}")
                    && proof == "fe9876"),
            "{asked:?}"
        );

        // The forward ends; its port is free (and anybody could take it).
        stop.cancel();
        hub.await.unwrap();
        let response = server
            .handle(
                &call("POST", "/api/open", r#"{"name":"remote"}"#),
                &Cancellation::default(),
            )
            .await;
        assert_eq!(response.status, 404);
        let text = String::from_utf8(response.body).unwrap();
        assert!(
            !text.contains(HUB_TOKEN) && !text.contains("launch="),
            "{text}"
        );
        // The record of the ended forward is gone, so a later list shows it idle.
        assert!(store.active_snapshot().unwrap().is_empty());
        server.manager.close_all().await;
    }

    #[tokio::test]
    async fn audit_k18_open_needs_the_page_token_and_a_name() {
        let (_root, _store, server) = server();
        let mut request = call("POST", "/api/open", r#"{"name":"remote"}"#);
        request.query.clear();
        assert_eq!(
            server
                .handle(&request, &Cancellation::default())
                .await
                .status,
            401
        );
        let response = server
            .handle(
                &call("POST", "/api/open", r#"{"name":""}"#),
                &Cancellation::default(),
            )
            .await;
        assert_eq!(response.status, 400);
        let response = server
            .handle(
                &call("POST", "/api/open", r#"{"name":"missing"}"#),
                &Cancellation::default(),
            )
            .await;
        assert_eq!(response.status, 404);
        server.manager.close_all().await;
    }
}

#[cfg(test)]
mod deadline_tests {
    use super::*;
    use crate::{
        config::RuntimePaths,
        launcher::{ConnectorConfig, LauncherStore},
    };
    use std::{error::Error, time::Duration};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn server() -> (tempfile::TempDir, Arc<UiServer>) {
        let root = tempfile::tempdir().unwrap();
        let trial = root.path().join("trial");
        std::fs::create_dir(&trial).unwrap();
        let paths = RuntimePaths::trial(&trial, 49001, &root.path().join("installed")).unwrap();
        let store = LauncherStore::open(paths.clone()).unwrap();
        let manager =
            ConnectionManager::new(store, ConnectorConfig::new(paths, root.path().into()));
        let server = UiServer::from_token(manager, "synthetic-deadline".into(), 49001).unwrap();
        (root, server)
    }
    async fn run_ready() {
        // Drive both peers without allowing Tokio's paused clock to auto-advance.
        for _ in 0..8 {
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn cumulative_header_and_body_budget_is_thirty_seconds() {
        let (_root, server) = server();
        let (mut client, stream) = tokio::io::duplex(4096);
        let task = tokio::spawn(serve_connection(stream, server));
        let begin = tokio::time::Instant::now();
        client
            .write_all(b"POST /api/profiles?token=synthetic-deadline HTTP/1.1\r\nHost:")
            .await
            .unwrap();
        run_ready().await;
        tokio::time::advance(Duration::from_secs(20)).await;
        client.write_all(b" localhost:49001\r\nContent-Length: 10000\r\nConnection: close\r\n\r\n{\"profiles\":").await.unwrap();
        run_ready().await;
        tokio::time::advance(Duration::from_secs(9)).await;
        run_ready().await;
        assert!(!task.is_finished());
        tokio::time::advance(Duration::from_secs(1)).await;
        let mut response = Vec::new();
        client.read_to_end(&mut response).await.unwrap();
        assert!(String::from_utf8_lossy(&response).starts_with("HTTP/1.1 400"));
        assert_eq!(tokio::time::Instant::now() - begin, READ_TIMEOUT);
        task.await.unwrap().unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn headers_that_never_finish_expire_without_a_response_write_budget() {
        let (_root, server) = server();
        let (mut client, stream) = tokio::io::duplex(4096);
        let task = tokio::spawn(serve_connection(stream, server));
        client.write_all(b"GET / HTTP/1.1\r\nHost:").await.unwrap();
        run_ready().await;
        tokio::time::advance(Duration::from_secs(29)).await;
        assert!(!task.is_finished());
        tokio::time::advance(Duration::from_secs(1)).await;
        assert!(task.await.unwrap().unwrap_err().is_timeout());
    }

    #[tokio::test(start_paused = true)]
    async fn complete_json_before_absolute_read_deadline_succeeds() {
        let (_root, server) = server();
        let (mut client, stream) = tokio::io::duplex(4096);
        let task = tokio::spawn(serve_connection(stream, server));
        client
            .write_all(b"POST /api/profiles?token=synthetic-deadline HTTP/1.1\r\nHost:")
            .await
            .unwrap();
        run_ready().await;
        tokio::time::advance(Duration::from_secs(20)).await;
        client.write_all(b" localhost:49001\r\nContent-Length: 15\r\nConnection: close\r\n\r\n{\"profiles\":").await.unwrap();
        run_ready().await;
        tokio::time::advance(Duration::from_secs(9)).await;
        client.write_all(b"[]}").await.unwrap();
        let mut response = Vec::new();
        client.read_to_end(&mut response).await.unwrap();
        assert!(String::from_utf8_lossy(&response).starts_with("HTTP/1.1 200"));
        task.await.unwrap().unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn unread_actual_http_response_expires_at_sixty_seconds() {
        let (_root, server) = server();
        let (mut client, stream) = tokio::io::duplex(64);
        let task = tokio::spawn(serve_connection(stream, server));
        client.write_all(b"GET /?token=synthetic-deadline HTTP/1.1\r\nHost: localhost:49001\r\nConnection: close\r\n\r\n").await.unwrap();
        run_ready().await;
        tokio::time::advance(Duration::from_secs(59)).await;
        assert!(!task.is_finished());
        tokio::time::advance(Duration::from_secs(1)).await;
        let error = task.await.unwrap().unwrap_err();
        let mut source: &(dyn Error + 'static) = &error;
        let mut timed_out = false;
        loop {
            if source
                .downcast_ref::<io::Error>()
                .is_some_and(|error| error.kind() == io::ErrorKind::TimedOut)
            {
                timed_out = true;
            }
            let Some(next) = source.source() else { break };
            source = next;
        }
        assert!(timed_out, "{error:?}");
    }
}
