//! `GET /api/hub-proof`: lets an open dashboard confirm that the server on its
//! port is this Hub before it sends the token or a PIN there (audit K06).
//!
//! The dashboard keeps the token in the tab and sends it with every request,
//! and it reconnects on its own whenever the Hub stops. While the Hub is
//! stopped, any program on the machine, including one of another OS user, can
//! listen on the Hub's port and would receive the token (which survives a Hub
//! restart) and any PIN typed into the login dialog. A page cannot ask the
//! system who owns a port, so it asks for proof of the secret instead: it sends
//! a fresh nonce and the port of the address it shows, and the Hub answers
//! with an HMAC of both and of the port it actually listens on, keyed with the
//! token. Only a holder of the token can answer, and the answer needs no
//! credential. The message is domain-separated from the other HMACs keyed with
//! the token (asset tickets, session credentials), so an answer can stand in
//! for none of them.
//!
//! The Hub's port comes from its listener, never from the Host header. A
//! program that took the dashboard's port and relays the question to the real
//! Hub, which then had to start on another port, gets an answer for that other
//! port; the dashboard refuses it because it remembers the port the Hub
//! answered with when the page was loaded.
use super::http::{Request, Response};
use serde_json::json;

pub const PATH: &str = "/api/hub-proof";
const DOMAIN: &str = "many-ai-cli/hub-proof/v1";
const NONCE_MIN: usize = 32;
const NONCE_MAX: usize = 128;

/// The text the HMAC covers. The nonce is lowercase hex and both ports are
/// decimal, so the newline separators cannot be forged from inside a field.
pub fn message(nonce: &str, hub_port: u16, origin_port: u16) -> String {
    format!("{DOMAIN}\n{nonce}\n{hub_port}\n{origin_port}")
}

