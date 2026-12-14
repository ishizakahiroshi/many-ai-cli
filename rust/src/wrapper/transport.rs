//! Loopback-only wrapper transport. Tokens and ephemeral proofs deliberately do
//! not implement Debug and never enter error strings or serialized messages.
use crate::proto::{
    Message,
    core::{CoreFuture, SPAWN_PROOF_HEADER},
};
use futures_util::{SinkExt, StreamExt};
use std::{io, time::Duration};
use tokio::net::TcpStream;
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{Message as WsMessage, client::IntoClientRequest},
};

pub trait HubSocket: Send {
    fn send<'a>(&'a mut self, frame: &'a Message) -> CoreFuture<'a, io::Result<()>>;
    fn receive(&mut self) -> CoreFuture<'_, io::Result<Message>>;
}
pub trait HubConnector: Send + Sync {
    fn connect<'a>(
        &'a self,
        proof: Option<&'a str>,
    ) -> CoreFuture<'a, io::Result<Box<dyn HubSocket>>>;
    fn probe(&self) -> CoreFuture<'_, bool>;
}
pub struct LoopbackConnector {
    port: u16,
    token: String,
    timeout: Duration,
    /// The CLI's local proof, for a Hub with a PIN set (U09).
    local_proof: Option<String>,
}
impl LoopbackConnector {
    pub fn new(port: u16, token: String, timeout: Duration) -> io::Result<Self> {
        if port == 0 || timeout.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "wrapper transport needs port and timeout",
            ));
        }
        Ok(Self {
            port,
            token,
            timeout,
            local_proof: None,
        })
    }
    pub fn with_local_proof(mut self, proof: Option<String>) -> Self {
        self.local_proof = proof;
        self
    }
}
struct Socket(WebSocketStream<TcpStream>);
fn connection_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::ConnectionAborted,
        "wrapper Hub transport failed",
    )
}
impl HubSocket for Socket {
    fn send<'a>(&'a mut self, frame: &'a Message) -> CoreFuture<'a, io::Result<()>> {
        Box::pin(async move {
            let text = serde_json::to_string(frame).map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "wrapper frame cannot be encoded",
                )
            })?;
            self.0
                .send(WsMessage::Text(text.into()))
                .await
                .map_err(|_| connection_error())
        })
    }
    fn receive(&mut self) -> CoreFuture<'_, io::Result<Message>> {
        Box::pin(async move {
            loop {
                match self.0.next().await {
                    Some(Ok(WsMessage::Text(text))) => {
                        return crate::proto::decode_wire(text.as_bytes()).map_err(|_| {
                            io::Error::new(
                                io::ErrorKind::InvalidData,
                                "invalid wrapper Hub JSON frame",
                            )
                        });
                    }
                    Some(Ok(WsMessage::Binary(bytes))) => {
                        return crate::proto::decode_wire(&bytes).map_err(|_| {
                            io::Error::new(
                                io::ErrorKind::InvalidData,
                                "invalid wrapper Hub JSON frame",
                            )
                        });
                    }
                    Some(Ok(WsMessage::Ping(_))) => {
                        self.0.flush().await.map_err(|_| connection_error())?
                    }
                    Some(Ok(WsMessage::Pong(_))) | Some(Ok(WsMessage::Frame(_))) => {}
                    _ => return Err(connection_error()),
                }
            }
        })
    }
}
/// Whether the Hub's end of the connection from `ours` to `port` runs as this
/// OS user. On macOS that end shows under the Hub's process only once its
/// accept loop has taken it, so a missing end is looked for again briefly.
async fn hub_end_is_own(port: u16, ours: u16) -> io::Result<bool> {
    for _ in 0..25 {
        if crate::process::listener::loopback_peer_is_own(port, ours)? {
            return Ok(true);
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    Ok(false)
}
impl HubConnector for LoopbackConnector {
    fn connect<'a>(
        &'a self,
        proof: Option<&'a str>,
    ) -> CoreFuture<'a, io::Result<Box<dyn HubSocket>>> {
        Box::pin(async move {
            let mut request = format!("ws://127.0.0.1:{}/ws", self.port)
                .into_client_request()
                .map_err(|_| connection_error())?;
            request.headers_mut().insert(
                "Origin",
                format!("http://127.0.0.1:{}", self.port)
                    .parse()
                    .map_err(|_| connection_error())?,
            );
            if let Some(proof) = proof {
                request.headers_mut().insert(
                    SPAWN_PROOF_HEADER,
                    proof.parse().map_err(|_| {
                        io::Error::new(io::ErrorKind::InvalidInput, "invalid internal spawn proof")
                    })?,
                );
            }
            // Presenting the token on the upgrade lets the Hub keep this socket
            // out of the pool that sockets without a credential can fill (U07).
            // The first frame still carries the token as before.
            if !self.token.is_empty() {
                let mut value: tokio_tungstenite::tungstenite::http::HeaderValue =
                    format!("Bearer {}", self.token)
                        .parse()
                        .map_err(|_| connection_error())?;
                value.set_sensitive(true);
                request.headers_mut().insert("Authorization", value);
            }
            if let Some(proof) = &self.local_proof {
                let mut value: tokio_tungstenite::tungstenite::http::HeaderValue =
                    proof.parse().map_err(|_| connection_error())?;
                value.set_sensitive(true);
                request
                    .headers_mut()
                    .insert(crate::hub::pin::LOCAL_PROOF_HEADER, value);
            }
            let socket = tokio::time::timeout(self.timeout, async {
                let stream = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, self.port)).await?;
                // The token, the terminal output and the input go only to a
                // Hub this OS user runs: the far end of this very connection
                // must be theirs (U01).
                let ours = stream.local_addr()?.port();
                if !hub_end_is_own(self.port, ours).await? {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        format!(
                            "127.0.0.1:{} is not held by this OS user's Hub; the token was not sent",
                            self.port
                        ),
                    ));
                }
                let config = tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default()
                    .max_message_size(Some(4 * 1024 * 1024))
                    .max_frame_size(Some(4 * 1024 * 1024));
                let (socket, _) =
                    tokio_tungstenite::client_async_with_config(request, stream, Some(config))
                        .await
                        .map_err(|_| connection_error())?;
                Ok::<_, io::Error>(socket)
            })
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "wrapper Hub dial timed out"))??;
            Ok(Box::new(Socket(socket)) as Box<dyn HubSocket>)
        })
    }
    fn probe(&self) -> CoreFuture<'_, bool> {
        Box::pin(async move {
            if !crate::process::listener::loopback_listener_is_own(self.port).unwrap_or(false) {
                return false;
            }
            let Ok(client) = reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(1))
                .build()
            else {
                return false;
            };
            client
                .get(format!("http://127.0.0.1:{}/", self.port))
                .query(&[("token", &self.token)])
                .headers(crate::application::hub_runtime::local_proof_headers(
                    self.local_proof.as_deref(),
                ))
                .send()
                .await
                .is_ok_and(|response| response.status() == reqwest::StatusCode::OK)
        })
    }
}