/// Lowercase hex HMAC-SHA256 of [`message`], keyed with the Hub token.
pub fn mac(token: &str, nonce: &str, hub_port: u16, origin_port: u16) -> String {
    use hmac::{Hmac, KeyInit, Mac};
    let mut mac =
        Hmac::<sha2::Sha256>::new_from_slice(token.as_bytes()).expect("HMAC arbitrary key length");
    mac.update(message(nonce, hub_port, origin_port).as_bytes());
    mac.finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn valid_nonce(nonce: &str) -> bool {
    (NONCE_MIN..=NONCE_MAX).contains(&nonce.len())
        && nonce
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn origin_port(raw: &str) -> Option<u16> {
    if raw.is_empty() || raw.len() > 5 || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse::<u16>().ok().filter(|port| *port != 0)
}

/// The answer for a request that already passed the method and Host checks.
/// `hub_port` is the port of the Hub's own listener.
pub fn answer(request: &Request, token: &str, hub_port: u16) -> Response {
    let nonce = request.query("nonce");
    let Some(origin) = origin_port(&request.query("origin_port")) else {
        return Response::error(400, "bad_request", "origin_port must be a port number").no_store();
    };
    if !valid_nonce(&nonce) {
        return Response::error(
            400,
            "bad_request",
            "nonce must be 32 to 128 lowercase hex digits",
        )
        .no_store();
    }
    if token.is_empty() {
        return Response::error(503, "proof_unavailable", "the Hub has no token to prove")
            .no_store();
    }
    Response::json(
        200,
        &json!({
            "ok": true,
            "v": 1,
            "hub_port": hub_port,
            "mac": mac(token, &nonce, hub_port, origin),
        }),
    )
    .no_store()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, ConfigStore, RuntimePaths};
    use std::sync::Arc;

    const TOKEN: &str = "synthetic-hub-token";
    const NONCE: &str = "00112233445566778899aabbccddeeff";
    const OTHER_NONCE: &str = "00112233445566778899aabbccddeef0";
    // The same vector is pinned in web/tests/hub-proof.test.ts. It was computed
    // with .NET's HMACSHA256, a third implementation, for the message
    // "many-ai-cli/hub-proof/v1\n<NONCE>\n48888\n47778" keyed with TOKEN.
    const VECTOR: &str = "e67c2f7d8fd7d502123225d31a6a2f341edd3ff5a514efaf1cc5fdb8101d432b";

    fn router(token: &str) -> (tempfile::TempDir, crate::hub::ServiceRouter) {
        let dir = tempfile::tempdir().unwrap();
        let trial = dir.path().join("trial");
        std::fs::create_dir(&trial).unwrap();
        let paths = RuntimePaths::trial(&trial, 48888, &dir.path().join("installed")).unwrap();
        let config = Config {
            token: token.into(),
            ..Default::default()
        };
        let store = Arc::new(ConfigStore::new(paths.clone(), config).unwrap());
        (dir, crate::hub::ServiceRouter::isolated(store, paths))
    }
    fn proof_request(query: &str) -> Request {
        Request {
            method: "GET".into(),
            path: PATH.into(),
            query: query.into(),
            // No port in Host: the answer must still name the listener's port.
            host: "127.0.0.1".into(),
            remote_addr: "127.0.0.1:50100".into(),
            ..Default::default()
        }
    }
    fn body(response: &Response) -> serde_json::Value {
        serde_json::from_slice(&response.body).unwrap()
    }

    #[test]
    fn audit_k06_the_mac_matches_an_independent_implementation() {
        assert_eq!(mac(TOKEN, NONCE, 48888, 47778), VECTOR);
        // Each input changes the answer.
        assert_ne!(mac("other-token", NONCE, 48888, 47778), VECTOR);
        assert_ne!(mac(TOKEN, NONCE, 48889, 47778), VECTOR);
        assert_ne!(mac(TOKEN, NONCE, 48888, 47777), VECTOR);
        assert_ne!(mac(TOKEN, OTHER_NONCE, 48888, 47778), VECTOR);
    }

    #[test]
    fn audit_k06_a_dashboard_without_a_credential_gets_a_proof_for_the_listening_port() {
        let (_dir, router) = router(TOKEN);
        let request = proof_request(&format!("nonce={NONCE}&origin_port=47778"));
        // The page asks before it has shown anything secret: no token, no PIN.
        assert!(router.preflight(&request, 1000).is_ok());
        let response = router.handle(&request, 1000).response;
        assert_eq!(response.status, 200);
        assert_eq!(
            response.headers.get("Cache-Control").map(String::as_str),
            Some("no-store")
        );
        let value = body(&response);
        assert_eq!(value["hub_port"], 48888);
        assert_eq!(value["mac"], VECTOR);
        // A request that carries the token gets the same answer: the token is
        // never needed and never changes what is proved.
        let mut with_token = request.clone();
        with_token.query.push_str(&format!("&token={TOKEN}"));
        assert_eq!(
            body(&router.handle(&with_token, 1000).response)["mac"],
            VECTOR
        );
    }

    #[test]
    fn audit_k06_a_hub_with_another_token_cannot_produce_the_proof() {
        let (_dir, router) = router("synthetic-other-token");
        let request = proof_request(&format!("nonce={NONCE}&origin_port=47778"));
        let value = body(&router.handle(&request, 1000).response);
        assert_ne!(value["mac"], VECTOR);
    }

    #[test]
    fn audit_k06_malformed_questions_are_refused_before_any_mac_is_made() {
        let (_dir, router) = router(TOKEN);
        for query in [
            String::new(),
            format!("nonce={NONCE}"),
            format!("nonce={NONCE}&origin_port=0"),
            format!("nonce={NONCE}&origin_port=65536"),
            format!("nonce={NONCE}&origin_port=-1"),
            format!("nonce={NONCE}&origin_port=4777a"),
            "nonce=0011&origin_port=47778".into(),
            format!("nonce={}&origin_port=47778", NONCE.to_uppercase()),
            format!("nonce={NONCE}zz&origin_port=47778"),
            format!("nonce={}&origin_port=47778", "a".repeat(129)),
        ] {
            let response = router.handle(&proof_request(&query), 1000).response;
            assert_eq!(response.status, 400, "{query}");
            assert!(body(&response).get("mac").is_none(), "{query}");
        }
        let mut post = proof_request(&format!("nonce={NONCE}&origin_port=47778"));
        post.method = "POST".into();
        assert_eq!(router.preflight(&post, 1000).unwrap_err().status, 405);
        assert_eq!(router.handle(&post, 1000).response.status, 405);
        let mut foreign = proof_request(&format!("nonce={NONCE}&origin_port=47778"));
        foreign.host = "evil.invalid".into();
        assert_eq!(router.preflight(&foreign, 1000).unwrap_err().status, 403);
        assert_eq!(router.handle(&foreign, 1000).response.status, 403);
    }
}