/// The Hub's reason for refusing a registration, as one bounded printable line
/// for the terminal that ran the wrapper.
fn printable_reason(reason: &str) -> String {
    let line: String = reason
        .chars()
        .filter(|c| !c.is_control())
        .take(400)
        .collect();
    if line.trim().is_empty() {
        "no reason given".into()
    } else {
        line
    }
}
pub async fn register(
    connector: &dyn HubConnector,
    registration: &Message,
    proof: Option<&str>,
    timeout: Duration,
    cancel: &crate::process::Cancellation,
) -> io::Result<(Box<dyn HubSocket>, Message)> {
    let handshake = async {
        let mut socket = connector.connect(proof).await?;
        socket.send(registration).await?;
        let response = socket.receive().await?;
        if response.r#type == crate::hub::websocket::REGISTER_REJECT {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!(
                    "Hub refused this session: {}",
                    printable_reason(&response.reason)
                ),
            ));
        }
        if response.r#type != "registered" || response.session_id <= 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unexpected wrapper registration response",
            ));
        }
        if response.token == registration.token
            || crate::hub::child_token::session(&response.token)
                != Some(crate::proto::core::LiveSessionId(response.session_id))
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Hub did not issue a session credential; update and restart the Hub",
            ));
        }
        Ok((socket, response))
    };
    tokio::select! {
        _=cancel.cancelled()=>Err(io::Error::new(io::ErrorKind::Interrupted,"wrapper cancelled before registration")),
        result=tokio::time::timeout(timeout,handshake)=>result.map_err(|_|io::Error::new(io::ErrorKind::TimedOut,"wrapper registration timed out"))?,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;

    /// The raw upgrade request the connector sends. The listener never
    /// answers, so the dial fails once the request has been read.
    async fn upgrade_request(token: &str) -> String {
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut buffer = [0; 1024];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                let read = stream.read(&mut buffer).await.unwrap();
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..read]);
            }
            String::from_utf8(request).unwrap()
        });
        let connector = LoopbackConnector::new(port, token.into(), Duration::from_secs(2)).unwrap();
        assert!(connector.connect(None).await.is_err());
        server.await.unwrap().to_ascii_lowercase()
    }

    /// A Hub that answers the registration with one fixed frame.
    struct Answering(Message);
    struct AnsweringSocket(Option<Message>);
    impl HubSocket for AnsweringSocket {
        fn send<'a>(&'a mut self, _: &'a Message) -> CoreFuture<'a, io::Result<()>> {
            Box::pin(async { Ok(()) })
        }
        fn receive(&mut self) -> CoreFuture<'_, io::Result<Message>> {
            let answer = self.0.take();
            Box::pin(async move { answer.ok_or_else(connection_error) })
        }
    }
    impl HubConnector for Answering {
        fn connect<'a>(
            &'a self,
            _: Option<&'a str>,
        ) -> CoreFuture<'a, io::Result<Box<dyn HubSocket>>> {
            let answer = self.0.clone();
            Box::pin(
                async move { Ok(Box::new(AnsweringSocket(Some(answer))) as Box<dyn HubSocket>) },
            )
        }
        fn probe(&self) -> CoreFuture<'_, bool> {
            Box::pin(async { true })
        }
    }

    /// When the Hub refuses the registration with a reason (a terminal that
    /// ran `wrap` for an AI only the dashboard starts), the person who ran it
    /// reads that reason, not a bare transport failure.
    #[tokio::test]
    async fn a_refused_registration_reports_the_hubs_reason() {
        let reason = crate::profile::declared::HUMAN_ONLY_DASHBOARD;
        let hub = Answering(Message {
            r#type: crate::hub::websocket::REGISTER_REJECT.into(),
            reason: format!("{reason}\u{1b}[2J"),
            ..Default::default()
        });
        let error = register(
            &hub,
            &Message {
                r#type: "register".into(),
                provider: "synthetic-person".into(),
                ..Default::default()
            },
            None,
            Duration::from_secs(2),
            &crate::process::Cancellation::default(),
        )
        .await
        .err()
        .unwrap();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        let text = error.to_string();
        assert!(text.contains(reason), "{text}");
        assert!(!text.contains('\u{1b}'), "{text}");
    }

    #[tokio::test]
    async fn audit_u07_upgrade_presents_the_token_when_there_is_one() {
        let request = upgrade_request("fixture-token").await;
        assert!(
            request.contains("\r\nauthorization: bearer fixture-token\r\n"),
            "{request}"
        );
        assert!(!upgrade_request("").await.contains("authorization:"));
    }
}
