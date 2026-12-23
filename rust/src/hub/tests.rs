use super::{auth::*, http::*};
use crate::config::Config;
use crate::proto::time::UNIX_EPOCH;

fn request() -> Request {
    Request {
        method: "POST".into(),
        path: "/api/test".into(),
        host: "127.0.0.1:48888".into(),
        remote_addr: "127.0.0.1:12500".into(),
        query: "token=synthetic".into(),
        ..Default::default()
    }
}
fn config() -> Config {
    Config {
        token: "synthetic".into(),
        ..Default::default()
    }
}

#[test]
fn service_guard_precedence_is_token_method_host_origin() {
    let cfg = config();
    let mut r = request();
    r.query.clear();
    r.host = "evil.invalid".into();
    r.method = "DELETE".into();
    r.headers
        .push(("Origin".into(), "https://evil.invalid".into()));
    assert_eq!(
        guard_base(&r, &cfg, 48888, &["POST"]).unwrap_err().status,
        401
    );
    r.query = "token=synthetic".into();
    assert_eq!(
        guard_base(&r, &cfg, 48888, &["POST"]).unwrap_err().status,
        405
    );
    r.method = "POST".into();
    assert!(
        String::from_utf8(guard_base(&r, &cfg, 48888, &["POST"]).unwrap_err().body)
            .unwrap()
            .contains("host not allowed")
    );
    r.host = "localhost:48888".into();
    assert!(
        String::from_utf8(guard_base(&r, &cfg, 48888, &["POST"]).unwrap_err().body)
            .unwrap()
            .contains("origin not allowed")
    );
    r.headers.clear();
    assert!(guard_base(&r, &cfg, 48888, &["POST"]).is_ok());
}
#[test]
fn service_host_portless_and_ipv6_compatibility() {
    for host in [
        "localhost",
        "LOCALHOST.",
        "127.0.0.1",
        "[::1]",
        "::1",
        "localhost:",
        "localhost:48888",
        "[::1]:48888",
    ] {
        assert!(allowed_host(host, 48888, &[]), "{host}");
    }
    for host in [
        "",
        "localhost:80",
        "127.0.0.2",
        "evil.invalid",
        "localhost:foo",
        "localhost:48888:0",
        "localhost..",
    ] {
        assert!(!allowed_host(host, 48888, &[]), "{host}");
    }
    assert!(allowed_host("", 0, &[]));
    assert!(allowed_host(
        "EXAMPLE.test.",
        48888,
        &["example.test".into()]
    ));
    assert!(!allowed_host(
        "example.test:443",
        48888,
        &["example.test".into()]
    ));
}
#[test]
fn dashboard_fetch_lets_a_same_origin_read_go_without_origin_but_not_a_write() {
    // What a browser sends for the dashboard page's own fetch: same-origin
    // Fetch Metadata always, and Origin only for methods other than GET/HEAD.
    let fetch = |method: &str, site: Option<&str>, origin: Option<&str>| {
        let mut headers = vec![];
        if let Some(site) = site {
            headers.push(("Sec-Fetch-Site".to_owned(), site.to_owned()));
        }
        if let Some(origin) = origin {
            headers.push(("Origin".to_owned(), origin.to_owned()));
        }
        Request {
            method: method.into(),
            path: "/api/acp/sessions/1/events".into(),
            host: "example.test".into(),
            headers,
            ..Default::default()
        }
    };
    let hosts = ["example.test".to_owned()];
    let bound = |request: &Request| dashboard_fetch(request, 48888, &hosts);
    // The reads of an ACP session (list, events, saved conversations).
    assert!(bound(&fetch("GET", Some("same-origin"), None)));
    assert!(bound(&fetch("HEAD", Some("same-origin"), None)));
    // A write still has to name its origin.
    assert!(!bound(&fetch("POST", Some("same-origin"), None)));
    assert!(bound(&fetch(
        "POST",
        Some("same-origin"),
        Some("https://example.test")
    )));
    // Another site, a missing Fetch Metadata or a foreign Origin is not the dashboard.
    assert!(!bound(&fetch("GET", Some("cross-site"), None)));
    assert!(!bound(&fetch("GET", Some("same-site"), None)));
    assert!(!bound(&fetch("GET", None, None)));
    assert!(!bound(&fetch(
        "GET",
        Some("same-origin"),
        Some("https://other.test")
    )));
    assert!(bound(&fetch(
        "GET",
        Some("same-origin"),
        Some("https://example.test")
    )));
}
#[test]
fn service_origin_http_default_port_and_configured_https() {
    let local = "127.0.0.1:48888";
    assert!(!allowed_origin("http://localhost", 48888, &[], local));
    assert!(allowed_origin("http://localhost", 80, &[], "localhost"));
    assert!(allowed_origin(
        "http://localhost:48888",
        48888,
        &[],
        "localhost:48888"
    ));
    assert!(allowed_origin("http://127.0.0.1:48888", 48888, &[], local));
    assert!(!allowed_origin("https://localhost", 48888, &[], local));
    // An http origin must be the authority the request addressed, as an https
    // one must (audit C04): the Hub binds 127.0.0.1 only, so a page on
    // [::1], on `localhost` when the request addressed 127.0.0.1, or on a
    // configured host at the Hub's port is another program's page.
    assert!(!allowed_origin("http://[::1]:48888", 48888, &[], local));
    assert!(!allowed_origin("http://localhost:48888", 48888, &[], local));
    assert!(!allowed_origin(
        "http://example.test:48888",
        48888,
        &["example.test".to_owned()],
        local
    ));
    assert!(allowed_origin(
        "http://example.test:48888",
        48888,
        &["example.test".to_owned()],
        "example.test:48888"
    ));
    assert!(!allowed_origin("http://127.0.0.1:48888", 48888, &[], ""));
    let hosts = ["example.test".to_owned()];
    // An https origin must be the authority the request addressed, port
    // included: another HTTPS service on the same name is a different origin
    // that still receives the Hub's cookies (U06).
    assert!(!allowed_origin(
        "https://example.test:8443",
        48888,
        &hosts,
        "example.test"
    ));
    assert!(allowed_origin(
        "https://example.test:8443",
        48888,
        &hosts,
        "example.test:8443"
    ));
    assert!(allowed_origin(
        "https://example.test",
        48888,
        &hosts,
        "Example.Test."
    ));
    assert!(allowed_origin(
        "https://example.test:443",
        48888,
        &hosts,
        "example.test"
    ));
    assert!(!allowed_origin(
        "https://example.test",
        48888,
        &hosts,
        "example.test:8443"
    ));
    assert!(!allowed_origin(
        "https://example.test",
        48888,
        &hosts,
        local
    ));
    assert!(!allowed_origin(
        "https://example.test.evil",
        48888,
        &hosts,
        "example.test.evil"
    ));
    assert!(!allowed_origin("null", 48888, &[], local));
    assert!(!allowed_origin("http://127.1:48888", 48888, &[], local));
    assert!(!allowed_origin(
        "http://0x7f000001:48888",
        48888,
        &[],
        local
    ));
}
// Audit C04, through the guards a real request goes through. A page another
// program serves from [::1]:<port> (the Hub does not bind it) or from a
// configured host's http port at the Hub's number sends exactly these Origins.
#[test]
fn audit_c04_http_origins_of_other_authorities_are_refused_by_the_guards() {
    let mut cfg = config();
    cfg.hub.allowed_hosts = vec!["device.example.ts.net".into()];
    let with_origin = |origin: &str| {
        let mut r = request();
        r.headers.push(("Origin".into(), origin.into()));
        r
    };
    // The dashboard on the Hub's own address.
    let own = with_origin("http://127.0.0.1:48888");
    assert!(guard_base(&own, &cfg, 48888, &["POST"]).is_ok());
    assert!(websocket_origin(&own, &cfg, 48888).is_ok());
    for evil in [
        "http://[::1]:48888",
        "http://localhost:48888",
        "http://device.example.ts.net:48888",
    ] {
        let r = with_origin(evil);
        assert_eq!(
            guard_base(&r, &cfg, 48888, &["POST"]).unwrap_err().status,
            403,
            "{evil}"
        );
        assert_eq!(websocket_origin(&r, &cfg, 48888).unwrap_err().status, 403);
    }
    // An http origin cannot belong to a request that came over https.
    let mut secure = with_origin("http://127.0.0.1:48888");
    secure
        .headers
        .push(("X-Forwarded-Proto".into(), "https".into()));
    assert_eq!(
        guard_base(&secure, &cfg, 48888, &["POST"])
            .unwrap_err()
            .status,
        403
    );
    // What the Tailscale address sends is still accepted.
    let mut tailnet = request();
    tailnet.host = "device.example.ts.net".into();
    tailnet.headers.extend([
        ("X-Forwarded-Proto".into(), "https".into()),
        ("X-Forwarded-Host".into(), "device.example.ts.net".into()),
        ("Origin".into(), "https://device.example.ts.net".into()),
    ]);
    assert!(guard_base(&tailnet, &cfg, 48888, &["POST"]).is_ok());
    assert!(websocket_origin(&tailnet, &cfg, 48888).is_ok());
}
#[test]
fn audit_c01_two_forwarded_proto_headers_are_not_https() {
    let mut r = request();
    r.headers.push(("X-Forwarded-Proto".into(), "https".into()));
    assert!(uses_https(&r));
    r.headers.push(("x-forwarded-proto".into(), "https".into()));
    assert!(!uses_https(&r));
    r.tls = true;
    assert!(uses_https(&r));
}
#[test]
fn service_token_precedence_and_bearer_case_are_go_compatible() {
    let mut r = request();
    r.headers = vec![
        ("Authorization".into(), "Bearer header".into()),
        ("Cookie".into(), format!("{TOKEN_COOKIE}=cookie")),
    ];
    assert_eq!(request_token(&r), "synthetic");
    r.query = "token=&token=second".into();
    assert_eq!(request_token(&r), "header");
    // A cookie no longer carries the token (U05).
    r.headers[0].1 = "bearer ignored".into();
    assert_eq!(request_token(&r), "");
    r.headers[0].1 = "Bearer   ".into();
    assert_eq!(request_token(&r), ""); // TrimSpace removes the required trailing prefix space.
    r.headers[0].1 = "Bearer \t x ".into();
    assert_eq!(request_token(&r), "x");
    assert!(!valid_token("", ""));
    assert!(!valid_token("abc", "abd"));
    assert!(valid_token("abc", "abc"));
}
#[test]
fn service_loopback_bypass_never_covers_logical_remote() {
    let mut cfg = config();
    cfg.hub.allow_loopback_without_token = true;
    let mut r = request();
    r.query.clear();
    assert!(token_or_trusted(&r, &cfg));
    r.headers
        .push(("X-Forwarded-For".into(), "203.0.113.10".into()));
    assert!(logically_remote(&r));
    assert!(!token_or_trusted(&r, &cfg));
    r.headers.clear();
    r.host = "machine.example".into();
    assert!(!token_or_trusted(&r, &cfg));
    cfg.hub.trusted_networks = vec!["127.0.0.1/32".into()];
    assert!(token_or_trusted(&r, &cfg));
    cfg.hub.allow_loopback_without_token = false;
    assert!(!token_or_trusted(&r, &cfg));
}
#[test]
fn service_remote_address_mapped_ipv6_and_https_proxy() {
    assert!(is_loopback("[::ffff:127.0.0.1]:100"));
    assert!(is_loopback("[::1%lo]:100"));
    let mut r = request();
    r.headers
        .push(("X-Forwarded-Proto".into(), " HTTPS ".into()));
    assert!(uses_https(&r));
    r.remote_addr = "203.0.113.3:4000".into();
    assert!(!uses_https(&r));
    r.tls = true;
    assert!(uses_https(&r));
}
#[test]
fn service_safe_methods_skip_origin_but_not_host() {
    let cfg = config();
    let mut r = request();
    r.headers
        .push(("Sec-Fetch-Site".into(), "cross-site".into()));
    for method in ["GET", "HEAD", "OPTIONS"] {
        r.method = method.into();
        assert!(guard_base(&r, &cfg, 48888, &[]).is_ok());
    }
    r.method = "POST".into();
    assert_eq!(guard_base(&r, &cfg, 48888, &[]).unwrap_err().status, 403);
    r.headers
        .push(("Origin".into(), "http://127.0.0.1:48888".into()));
    assert!(guard_base(&r, &cfg, 48888, &[]).is_ok());
}
#[test]
fn service_websocket_requires_origin_for_proxied_clients() {
    let mut cfg = config();
    cfg.hub.allowed_hosts = vec!["machine.example".into()];
    let mut r = request();
    assert!(websocket_origin(&r, &cfg, 48888).is_ok());
    r.host = "machine.example".into();
    assert!(websocket_origin(&r, &cfg, 48888).is_err());
    r.headers
        .push(("Origin".into(), "https://machine.example".into()));
    assert!(websocket_origin(&r, &cfg, 48888).is_ok());
    // A page served by another HTTPS port of the same machine name (U06).
    r.headers.last_mut().unwrap().1 = "https://machine.example:8443".into();
    assert_eq!(websocket_origin(&r, &cfg, 48888).unwrap_err().status, 403);
    // A loopback proxy's X-Forwarded-Host is the authority the browser used.
    r.host = "127.0.0.1:48888".into();
    r.headers
        .push(("X-Forwarded-Host".into(), "machine.example:8443".into()));
    assert!(websocket_origin(&r, &cfg, 48888).is_ok());
    r.headers.last_mut().unwrap().1 = "machine.example".into();
    assert_eq!(websocket_origin(&r, &cfg, 48888).unwrap_err().status, 403);
    // POST requests use the same origin check.
    r.method = "POST".into();
    assert_eq!(require_origin(&r, &cfg, 48888).unwrap_err().status, 403);
    r.headers.last_mut().unwrap().1 = "machine.example:8443".into();
    assert!(require_origin(&r, &cfg, 48888).is_ok());
}
#[test]
fn service_route_coverage_does_not_hide_unresolved_entries() {
    let inventory: serde_json::Value =
        serde_json::from_str(include_str!("../../inventory/services.json")).unwrap();
    let coverage: serde_json::Value =
        serde_json::from_str(include_str!("route_coverage.json")).unwrap();
    let mut source: Vec<_> = inventory["routes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["path"].as_str().unwrap())
        .collect();
    let mut actual: Vec<_> = coverage["routes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["path"].as_str().unwrap())
        .collect();
    source.sort();
    actual.sort();
    assert_eq!(source.len(), 155);
    assert_eq!(actual, source);
    for route in coverage["routes"].as_array().unwrap() {
        assert!(matches!(
            route["status"].as_str(),
            Some("unresolved" | "partial" | "implemented")
        ));
        if route["status"] == "implemented" {
            assert!(route["implementation"].is_string());
            assert!(route["fixture"].is_string());
        }
    }
}

/// Collects every whole string literal that looks like a Hub HTTP path from
/// the Rust sources (production and tests alike). Literals assembled with
/// `format!`/`concat!` are invisible here; route owners keep whole literals.
fn route_path_literals(
    root: &std::path::Path,
    dir: &std::path::Path,
    out: &mut std::collections::BTreeMap<String, String>,
) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            route_path_literals(root, &path, out);
            continue;
        }
        if path.extension().and_then(|ext| ext.to_str()) != Some("rs") {
            continue;
        }
        let source = std::fs::read_to_string(&path).unwrap();
        for opening in ["\"/api/", "\"/approval-patterns/"] {
            let mut rest = source.as_str();
            while let Some(index) = rest.find(opening) {
                let tail = &rest[index + 1..];
                let Some(end) = tail.find('"') else { break };
                let literal = &tail[..end];
                if literal
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.'))
                {
                    out.entry(literal.to_string())
                        .or_insert_with(|| path.strip_prefix(root).unwrap().display().to_string());
                }
                rest = &tail[end..];
            }
        }
    }
}

/// `current_source_coverage` is the ledger of what the Rust router answers
/// today (the top-level `routes` stay the frozen Go-baseline inventory). A
/// path the router answers but the ledger omits, or a ledger row the router no
/// longer answers or whose owner/main binding is gone, fails here.
#[test]
fn current_route_ledger_matches_router() {
    let rust_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let repo_root = rust_root.parent().unwrap();
    let coverage: serde_json::Value =
        serde_json::from_str(include_str!("route_coverage.json")).unwrap();
    let current = &coverage["current_source_coverage"];
    let rows = current["routes"].as_array().unwrap();
    let ledger: Vec<&str> = rows.iter().map(|r| r["path"].as_str().unwrap()).collect();
    let dynamic: Vec<&str> = current["dynamic_operations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["pattern"].as_str().unwrap())
        .collect();
    assert_eq!(current["counts"]["http_registrations"], rows.len());
    assert_eq!(current["counts"]["http_source_bound"], rows.len());
    assert_eq!(current["counts"]["dynamic_operation_rows"], dynamic.len());
    let unique: std::collections::BTreeSet<_> = ledger.iter().collect();
    assert_eq!(unique.len(), ledger.len(), "duplicate ledger rows");

    let (_dir, router) = router();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    // The router's own answer for a path no owner recognizes.
    let fallback = Response::error(
        501,
        "migration_unimplemented",
        "service operation is not implemented",
    );
    let answers = |path: &str| -> bool {
        if path == "/ws" {
            // The transport upgrades /ws before the router sees the request.
            return include_str!("transport.rs").contains(r#"request.path == "/ws""#);
        }
        if super::router::needs_owned_request(path) {
            return true;
        }
        let mut probe = request();
        probe.method = "GET".into();
        probe.path = path.into();
        let at = UNIX_EPOCH + std::time::Duration::from_secs(1000);
        let response = runtime
            .block_on(router.handle_async_at(&probe, at))
            .response;
        !(response.status == fallback.status && response.body == fallback.body)
    };
    // A prefix row ("/api/sessions/") covers its dynamic suffixes; the index
    // row "/" is not a prefix row.
    let covered = |path: &str| {
        ledger.contains(&path)
            || dynamic.contains(&path)
            || ledger
                .iter()
                .any(|row| *row != "/" && row.ends_with('/') && path.starts_with(row))
    };

    // Router -> ledger: every path literal the router answers is listed.
    let mut literals = std::collections::BTreeMap::new();
    route_path_literals(rust_root, &rust_root.join("src"), &mut literals);
    for table in [
        super::settings::PATHS,
        crate::files::ROUTES,
        super::session_routes::READ_ROUTES,
        super::session_routes::MAINTENANCE_ROUTES,
        super::session_routes::LOG_MAINTENANCE_ROUTES,
    ] {
        for path in table {
            literals
                .entry((*path).to_string())
                .or_insert_with(|| "route table".into());
        }
    }
    let missing: Vec<String> = literals
        .iter()
        .filter(|(path, _)| answers(path) && !covered(path))
        .map(|(path, file)| format!("{path} ({file})"))
        .collect();
    assert!(
        missing.is_empty(),
        "router answers paths missing from current_source_coverage.routes: {missing:#?}"
    );
    for path in super::assets::STATIC_PATHS {
        assert!(ledger.contains(path), "static asset path {path} missing");
    }

    // Ledger -> router: every row is still answered and still composed.
    let serve =
        std::fs::read_to_string(rust_root.join("src/application/main_program/serve.rs")).unwrap();
    for row in rows {
        let path = row["path"].as_str().unwrap();
        let owner = row["rust_owner"].as_str().unwrap();
        assert!(
            repo_root.join(owner).is_file(),
            "{path}: owner {owner} is gone"
        );
        let binding = row["main_binding"].as_str().unwrap();
        if binding.starts_with("with_") {
            assert!(
                serve.contains(&format!(".{binding}(")),
                "{path}: main binding {binding} is not composed"
            );
        }
        if path != "/"
            && path != "/ws"
            && !path.starts_with("/api/")
            && !super::approval_pattern_routes::is_route(path)
        {
            assert!(
                super::assets::STATIC_PATHS.contains(&path),
                "{path}: not a static asset path"
            );
            continue;
        }
        // A prefix row whose suffixes have a fixed shape names its own probe.
        let probe = if let Some(probe) = row["probe"].as_str() {
            assert!(
                probe.starts_with(path),
                "{path}: probe {probe} is outside it"
            );
            probe.to_string()
        } else if path.ends_with('/') {
            format!("{path}probe")
        } else {
            path.to_string()
        };
        assert!(answers(&probe), "{path}: the router no longer answers it");
    }
}

fn router() -> (tempfile::TempDir, super::ServiceRouter) {
    let dir = tempfile::tempdir().unwrap();
    let trial = dir.path().join("trial");
    std::fs::create_dir(&trial).unwrap();
    let paths =
        crate::config::RuntimePaths::trial(&trial, 48888, &dir.path().join("installed")).unwrap();
    let store =
        std::sync::Arc::new(crate::config::ConfigStore::new(paths.clone(), config()).unwrap());
    (dir, super::ServiceRouter::isolated(store, paths))
}
fn json_response(response: &Response) -> serde_json::Value {
    serde_json::from_slice(&response.body).unwrap()
}
#[derive(Default)]
struct SyntheticLaunchShellFs(std::collections::BTreeSet<String>);
impl SyntheticLaunchShellFs {
    fn put(&mut self, path: &str) {
        self.0.insert(path.to_ascii_lowercase());
    }
}
impl crate::process::execpath::ExecutableFs for SyntheticLaunchShellFs {
    fn exists(&self, path: &str) -> bool {
        self.0.contains(&path.to_ascii_lowercase())
    }
    fn is_executable(&self, path: &str, _: crate::process::execpath::Platform) -> bool {
        self.exists(path)
    }
    fn read(&self, path: &str) -> std::io::Result<Vec<u8>> {
        if self.exists(path) {
            Ok(Vec::new())
        } else {
            Err(std::io::Error::from(std::io::ErrorKind::NotFound))
        }
    }
}
#[test]
fn approval_pattern_item_guards_auth_host_and_origin_before_endpoint_methods() {
    let (_root, router) = router();
    for path in [
        "/api/approval-patterns/profile",
        "/api/approval-patterns/copy-official",
        "/api/approval-patterns/claude",
    ] {
        let mut r = request();
        r.path = path.into();
        r.method = "DELETE".into();
        r.query.clear();
        r.host = "evil.invalid".into();
        assert_eq!(router.preflight(&r, 1000).unwrap_err().status, 401);
        r.query = "token=synthetic".into();
        let denied = router.preflight(&r, 1000).unwrap_err();
        assert_eq!(denied.status, 403);
        assert!(
            String::from_utf8(denied.body)
                .unwrap()
                .contains("host not allowed")
        );
        r.host = "127.0.0.1:48888".into();
        r.headers
            .push(("Origin".into(), "https://evil.invalid".into()));
        assert_eq!(router.preflight(&r, 1000).unwrap_err().status, 403);
        r.headers.clear();
        assert!(router.preflight(&r, 1000).is_ok());
    }
}
#[test]
fn service_settings_first_value_case_fold_null_unknown_and_reload() {
    let (_dir, router) = router();
    let mut r = request();
    r.path = "/api/terminal-color".into();
    r.body = br#"{"TERMINAL_COLOR":"OFF","terminal_color":null,"unknown":{"x":1}} trailing bytes"#
        .to_vec();
    let result = router.handle(&r, 1000).response;
    assert_eq!(result.status, 200);
    assert_eq!(json_response(&result)["terminal_color"], "off");
    let bytes = std::fs::read(router.paths.resource(crate::config::Resource::Config)).unwrap();
    let loaded =
        crate::config::Config::from_yaml(std::str::from_utf8(&bytes).unwrap(), &router.paths)
            .unwrap();
    assert_eq!(loaded.hub.terminal_color, "off");
    r.path = "/api/input-config".into();
    r.body = br#"{"deferred_enter_ms":"bad","deferred_enter_ms":1}"#.to_vec();
    assert_eq!(router.handle(&r, 1000).response.status, 400);
}
/// The number of session cards: 20 until chosen, then one of 10/20/30 only.
#[test]
fn saving_conversation_lines_is_off_until_turned_on() {
    let (_dir, router) = router();
    let mut r = request();
    r.path = "/api/save-conversation-lines".into();
    r.method = "GET".into();
    let got = router.handle(&r, 1000).response;
    assert_eq!(got.status, 200);
    assert_eq!(json_response(&got)["save_conversation_lines"], false);
    r.method = "POST".into();
    r.body = br#"{"save_conversation_lines":true}"#.to_vec();
    assert_eq!(router.handle(&r, 1000).response.status, 200);
    r.method = "GET".into();
    r.body = vec![];
    assert_eq!(
        json_response(&router.handle(&r, 1000).response)["save_conversation_lines"],
        true
    );
}

#[test]
fn session_card_limit_offers_three_choices_and_saves_only_those() {
    let (_dir, router) = router();
    let mut r = request();
    r.path = "/api/session-card-limit".into();
    r.method = "GET".into();
    let got = router.handle(&r, 1000).response;
    assert_eq!(got.status, 200);
    assert_eq!(json_response(&got)["session_card_limit"], 20);
    assert_eq!(
        json_response(&got)["choices"],
        serde_json::json!([10, 20, 30])
    );
    r.method = "POST".into();
    for bad in [br#"{"session_card_limit":25}"#.to_vec(), br#"{}"#.to_vec()] {
        r.body = bad;
        assert_eq!(router.handle(&r, 1000).response.status, 400);
    }
    assert_eq!(
        router
            .config
            .snapshot()
            .unwrap()
            .config
            .hub
            .session_card_limit,
        0
    );
    r.body = br#"{"session_card_limit":30}"#.to_vec();
    assert_eq!(router.handle(&r, 1000).response.status, 200);
    let bytes = std::fs::read(router.paths.resource(crate::config::Resource::Config)).unwrap();
    let loaded =
        crate::config::Config::from_yaml(std::str::from_utf8(&bytes).unwrap(), &router.paths)
            .unwrap();
    assert_eq!(loaded.hub.session_card_limit, 30);
    r.method = "GET".into();
    r.body.clear();
    assert_eq!(
        json_response(&router.handle(&r, 1000).response)["session_card_limit"],
        30
    );
}
#[test]
fn ai_launch_shell_defaults_missing_values_and_roundtrips_explicit_invalid_values() {
    let (_dir, router) = router();
    let old = crate::config::Config::from_yaml("hub:\n  terminal_color: inherit\n", &router.paths)
        .unwrap();
    assert_eq!(old.hub.ai_launch_shell, "auto");
    let saved = old.to_private_yaml().unwrap();
    let reloaded = crate::config::Config::from_yaml(&saved, &router.paths).unwrap();
    assert_eq!(reloaded.hub.ai_launch_shell, "auto");

    let invalid = crate::config::Config::from_yaml(
        "hub:\n  ai_launch_shell: imaginary-shell\n",
        &router.paths,
    )
    .unwrap();
    assert_eq!(invalid.hub.ai_launch_shell, "imaginary-shell");
    let invalid_saved = invalid.to_private_yaml().unwrap();
    let invalid_reloaded = crate::config::Config::from_yaml(&invalid_saved, &router.paths).unwrap();
    assert_eq!(invalid_reloaded.hub.ai_launch_shell, "imaginary-shell");
}
#[test]
fn ai_launch_shell_api_saves_reloads_and_reports_current_availability() {
    let (_dir, router) = router();
    let mut initial = router.config.snapshot().unwrap();
    initial.config.hub.terminal_color = "off".into();
    initial.config.hub.idle_timeout_min = 23;
    router
        .config
        .persist(initial.revision, initial.config)
        .unwrap();

    let mut r = request();
    r.path = "/api/ai-launch-shell".into();
    r.body = br#"{"ai_launch_shell":"pwsh"}"#.to_vec();
    let response = router.handle(&r, 1000).response;
    assert_eq!(response.status, 200);
    assert_eq!(json_response(&response)["ai_launch_shell"], "pwsh");

    let saved = router.config.snapshot().unwrap();
    assert_eq!(saved.config.hub.ai_launch_shell, "pwsh");
    assert_eq!(saved.config.hub.terminal_color, "off");
    assert_eq!(saved.config.hub.idle_timeout_min, 23);
    let bytes = std::fs::read(router.paths.resource(crate::config::Resource::Config)).unwrap();
    let reloaded =
        crate::config::Config::from_yaml(std::str::from_utf8(&bytes).unwrap(), &router.paths)
            .unwrap();
    assert_eq!(reloaded.hub.ai_launch_shell, "pwsh");
    assert_eq!(reloaded.hub.terminal_color, "off");
    assert_eq!(reloaded.hub.idle_timeout_min, 23);

    r.method = "GET".into();
    r.body.clear();
    let response = router.handle(&r, 1000).response;
    assert_eq!(response.status, 200);
    let body = json_response(&response);
    assert_eq!(body["ai_launch_shell"], "pwsh");
    for mode in ["auto", "pwsh", "cmd"] {
        assert!(body["availability"][mode]["available"].is_boolean());
    }
    assert!(body["selected_availability"]["available"].is_boolean());
}
#[test]
fn ai_launch_shell_api_auth_and_invalid_value_leave_state_and_file_unchanged() {
    let (_dir, router) = router();
    let initial = router.config.snapshot().unwrap();
    router
        .config
        .persist(initial.revision, initial.config)
        .unwrap();
    let before = router.config.snapshot().unwrap();
    let destination = router.paths.resource(crate::config::Resource::Config);
    let before_bytes = std::fs::read(&destination).unwrap();

    for method in ["GET", "POST"] {
        let mut unauthenticated = request();
        unauthenticated.path = "/api/ai-launch-shell".into();
        unauthenticated.method = method.into();
        unauthenticated.query.clear();
        unauthenticated.body = br#"{"ai_launch_shell":"pwsh"}"#.to_vec();
        assert_eq!(router.handle(&unauthenticated, 1000).response.status, 401);
    }

    let mut invalid = request();
    invalid.path = "/api/ai-launch-shell".into();
    invalid.body = br#"{"ai_launch_shell":"powershell"}"#.to_vec();
    let response = router.handle(&invalid, 1000).response;
    assert_eq!(response.status, 400);
    assert_eq!(json_response(&response)["error"], "invalid_ai_launch_shell");
    let after = router.config.snapshot().unwrap();
    assert_eq!(after.revision, before.revision);
    assert_eq!(
        after.config.hub.ai_launch_shell,
        before.config.hub.ai_launch_shell
    );
    assert_eq!(std::fs::read(destination).unwrap(), before_bytes);
}
#[test]
fn protected_route_guard_failures_preserve_config_before_a_live_success() {
    let (_dir, router) = router();
    let initial = router.config.snapshot().unwrap();
    router
        .config
        .persist(initial.revision, initial.config)
        .unwrap();
    let before = router.config.snapshot().unwrap();
    let destination = router.paths.resource(crate::config::Resource::Config);
    let before_bytes = std::fs::read(&destination).unwrap();

    // Exercise the composed router and real temporary persistence destination,
    // rather than interpreting guard return values as proof of no mutation.
    for (label, token, method, host, origin, expected) in [
        (
            "query-over-bearer",
            "wrong",
            "POST",
            "localhost:48888",
            "http://localhost:48888",
            401,
        ),
        (
            "method-before-host",
            "synthetic",
            "DELETE",
            "foreign.invalid",
            "https://foreign.invalid",
            405,
        ),
        (
            "host-before-origin",
            "synthetic",
            "POST",
            "foreign.invalid",
            "https://foreign.invalid",
            403,
        ),
        (
            "origin-before-owner",
            "synthetic",
            "POST",
            "localhost:48888",
            "https://foreign.invalid",
            403,
        ),
    ] {
        let mut r = request();
        r.path = "/api/ai-launch-shell".into();
        r.query = format!("token={token}");
        r.method = method.into();
        r.host = host.into();
        r.headers = vec![
            ("Authorization".into(), "Bearer synthetic".into()),
            ("Cookie".into(), format!("{TOKEN_COOKIE}=synthetic")),
            ("Origin".into(), origin.into()),
        ];
        r.body = br#"{"ai_launch_shell":"pwsh"}"#.to_vec();
        assert_eq!(router.handle(&r, 1000).response.status, expected, "{label}");
        let after = router.config.snapshot().unwrap();
        assert_eq!(after.revision, before.revision, "{label}");
        assert_eq!(
            after.config.hub.ai_launch_shell, before.config.hub.ai_launch_shell,
            "{label}"
        );
        assert_eq!(
            std::fs::read(&destination).unwrap(),
            before_bytes,
            "{label}"
        );
    }

    let mut accepted = request();
    accepted.path = "/api/ai-launch-shell".into();
    accepted.body = br#"{"ai_launch_shell":"pwsh"}"#.to_vec();
    assert_eq!(router.handle(&accepted, 1000).response.status, 200);
    let after = router.config.snapshot().unwrap();
    assert_eq!(after.config.hub.ai_launch_shell, "pwsh");
    assert_ne!(after.revision, before.revision);
    assert_ne!(std::fs::read(destination).unwrap(), before_bytes);
}

#[test]
fn protected_safe_get_skips_origin_but_keeps_host_guard_without_mutation() {
    let (_dir, router) = router();
    let initial = router.config.snapshot().unwrap();
    router
        .config
        .persist(initial.revision, initial.config)
        .unwrap();
    let before = router.config.snapshot().unwrap();
    let destination = router.paths.resource(crate::config::Resource::Config);
    let before_bytes = std::fs::read(&destination).unwrap();
    let mut r = request();
    r.path = "/api/input-config".into();
    r.method = "GET".into();
    r.headers = vec![
        ("Origin".into(), "https://foreign.invalid".into()),
        ("Sec-Fetch-Site".into(), "cross-site".into()),
    ];
    assert_eq!(router.handle(&r, 1000).response.status, 200);
    r.host = "foreign.invalid:48888".into();
    assert_eq!(router.handle(&r, 1000).response.status, 403);
    let after = router.config.snapshot().unwrap();
    assert_eq!(after.revision, before.revision);
    assert_eq!(std::fs::read(destination).unwrap(), before_bytes);
}

#[test]
fn ai_launch_shell_api_failed_save_does_not_publish_memory_or_change_existing_files() {
    let (_dir, router) = router();
    let destination = router.paths.resource(crate::config::Resource::Config);
    std::fs::create_dir(&destination).unwrap();
    let retained = destination.join("retained.yaml");
    let before = router.config.snapshot().unwrap();
    let before_bytes = before.config.to_private_yaml().unwrap().into_bytes();
    std::fs::write(&retained, &before_bytes).unwrap();

    let mut r = request();
    r.path = "/api/ai-launch-shell".into();
    r.body = br#"{"ai_launch_shell":"pwsh"}"#.to_vec();
    let response = router.handle(&r, 1000).response;
    assert_eq!(response.status, 500);
    assert_eq!(json_response(&response)["error"], "save_failed");
    let after = router.config.snapshot().unwrap();
    assert_eq!(after.revision, before.revision);
    assert_eq!(after.config.hub.ai_launch_shell, "auto");
    assert_eq!(std::fs::read(&retained).unwrap(), before_bytes);
    assert_eq!(std::fs::read_dir(&destination).unwrap().count(), 1);
}
#[test]
fn ai_launch_shell_availability_uses_the_fake_filesystem_and_preserves_invalid_mode() {
    use crate::process::execpath::Platform;

    let env = vec![
        r"PATH=C:\PowerShell;C:\Windows\System32".into(),
        r"COMSPEC=C:\Windows\System32\cmd.exe".into(),
    ];
    let mut fs = SyntheticLaunchShellFs::default();
    fs.put(r"C:\PowerShell\pwsh.exe");
    fs.put(r"C:\Windows\System32\cmd.exe");
    let status = super::settings::ai_launch_shell_availability(
        "pwsh",
        Platform::Windows,
        &env,
        std::path::Path::new(r"C:\work"),
        &fs,
    );
    assert_eq!(status["ai_launch_shell"], "pwsh");
    assert_eq!(status["availability"]["pwsh"]["available"], true);
    assert_eq!(status["availability"]["cmd"]["available"], true);
    assert_eq!(
        status["availability"]["cmd"]["executable"],
        r"C:\Windows\System32\cmd.exe"
    );
    assert_eq!(status["selected_availability"]["available"], true);

    let mut missing = SyntheticLaunchShellFs::default();
    missing.put(r"C:\Windows\System32\cmd.exe");
    let status = super::settings::ai_launch_shell_availability(
        "pwsh",
        Platform::Windows,
        &env,
        std::path::Path::new(r"C:\work"),
        &missing,
    );
    assert_eq!(status["ai_launch_shell"], "pwsh");
    assert_eq!(status["availability"]["pwsh"]["available"], false);
    assert!(status["availability"]["pwsh"]["reason"].is_string());
    assert_eq!(status["selected_availability"]["available"], false);

    let invalid = super::settings::ai_launch_shell_availability(
        "imaginary-shell",
        Platform::Windows,
        &env,
        std::path::Path::new(r"C:\work"),
        &fs,
    );
    assert_eq!(invalid["ai_launch_shell"], "imaginary-shell");
    assert_eq!(invalid["selected_availability"]["available"], false);
    assert!(invalid["selected_availability"]["reason"].is_string());
}
#[test]
fn service_settings_clamps_preserves_owned_flags_and_rejects_invalid_values() {
    let (_dir, router) = router();
    let mut snapshot = router.config.snapshot().unwrap();
    snapshot.config.log.legacy_logs_notice_shown = true;
    router
        .config
        .persist(snapshot.revision, snapshot.config)
        .unwrap();
    let mut r = request();
    r.path = "/api/log-config".into();
    r.body=br#"{"max_size_mb":0,"max_backups":900,"session_retention_days":-10,"attachment_max_total_mb":200001}"#.to_vec();
    assert_eq!(router.handle(&r, 1000).response.status, 200);
    let cfg = router.config.snapshot().unwrap().config;
    assert!(cfg.log.legacy_logs_notice_shown);
    assert_eq!(
        (
            cfg.log.max_size_mb,
            cfg.log.max_backups,
            cfg.log.session_retention_days,
            cfg.log.attachment_max_total_mb
        ),
        (1, 100, 0, 100000)
    );
    r.path = "/api/input-config".into();
    r.body = br#"{"deferred_enter_ms":10001}"#.to_vec();
    assert_eq!(router.handle(&r, 1000).response.status, 400);
    assert_eq!(
        router
            .config
            .snapshot()
            .unwrap()
            .config
            .input
            .deferred_enter_ms,
        0
    );
}
#[test]
fn service_settings_failed_save_publishes_all_six_callers_without_changing_files() {
    let cases = [
        (
            "/api/log-config",
            r#"{"enabled":true,"session_enabled":true,"max_size_mb":9,"max_backups":2}"#,
            serde_json::json!([true, true, 9, 2]),
        ),
        (
            "/api/terminal-color",
            r#"{"terminal_color":"off"}"#,
            serde_json::json!("off"),
        ),
        (
            "/api/handoff-intent-mode",
            r#"{"intent_mode":"turn-summary"}"#,
            serde_json::json!("turn-summary"),
        ),
        (
            "/api/reconnect-grace",
            r#"{"wrapper_reconnect_grace_sec":123}"#,
            serde_json::json!(123),
        ),
        (
            "/api/input-config",
            r#"{"deferred_enter_ms":321}"#,
            serde_json::json!(321),
        ),
        (
            "/api/orchestration-config",
            r#"{"board_notify_mode":"interrupt","spawn_confirm_mode":"providers","spawn_confirm_providers":["codex"],"child_timeout_seconds":123,"timeout_respawn":true,"max_children_per_parent":7}"#,
            serde_json::json!(["interrupt", "providers", ["codex"], 123, true, 7]),
        ),
    ];
    for (path, body, expected) in cases {
        let (_dir, router) = router();
        let destination = router.paths.resource(crate::config::Resource::Config);
        // An existing nonempty directory deterministically defeats replacement
        // even for a privileged test UID. Its contents must remain unchanged.
        std::fs::create_dir(&destination).unwrap();
        let retained = destination.join("retained.yaml");
        let prior = router.config.snapshot().unwrap();
        let prior_bytes = prior.config.to_private_yaml().unwrap().into_bytes();
        std::fs::write(&retained, &prior_bytes).unwrap();
        let mut request = request();
        request.path = path.into();
        request.body = body.as_bytes().into();
        let response = router.handle(&request, 1000).response;
        assert_eq!(response.status, 500, "{path}");
        assert_eq!(json_response(&response)["error"], "save_failed", "{path}");
        let after = router.config.snapshot().unwrap();
        assert_eq!(after.revision, prior.revision + 1, "{path}");
        let cfg = after.config;
        let observed = match path {
            "/api/log-config" => serde_json::json!([
                cfg.log.enabled,
                cfg.log.session_enabled,
                cfg.log.max_size_mb,
                cfg.log.max_backups
            ]),
            "/api/terminal-color" => serde_json::json!(cfg.hub.terminal_color),
            "/api/handoff-intent-mode" => serde_json::json!(cfg.handoff.intent_mode),
            "/api/reconnect-grace" => serde_json::json!(cfg.hub.wrapper_reconnect_grace_sec),
            "/api/input-config" => serde_json::json!(cfg.input.deferred_enter_ms),
            "/api/orchestration-config" => serde_json::json!([
                cfg.orchestration.board_notify_mode,
                cfg.orchestration.spawn_confirm_mode,
                cfg.orchestration.spawn_confirm_providers,
                cfg.orchestration.child_timeout_seconds,
                cfg.orchestration.timeout_respawn,
                cfg.orchestration.max_children_per_parent
            ]),
            _ => unreachable!(),
        };
        assert_eq!(observed, expected, "{path}");
        assert_eq!(std::fs::read(&retained).unwrap(), prior_bytes, "{path}");
        assert_eq!(
            std::fs::read_dir(&destination).unwrap().count(),
            1,
            "{path}"
        );
        assert_eq!(
            std::fs::read_dir(router.paths.root()).unwrap().count(),
            1,
            "temporary files must be cleaned on {path}"
        );
    }
}
#[test]
fn service_orchestration_empty_and_null_provider_inputs_both_project_null() {
    let (_dir, router) = router();
    let mut request = request();
    request.path = "/api/orchestration-config".into();
    request.method = "GET".into();
    let response = router.handle(&request, 1000).response;
    assert_eq!(response.status, 200);
    assert_eq!(
        json_response(&response)["spawn_confirm_providers"],
        serde_json::Value::Null
    );
    for providers in [
        serde_json::Value::Null,
        serde_json::json!([]),
        serde_json::json!(["codex"]),
    ] {
        request.method = "POST".into();
        request.body = serde_json::to_vec(&serde_json::json!({"board_notify_mode":"soft-notify","spawn_confirm_mode":"providers","spawn_confirm_providers":providers,"child_timeout_seconds":60})).unwrap();
        assert_eq!(router.handle(&request, 1000).response.status, 200);
        request.method = "GET".into();
        let response = router.handle(&request, 1000).response;
        let expected = if providers.as_array().is_some_and(|items| !items.is_empty()) {
            providers
        } else {
            serde_json::Value::Null
        };
        assert_eq!(
            json_response(&response)["spawn_confirm_providers"],
            expected
        );
    }
}
#[test]
fn service_settings_body_limit_applies_to_first_value_only() {
    let (_dir, router) = router();
    let mut r = request();
    r.path = "/api/terminal-color".into();
    r.body = br#"{"terminal_color":"off"}"#.to_vec();
    r.body.extend(vec![b'x'; JSON_BODY_LIMIT + 100]);
    assert_eq!(router.handle(&r, 1000).response.status, 200);
    r.body = br#"{"unknown":""#.to_vec();
    r.body.extend(vec![b'x'; JSON_BODY_LIMIT]);
    r.body.extend_from_slice(br#""}"#);
    assert_eq!(router.handle(&r, 1000).response.status, 400);
}
#[test]
fn service_pin_sessions_bound_to_nonce_device_and_expiry() {
    let (_dir, router) = router();
    let mut snapshot = router.config.snapshot().unwrap();
    snapshot.config.remote_pin_hash = bcrypt::hash("123456", 4).unwrap();
    snapshot.config.auth_cookie_secret = "synthetic-secret".into();
    router
        .config
        .persist(snapshot.revision, snapshot.config)
        .unwrap();
    let mut r = request();
    r.remote_addr = "203.0.113.1:1234".into();
    r.path = "/api/auth/login".into();
    r.body = br#"{"pin":"123456"}"#.to_vec();
    let result = router.handle(&r, 1000).response;
    assert_eq!(result.status, 200);
    let cookie = result.cookies[0].split(';').next().unwrap().to_string();
    r.headers.push(("Cookie".into(), cookie));
    let cfg = router.config.snapshot().unwrap().config;
    assert!(router.auth.has_valid_pin(&r, &cfg, 1000));
    assert!(!router.auth.has_valid_pin(&r, &cfg, 1000 + 43200));
    r.remote_addr = "203.0.113.2:1234".into();
    assert!(!router.auth.has_valid_pin(&r, &cfg, 1000));
    r.remote_addr = "203.0.113.1:1234".into();
    r.path = "/api/auth/logout".into();
    assert_eq!(router.handle(&r, 1000).response.status, 200);
    assert!(!router.auth.has_valid_pin(&r, &cfg, 1000));
}

fn pin_guard_router() -> (tempfile::TempDir, super::ServiceRouter) {
    let (root, router) = router();
    let mut snapshot = router.config.snapshot().unwrap();
    snapshot.config.remote_pin_hash = bcrypt::hash("123456", 4).unwrap();
    snapshot.config.auth_cookie_secret = "synthetic-secret".into();
    router
        .config
        .persist(snapshot.revision, snapshot.config)
        .unwrap();
    (root, router)
}

fn pin_guard_login(router: &super::ServiceRouter, now: i64) -> String {
    let mut login = pin_guard_write_request("");
    login.path = "/api/auth/login".into();
    login.body = br#"{"pin":"123456"}"#.to_vec();
    let response = router.handle(&login, now).response;
    assert_eq!(response.status, 200);
    response.cookies[0].split(';').next().unwrap().to_owned()
}

fn pin_guard_write_request(cookie: &str) -> Request {
    let mut r = request();
    r.remote_addr = "203.0.113.1:1234".into();
    r.path = "/api/ai-launch-shell".into();
    r.headers = vec![
        ("User-Agent".into(), "Chrome/100 Windows".into()),
        ("Origin".into(), "http://127.0.0.1:48888".into()),
    ];
    if !cookie.is_empty() {
        r.headers.push(("Cookie".into(), cookie.into()));
    }
    r.body = br#"{"ai_launch_shell":"pwsh"}"#.to_vec();
    r
}

fn assert_guarded_setting_write(
    router: &super::ServiceRouter,
    r: &Request,
    now: i64,
    expected: u16,
) {
    let before = router.config.snapshot().unwrap();
    let destination = router.paths.resource(crate::config::Resource::Config);
    let before_bytes = std::fs::read(&destination).unwrap();
    let admission = router.preflight(r, now);
    if expected == 200 {
        assert!(admission.is_ok());
    } else {
        assert_eq!(admission.unwrap_err().status, expected);
    }
    let dispatch = router.handle(r, now);
    assert_eq!(dispatch.response.status, expected);
    let after = router.config.snapshot().unwrap();
    if expected == 200 {
        let body: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
        assert_eq!(after.config.hub.ai_launch_shell, body["ai_launch_shell"]);
        assert_ne!(after.revision, before.revision);
        assert_ne!(std::fs::read(destination).unwrap(), before_bytes);
    } else {
        assert!(dispatch.effects.0.is_empty());
        assert_eq!(after.revision, before.revision);
        assert_eq!(
            after.config.hub.ai_launch_shell,
            before.config.hub.ai_launch_shell
        );
        assert_eq!(std::fs::read(destination).unwrap(), before_bytes);
        if expected == 401 && json_response(&dispatch.response)["error"] == "pin_required" {
            assert!(dispatch.response.headers["Cache-Control"].contains("no-store"));
        }
    }
}

#[test]
fn remote_pin_expiry_guards_actual_write_at_the_exact_boundary() {
    let (_root, router) = pin_guard_router();
    let issued = 1000;
    let expires = issued + 12 * 60 * 60;
    let cookie = pin_guard_login(&router, issued);
    let mut r = pin_guard_write_request(&cookie);
    assert_guarded_setting_write(&router, &r, issued, 200);
    r.body = br#"{"ai_launch_shell":"cmd"}"#.to_vec();
    assert_guarded_setting_write(&router, &r, expires - 1, 200);
    r.body = br#"{"ai_launch_shell":"pwsh"}"#.to_vec();
    assert_guarded_setting_write(&router, &r, expires, 401);
    assert_guarded_setting_write(&router, &r, expires + 1, 401);

    // These base-guard routes deliberately remain usable without a live PIN;
    // their successful responses must not be mistaken for protected API access.
    let before = router.config.snapshot().unwrap();
    let destination = router.paths.resource(crate::config::Resource::Config);
    let before_bytes = std::fs::read(&destination).unwrap();
    r.method = "GET".into();
    r.path = "/api/auth/status".into();
    let status = router.handle(&r, expires).response;
    assert_eq!(status.status, 200);
    assert_eq!(json_response(&status)["authed"], false);
    r.method = "POST".into();
    r.path = "/api/auth/logout".into();
    assert_eq!(router.handle(&r, expires).response.status, 200);
    assert_eq!(router.config.snapshot().unwrap().revision, before.revision);
    assert_eq!(std::fs::read(destination).unwrap(), before_bytes);
}

#[test]
fn remote_pin_device_nonce_and_logout_gate_actual_persisted_writes() {
    let (_root, router) = pin_guard_router();
    let cookie = pin_guard_login(&router, 1000);
    let mut r = pin_guard_write_request("");
    assert_guarded_setting_write(&router, &r, 1001, 401);
    r = pin_guard_write_request(&cookie);
    r.remote_addr = "203.0.113.2:1234".into();
    assert_guarded_setting_write(&router, &r, 1001, 401);
    r = pin_guard_write_request(&cookie);
    r.headers[0].1 = "Firefox/100 Windows".into();
    assert_guarded_setting_write(&router, &r, 1001, 401);
    r.headers[0].1 = "Chrome/100 Android".into();
    assert_guarded_setting_write(&router, &r, 1001, 401);
    r = pin_guard_write_request(&cookie);
    assert_guarded_setting_write(&router, &r, 1001, 200);
    r.body = br#"{"ai_launch_shell":"cmd"}"#.to_vec();

    // A new auth owner has the same persisted signing configuration but none
    // of the old owner's live nonces. A signed cookie alone is insufficient.
    let restarted = super::ServiceRouter::isolated(router.config.clone(), router.paths.clone());
    assert_guarded_setting_write(&restarted, &r, 1002, 401);
    assert_guarded_setting_write(&router, &r, 1002, 200);
    let mut logout = r.clone();
    logout.path = "/api/auth/logout".into();
    let response = router.handle(&logout, 1003).response;
    assert_eq!(response.status, 200);
    assert!(response.cookies.iter().any(
        |cookie| cookie.starts_with(&format!("{PIN_COOKIE}=")) && cookie.contains("Max-Age=0")
    ));
    r.body = br#"{"ai_launch_shell":"pwsh"}"#.to_vec();
    assert_guarded_setting_write(&router, &r, 1003, 401);
    r.headers.last_mut().unwrap().1 = pin_guard_login(&router, 1004);
    assert_guarded_setting_write(&router, &r, 1004, 200);
}

#[test]
fn protected_missing_base_credentials_cannot_mutate_config_even_with_a_valid_pin() {
    let (_root, router) = pin_guard_router();
    let cookie = pin_guard_login(&router, 1000);
    let mut r = pin_guard_write_request(&cookie);
    r.query.clear();
    assert_guarded_setting_write(&router, &r, 1001, 401);
    r.method = "DELETE".into();
    r.host = "foreign.invalid".into();
    r.headers[1].1 = "https://foreign.invalid".into();
    assert_guarded_setting_write(&router, &r, 1001, 401);
    r = pin_guard_write_request(&cookie);
    assert_guarded_setting_write(&router, &r, 1001, 200);
}

#[test]
fn remote_pin_revocation_between_admission_and_dispatch_rechecks_before_write() {
    let (_root, router) = pin_guard_router();
    let cookie = pin_guard_login(&router, 1000);
    let mut r = pin_guard_write_request(&cookie);
    router.preflight(&r, 1001).unwrap();
    let mut logout = r.clone();
    logout.path = "/api/auth/logout".into();
    assert_eq!(router.handle(&logout, 1002).response.status, 200);
    assert_guarded_setting_write(&router, &r, 1003, 401);

    let issued = 1004;
    r.headers.last_mut().unwrap().1 = pin_guard_login(&router, issued);
    router.preflight(&r, issued + 12 * 60 * 60 - 1).unwrap();
    assert_guarded_setting_write(&router, &r, issued + 12 * 60 * 60, 401);
}
#[test]
fn service_pin_lockout_and_global_proxy_limit() {
    let mut limiter = super::pin::Limiter::default();
    for _ in 0..5 {
        assert_eq!(limiter.begin("ip", 1000), 0);
    }
    assert_eq!(limiter.retry_after("ip", 1000), 61);
    assert_eq!(limiter.begin("ip", 1000), 61);
    assert_eq!(limiter.begin("ip", 1060), 0);
    limiter.success("ip", false);
    assert_eq!(limiter.retry_after("ip", 1060), 0);
    let mut limiter = super::pin::Limiter::default();
    for _ in 0..30 {
        assert_eq!(limiter.begin("", 1000), 0);
    }
    assert_eq!(limiter.retry_after("", 1000), 61);
}
#[test]
fn service_remote_pin_bootstrap_and_gate_do_not_restrict_loopback() {
    let (_dir, router) = router();
    let mut r = request();
    r.path = "/api/auth/set-pin".into();
    r.body = br#"{"pin":"123456"}"#.to_vec();
    r.remote_addr = "203.0.113.1:1234".into();
    assert_eq!(router.handle(&r, 1000).response.status, 403);
    r.remote_addr = "127.0.0.1:1234".into();
    assert_eq!(router.handle(&r, 1000).response.status, 200);
    r.path = "/api/input-config".into();
    r.method = "GET".into();
    // With a PIN set, a loopback request must also prove it is on this
    // machine: Host and proxy headers pass through a relay unchanged (U09).
    assert_eq!(
        json_response(&router.handle(&r, 1000).response)["error"],
        "pin_required"
    );
    let config = router.config.snapshot().unwrap().config;
    let proof = super::pin::cli_local_proof(&config).unwrap();
    r.headers
        .push((super::pin::LOCAL_PROOF_HEADER.into(), proof.clone()));
    assert_eq!(router.handle(&r, 1000).response.status, 200);
    // A wrong proof proves nothing.
    r.headers.last_mut().unwrap().1 = "0".repeat(proof.len());
    assert_eq!(router.handle(&r, 1000).response.status, 401);
    r.headers.last_mut().unwrap().1 = proof;
    r.remote_addr = "203.0.113.1:1234".into();
    assert_eq!(
        json_response(&router.handle(&r, 1000).response)["error"],
        "pin_required"
    );
    r.path = "/api/auth/status".into();
    let value = json_response(&router.handle(&r, 1000).response);
    assert_eq!(value["authed"], false);
    assert_eq!(value["pin_enabled"], true);
}
#[test]
fn service_reauth_page_cookie_and_public_assets_policy() {
    let (_dir, router) = router();
    let mut r = request();
    r.path = "/".into();
    r.method = "GET".into();
    r.query.clear();
    r.headers.push(("Accept".into(), "text/html".into()));
    // The page holds nothing secret: it is served without the token, and an
    // old token cookie is deleted, never set (U05).
    r.headers
        .push(("Cookie".into(), format!("{TOKEN_COOKIE}=synthetic")));
    let response = router.handle(&r, 1000).response;
    assert_eq!(response.status, 200);
    let cleared: Vec<_> = response
        .cookies
        .iter()
        .filter(|cookie| cookie.starts_with(&format!("{TOKEN_COOKIE}=")))
        .collect();
    assert_eq!(cleared.len(), 1);
    assert!(
        cleared[0].starts_with(&format!("{TOKEN_COOKIE}=;")) && cleared[0].contains("Max-Age=0")
    );
    assert!(!String::from_utf8_lossy(&response.body).contains("synthetic"));
    // With a launch code the sign-in page answers, to trade it.
    r.query = "launch=0123".into();
    let response = router.handle(&r, 1000).response;
    assert_eq!(response.status, 401);
    assert!(
        !response
            .cookies
            .iter()
            .any(|cookie| cookie.contains("synthetic"))
    );
    let html = String::from_utf8(response.body).unwrap();
    assert!(html.contains("many-ai-cli-token"));
    assert!(!html.contains("__NONCE__"));
    // 戻り先が //evil や /\evil のとき、別サイトへ飛ばさず / に戻すガード（実行はできないので文面で固定する）。
    assert!(html.contains("path.charAt(1) === '/'") && html.contains("path.charAt(1) === '\\\\'"));
    // The launch code is traded once and taken out of the address bar first.
    assert!(html.contains("'/api/auth/launch'") && html.contains("params.delete('launch')"));
    // Audit N24: on this machine the page keeps the token in the tab only and
    // deletes what an earlier version left (web/tests/token-store.test.ts runs
    // this script; here the text that reaches the browser is pinned).
    assert!(
        html.contains("sessionStorage.setItem('many-ai-cli-token', token)")
            && html.contains("localStorage.removeItem('many-ai-cli-token')")
            && html.contains("id=\"failed-here\"")
    );
    assert!(response.headers["Content-Security-Policy"].contains("nonce-"));
    r.path = "/app.js".into();
    r.host = "evil.invalid".into();
    let response = router.handle(&r, 1000).response;
    assert_eq!(response.status, 200);
    assert!(response.headers["Content-Type"].contains("javascript"));
    r.path = "/api/notify-generate-topic".into();
    assert_eq!(router.handle(&r, 1000).response.status, 401);
}
#[test]
fn service_unimplemented_operations_never_report_success() {
    let (_dir, router) = router();
    let mut r = request();
    r.path = "/api/routines".into();
    r.method = "GET".into();
    assert_eq!(router.handle(&r, 1000).response.status, 501);
}

#[test]
fn service_pin_login_ignores_set_pin_fields_as_unknown() {
    let mut cfg = config();
    cfg.remote_pin_hash = bcrypt::hash("123456", 4).unwrap();
    cfg.auth_cookie_secret = "synthetic-secret".into();
    let auth = super::pin::AuthService::default();
    let mut r = request();
    r.body = br#"{"pin":"123456","clear":"unknown-to-login"}"#.to_vec();
    assert_eq!(auth.login(&r, &cfg, 1000).status, 200);
}

#[test]
fn service_query_ignores_go_invalid_pairs_before_header_fallback() {
    let mut r = request();
    r.headers
        .push(("Authorization".into(), "Bearer synthetic".into()));
    for query in [
        "token=bad;pair",
        "token=%ZZ",
        "ignored=bad;pair&token=synthetic",
    ] {
        r.query = query.into();
        assert_eq!(request_token(&r), "synthetic", "{query}");
    }
    // The token cookie of an earlier version is not read (U05).
    r.headers = vec![("Cookie".into(), format!("{TOKEN_COOKIE}=synthetic"))];
    r.query = "token=bad;pair".into();
    assert_eq!(request_token(&r), "");
}

#[test]
fn service_production_uses_actual_bound_port_for_host_origin_and_rotation_url() {
    for (configured, bound) in [(48888, 48888), (48888, 48889)] {
        let dir = tempfile::tempdir().unwrap();
        let paths = crate::config::RuntimePaths::production(dir.path()).unwrap();
        assert_eq!(paths.port(), 47777);
        let mut cfg = config();
        cfg.hub.port = configured;
        let store =
            std::sync::Arc::new(crate::config::ConfigStore::new(paths.clone(), cfg).unwrap());
        let router = super::ServiceRouter::isolated_at_port(store, paths, bound).unwrap();
        let mut r = request();
        r.path = "/api/input-config".into();
        r.method = "GET".into();
        r.host = format!("127.0.0.1:{bound}");
        assert_eq!(router.handle(&r, 1000).response.status, 200);
        r.host = "127.0.0.1:47777".into();
        assert_eq!(router.handle(&r, 1000).response.status, 403);
        r.host = format!("127.0.0.1:{bound}");
        r.method = "POST".into();
        r.body = br#"{"deferred_enter_ms":0}"#.to_vec();
        r.headers
            .push(("Origin".into(), format!("http://127.0.0.1:{bound}")));
        assert_eq!(router.handle(&r, 1000).response.status, 200);
        r.headers[0].1 = "http://127.0.0.1:47777".into();
        assert_eq!(router.handle(&r, 1000).response.status, 403);
        r.headers.clear();
        let rotated = router.auth.rotate(&r, &router.config, 1000).unwrap();
        // The new token comes back in the body only: no address that carries it
        // (audit C03).
        let body = json_response(&rotated);
        assert_eq!(body["token"].as_str().map(str::len), Some(64));
        assert!(body.get("hub_url").is_none());
        assert!(!String::from_utf8_lossy(&rotated.body).contains("?token="));
    }
}
#[test]
fn service_trial_bound_port_must_preserve_explicit_isolation() {
    let (_dir, router) = router();
    assert!(
        super::ServiceRouter::isolated_at_port(
            router.config.clone(),
            router.paths.clone(),
            router.paths.port() + 1
        )
        .is_err()
    );
    assert!(
        super::ServiceRouter::isolated_at_port(router.config.clone(), router.paths.clone(), 0)
            .is_err()
    );
}

#[test]
fn service_pin_fractional_lockout_does_not_unlock_or_round_early() {
    use std::time::Duration;
    let start = UNIX_EPOCH + Duration::new(1000, 900_000_000);
    let mut limiter = super::pin::Limiter::default();
    for _ in 0..5 {
        assert_eq!(limiter.begin_at("ip", start), 0);
    }
    assert_eq!(limiter.retry_after_at("ip", start), 61);
    assert_eq!(
        limiter.retry_after_at("ip", start + Duration::from_millis(100)),
        60
    );
    assert_eq!(
        limiter.begin_at("ip", start + Duration::from_millis(59_999)),
        1
    );
    assert_eq!(limiter.begin_at("ip", start + Duration::from_secs(60)), 0);
    let auth = super::pin::AuthService::default();
    let mut cfg = config();
    cfg.remote_pin_hash = bcrypt::hash("123456", 4).unwrap();
    cfg.auth_cookie_secret = "synthetic-secret".into();
    let mut r = request();
    r.remote_addr = "203.0.113.1:5000".into();
    r.body = br#"{"pin":"654321"}"#.to_vec();
    for _ in 0..4 {
        assert_eq!(auth.login_at(&r, &cfg, start).status, 401);
    }
    assert_eq!(auth.login_at(&r, &cfg, start).status, 429);
    let status = json_response(&auth.status_at(&r, &cfg, start + Duration::from_millis(100)));
    assert_eq!(status["retry_after"], 60);
    assert_eq!(
        auth.login_at(&r, &cfg, start + Duration::from_millis(59_999))
            .status,
        429
    );
    assert_eq!(
        auth.login_at(&r, &cfg, start + Duration::from_secs(60))
            .status,
        401
    );
}

#[test]
fn audit_u08_unidentified_remote_pin_attempts_share_a_staged_lock() {
    use std::time::Duration;
    let auth = super::pin::AuthService::default();
    let mut cfg = config();
    cfg.remote_pin_hash = bcrypt::hash("123456", 4).unwrap();
    cfg.auth_cookie_secret = "synthetic-secret".into();
    // A proxy that forwards for the client but names no Tailscale user.
    let mut r = request();
    r.headers
        .push(("X-Forwarded-For".into(), "198.51.100.7".into()));
    r.body = br#"{"pin":"654321"}"#.to_vec();
    let mut other = r.clone();
    other.headers = vec![("X-Forwarded-For".into(), "198.51.100.8".into())];
    let mut at = UNIX_EPOCH + Duration::from_secs(1_000);
    for lock in [60, 300, 1800] {
        for _ in 0..4 {
            assert_eq!(auth.login_at(&r, &cfg, at).status, 401);
        }
        assert_eq!(auth.login_at(&r, &cfg, at).status, 429);
        let status = json_response(&auth.status_at(&r, &cfg, at + Duration::from_secs(1)));
        assert_eq!(status["retry_after"], lock);
        // Another unidentified client is behind the same lock.
        assert_eq!(auth.login_at(&other, &cfg, at).status, 429);
        at = at + Duration::from_secs(lock);
    }
    // A Tailscale user keeps a lock of their own.
    let mut named = r.clone();
    named.headers.push((
        "Tailscale-User-Login".into(),
        "synthetic-tailnet-user".into(),
    ));
    named
        .headers
        .push(("X-Forwarded-Proto".into(), "https".into()));
    // `tailscaled` is the one that set the name (the transport checked who
    // opened the connection). Without that, the name counts for nothing
    // (audit C06).
    named.headers.push((TAILSCALE_PEER_MARK.into(), "1".into()));
    assert_eq!(auth.login_at(&named, &cfg, at).status, 401);
}

// A connection that went out of this machine and back through the proxy
// carries the machine owner's login: it names nobody who connected (C06).
#[test]
fn audit_c06_a_login_on_a_connection_from_this_machine_names_nobody() {
    let mut r = request();
    r.headers.extend([
        ("X-Forwarded-Proto".to_string(), "https".to_string()),
        ("X-Forwarded-For".to_string(), "198.51.100.9".to_string()),
        (TAILSCALE_PEER_MARK.to_string(), "1".to_string()),
        (
            "Tailscale-User-Login".to_string(),
            "owner@example.com".to_string(),
        ),
    ]);
    let own = "198.51.100.9".parse::<std::net::IpAddr>().unwrap();
    assert_eq!(
        verified_tailscale_login_with(&r, |_| false).as_deref(),
        Some("owner@example.com")
    );
    assert_eq!(verified_tailscale_login_with(&r, |ip| ip == own), None);
    for bad in [
        "127.0.0.1",
        "0.0.0.0",
        "::1",
        "not-an-ip",
        "198.51.100.1, 198.51.100.2",
    ] {
        let mut b = r.clone();
        for (k, v) in &mut b.headers {
            if k == "X-Forwarded-For" {
                *v = bad.into();
            }
        }
        assert_eq!(verified_tailscale_login_with(&b, |_| false), None, "{bad}");
    }
    let mut missing = r.clone();
    missing.headers.retain(|(k, _)| k != "X-Forwarded-For");
    assert_eq!(verified_tailscale_login_with(&missing, |_| false), None);
}

// With userspace networking this machine's own tailnet address is on no
// interface. A request another local user loops back through tailscaled names
// that address as its client and carries the machine owner's login: the PIN's
// rate limit, device binding and lock notification take it for nobody, by the
// same check as the token-less sign-in (audit 2026-12-18 M5).
#[test]
fn a_login_looped_back_from_the_own_tailnet_address_names_nobody_for_the_pin() {
    let mut r = request();
    r.headers.extend([
        ("X-Forwarded-Proto".to_string(), "https".to_string()),
        ("X-Forwarded-For".to_string(), "198.51.100.9".to_string()),
        (TAILSCALE_PEER_MARK.to_string(), "1".to_string()),
        (
            "Tailscale-User-Login".to_string(),
            "owner@example.com".to_string(),
        ),
    ]);
    let mut anonymous = r.clone();
    anonymous
        .headers
        .retain(|(k, _)| k != "Tailscale-User-Login");
    let own = "198.51.100.9".parse::<std::net::IpAddr>().unwrap();
    {
        // Another device's address: the login stands for a person.
        let _tailnet = crate::process::listener::tailnet_for_test(vec![]);
        assert_eq!(
            verified_tailscale_login(&r).as_deref(),
            Some("owner@example.com")
        );
        assert_ne!(
            super::pin::device_hash(&r),
            super::pin::device_hash(&anonymous)
        );
    }
    let _tailnet = crate::process::listener::tailnet_for_test(vec![own]);
    assert_eq!(verified_tailscale_login(&r), None);
    assert_eq!(
        super::pin::device_hash(&r),
        super::pin::device_hash(&anonymous)
    );
}

// Audit C02: a read-only asset ticket opens asset routes only; it does not buy
// the dashboard's signed cookie.
#[test]
fn audit_c02_an_asset_ticket_does_not_buy_the_ui_cookie() {
    let auth = super::pin::AuthService::default();
    let mut cfg = config();
    cfg.auth_cookie_secret = "synthetic-secret".into();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let ticket = asset_ticket(&cfg.token, now);
    let mut r = request();
    r.method = "GET".into();
    r.path = "/api/avatar".into();
    r.query = format!("ticket={ticket}");
    assert!(token_or_trusted(&r, &cfg));
    assert!(auth.renew_ui_cookie(&r, &cfg, 1000).is_none());
    r.query = "token=synthetic".into();
    assert!(auth.renew_ui_cookie(&r, &cfg, 1000).is_some());
}

// Followups stage 0: the UI cookie is signed with a key that lives only in this
// Hub's memory, and the Hub remembers each cookie it handed out. Reading
// `config.yaml` is not enough to make one, a restart ends them, and a request
// let in without the token (a trusted source) gets none.
#[test]
fn stage0_the_ui_cookie_cannot_be_made_without_asking_this_hub() {
    use super::pin::{AuthService, UI_ORIGIN_COOKIE, signed};
    let auth = AuthService::default();
    let mut cfg = config();
    cfg.auth_cookie_secret = "synthetic-secret".into();
    let now = 1_000;
    let mut r = request();
    r.method = "GET".into();
    r.path = "/api/auth/status".into();
    let cookie_header = |value: &str| {
        let mut with = r.clone();
        with.headers.push(("Cookie".into(), value.into()));
        with
    };
    let issued = auth.issue_ui_cookie(&r, &cfg, now).unwrap();
    let pair = issued.split(';').next().unwrap().trim().to_owned();
    assert!(pair.starts_with(UI_ORIGIN_COOKIE));
    assert!(auth.valid_ui_cookie(&cookie_header(&pair), &cfg, now));
    assert!(
        auth.renew_ui_cookie(&cookie_header(&pair), &cfg, now)
            .is_none()
    );
    // Signed offline with the secret in config.yaml, for a nonce never issued.
    let forged = format!(
        "{UI_ORIGIN_COOKIE}={}",
        signed(
            "synthetic-secret",
            &format!("{}.{}", now + 600, "a".repeat(32)),
            "ui-origin-v1:"
        )
    );
    assert!(!auth.valid_ui_cookie(&cookie_header(&forged), &cfg, now));
    // Signed with this Hub's own key, but never handed out: refused.
    let unissued = format!(
        "{UI_ORIGIN_COOKIE}={}",
        auth.sign_ui_payload_for_test(&format!("{}.{}", now + 600, "b".repeat(32)))
    );
    assert!(!auth.valid_ui_cookie(&cookie_header(&unissued), &cfg, now));
    // A Hub that started again knows neither the key nor the cookie.
    assert!(!AuthService::default().valid_ui_cookie(&cookie_header(&pair), &cfg, now));
    // It expires with its date.
    assert!(!auth.valid_ui_cookie(&cookie_header(&pair), &cfg, now + 86_400));
    // Let in without the token: no cookie, issued or renewed.
    cfg.hub.allow_loopback_without_token = true;
    let mut trusted = r.clone();
    trusted.query.clear();
    assert!(token_or_trusted(&trusted, &cfg));
    assert!(auth.issue_ui_cookie(&trusted, &cfg, now).is_none());
    assert!(auth.renew_ui_cookie(&trusted, &cfg, now).is_none());
}

#[test]
fn audit_c06_an_unverified_tailscale_login_names_nobody() {
    use std::time::Duration;
    let mut cfg = config();
    cfg.remote_pin_hash = bcrypt::hash("123456", 4).unwrap();
    cfg.auth_cookie_secret = "synthetic-secret".into();
    let mut proxied = request();
    proxied
        .headers
        .push(("X-Forwarded-For".into(), "198.51.100.7".into()));
    proxied
        .headers
        .push(("X-Forwarded-Proto".into(), "https".into()));
    proxied.body = br#"{"pin":"654321"}"#.to_vec();
    let with_login = |login: &str, verified: bool| {
        let mut r = proxied.clone();
        r.headers
            .push(("Tailscale-User-Login".into(), login.into()));
        if verified {
            r.headers.push((TAILSCALE_PEER_MARK.into(), "1".into()));
        }
        r
    };

    // 1. A local program that changes the name on every attempt stays in one
    //    lock: the fifth wrong PIN locks, not the thirtieth.
    let auth = super::pin::AuthService::default();
    let at = UNIX_EPOCH + Duration::from_secs(1_000);
    for i in 0..4 {
        let forged = with_login(&format!("forged{i}@example.com"), false);
        assert_eq!(auth.login_at(&forged, &cfg, at).status, 401);
    }
    let forged = with_login("forged4@example.com", false);
    assert_eq!(auth.login_at(&forged, &cfg, at).status, 429);
    // The lock-out notice does not carry the forged name.
    let alerts = auth.take_lockout_alerts();
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].source, "a client through the local proxy");

    // 2. A name that `tailscaled` set keeps its own lock and is reported by
    //    name.
    let auth = super::pin::AuthService::default();
    for _ in 0..4 {
        assert_eq!(
            auth.login_at(&with_login("owner@example.com", true), &cfg, at)
                .status,
            401
        );
    }
    assert_eq!(
        auth.login_at(&with_login("owner@example.com", true), &cfg, at)
            .status,
        429
    );
    assert_eq!(
        auth.take_lockout_alerts()[0].source,
        "Tailscale user owner@example.com"
    );
    assert_eq!(
        auth.login_at(&with_login("other@example.com", true), &cfg, at)
            .status,
        401
    );

    // 3. A PIN session issued to a verified Tailscale device is not honoured
    //    from a request that only sends the same header.
    let auth = super::pin::AuthService::default();
    let mut right = with_login("owner@example.com", true);
    right.body = br#"{"pin":"123456"}"#.to_vec();
    let login = auth.login_at(&right, &cfg, at);
    assert_eq!(login.status, 200);
    let cookie = login.cookies[0].split(';').next().unwrap().to_owned();
    let mut verified = with_login("owner@example.com", true);
    verified.headers.push(("Cookie".into(), cookie.clone()));
    assert!(auth.has_valid_pin(&verified, &cfg, 1_001));
    let mut forged = with_login("owner@example.com", false);
    forged.headers.push(("Cookie".into(), cookie));
    assert!(!auth.has_valid_pin(&forged, &cfg, 1_001));
}

#[test]
fn audit_u08_a_pin_lock_that_starts_is_reported_once() {
    use std::time::Duration;
    let auth = super::pin::AuthService::default();
    let mut cfg = config();
    cfg.remote_pin_hash = bcrypt::hash("123456", 4).unwrap();
    cfg.auth_cookie_secret = "synthetic-secret".into();
    let mut r = request();
    r.remote_addr = "203.0.113.9:5000".into();
    r.headers.push((
        "User-Agent".into(),
        "Mozilla/5.0 (Windows NT 10.0) Chrome/1".into(),
    ));
    r.body = br#"{"pin":"654321"}"#.to_vec();
    let at = UNIX_EPOCH + Duration::from_secs(1_000);
    for _ in 0..4 {
        assert_eq!(auth.login_at(&r, &cfg, at).status, 401);
        assert!(auth.take_lockout_alerts().is_empty());
    }
    assert_eq!(auth.login_at(&r, &cfg, at).status, 429);
    assert_eq!(
        auth.take_lockout_alerts(),
        vec![super::pin::LockoutAlert {
            source: "203.0.113.9".into(),
            device: "chrome/windows".into(),
            seconds: 60,
            global: false,
        }]
    );
    // Attempts refused while locked do not report it again.
    assert_eq!(auth.login_at(&r, &cfg, at).status, 429);
    assert!(auth.take_lockout_alerts().is_empty());

    // The right PIN on the attempt that reaches the limit leaves no lock.
    let fresh = super::pin::AuthService::default();
    for _ in 0..4 {
        assert_eq!(fresh.login_at(&r, &cfg, at).status, 401);
    }
    let mut right = r.clone();
    right.body = br#"{"pin":"123456"}"#.to_vec();
    assert_eq!(fresh.login_at(&right, &cfg, at).status, 200);
    assert!(fresh.take_lockout_alerts().is_empty());
}

/// Audit U1-B2: a right PIN is not a failed attempt, so it does not count
/// toward the lock that covers every client, nor start it.
#[test]
fn audit_u1_b2_right_pins_never_start_the_global_lock() {
    use std::time::Duration;
    let auth = super::pin::AuthService::default();
    let mut cfg = config();
    cfg.remote_pin_hash = bcrypt::hash("123456", 4).unwrap();
    cfg.auth_cookie_secret = "synthetic-secret".into();
    let at = UNIX_EPOCH + Duration::from_secs(1_000);
    let from = |n: u32, pin: &str| {
        let mut r = request();
        r.remote_addr = format!("203.0.113.{n}:5000");
        r.body = format!(r#"{{"pin":"{pin}"}}"#).into_bytes();
        r
    };
    for n in 0..40 {
        assert_eq!(
            auth.login_at(&from(n, "123456"), &cfg, at).status,
            200,
            "login {n}"
        );
    }
    assert!(auth.take_lockout_alerts().is_empty());
    assert_eq!(auth.login_at(&from(100, "654321"), &cfg, at).status, 401);
    // 28 more wrong attempts make 29 failures: the right PIN on what would be
    // the 30th attempt does not start the lock either.
    for n in 101..129 {
        assert_eq!(auth.login_at(&from(n, "654321"), &cfg, at).status, 401);
    }
    assert_eq!(auth.login_at(&from(130, "123456"), &cfg, at).status, 200);
    assert!(auth.take_lockout_alerts().is_empty());
    // The next wrong attempt is the 30th failure, and that one does lock.
    assert_eq!(auth.login_at(&from(131, "654321"), &cfg, at).status, 429);
    let alerts = auth.take_lockout_alerts();
    assert_eq!(alerts.len(), 1);
    assert!(alerts[0].global);
}

#[test]
fn audit_u04_a_launch_code_opens_the_dashboard_once_for_this_user_only() {
    let (_dir, router) = router();
    let mut cfg = config();
    cfg.token = "synthetic-launch-token".into();
    let launch = |code: &str, remote: &str, own: bool, now: i64| {
        let mut r = request();
        r.path = "/api/auth/launch".into();
        r.remote_addr = remote.into();
        r.body = format!(r#"{{"code":"{code}"}}"#).into_bytes();
        router.auth.launch_for_test(&r, &cfg, now, own)
    };
    let code = router.auth.mint_launch_code(1000).unwrap();
    assert_eq!(code.len(), 32);
    // Another OS user's connection spends the code and gets nothing.
    assert_eq!(launch(&code, "127.0.0.1:50000", false, 1000).status, 401);
    assert_eq!(launch(&code, "127.0.0.1:50000", true, 1000).status, 401);
    // This user's connection gets the token, once.
    let code = router.auth.mint_launch_code(1000).unwrap();
    let response = launch(&code, "127.0.0.1:50001", true, 1010);
    assert_eq!(response.status, 200);
    assert_eq!(json_response(&response)["token"], "synthetic-launch-token");
    assert!(response.cookies.is_empty());
    assert_eq!(launch(&code, "127.0.0.1:50001", true, 1010).status, 401);
    // A minute later the code is gone.
    let code = router.auth.mint_launch_code(1000).unwrap();
    assert_eq!(launch(&code, "127.0.0.1:50002", true, 1060).status, 401);
    // From another machine, or addressed by another name, it is refused.
    let code = router.auth.mint_launch_code(1000).unwrap();
    assert_eq!(launch(&code, "203.0.113.5:50003", true, 1000).status, 401);
    let code = router.auth.mint_launch_code(1000).unwrap();
    assert_eq!(launch("wrong", "127.0.0.1:50004", true, 1000).status, 401);
    assert_eq!(launch(&code, "127.0.0.1:50004", true, 1000).status, 200);

    // Codes are issued only to a local client that holds the token.
    let mut r = request();
    r.path = "/api/auth/launch-code".into();
    let response = router.handle(&r, 1000).response;
    assert_eq!(response.status, 200);
    assert_eq!(json_response(&response)["expires_in"], 60);
    r.remote_addr = "203.0.113.5:4000".into();
    assert_ne!(router.handle(&r, 1000).response.status, 200);
    let mut r = request();
    r.path = "/api/auth/launch-code".into();
    r.query.clear();
    assert_eq!(router.handle(&r, 1000).response.status, 401);
}

#[test]
fn audit_n28_a_launch_from_elsewhere_is_answered_before_its_body_is_read() {
    let (_dir, router) = router();
    let mut launch = request();
    launch.path = "/api/auth/launch".into();
    launch.query.clear();
    // On this machine the route is open without a token: the code stands in.
    assert!(router.preflight(&launch, 1000).is_ok());
    // From elsewhere the answer is the handler's refusal, given at once.
    let mut remote = launch.clone();
    remote
        .headers
        .push(("X-Forwarded-For".into(), "203.0.113.9".into()));
    let refused = router.preflight(&remote, 1000).unwrap_err();
    assert_eq!(refused.status, 401);
    assert_eq!(json_response(&refused)["error"], "launch_refused");
}
#[test]
fn audit_u09_a_browser_the_hub_opened_counts_as_local_for_the_pin() {
    let mut cfg = config();
    cfg.remote_pin_hash = bcrypt::hash("123456", 4).unwrap();
    cfg.auth_cookie_secret = "synthetic-secret".into();
    let auth = super::pin::AuthService::default();
    let mut page = request();
    page.path = "/api/input-config".into();
    page.method = "GET".into();
    // A loopback request that proves nothing needs the PIN.
    assert!(auth.treated_remote(&page, &cfg, 1000));
    assert_eq!(
        auth.guard(&page, &cfg, 48888, &["GET"], 1000)
            .unwrap_err()
            .status,
        401
    );
    // The browser that redeems a launch code gets the local cookie.
    let code = auth.mint_launch_code(1000).unwrap();
    let mut launch = request();
    launch.path = "/api/auth/launch".into();
    launch.body = format!(r#"{{"code":"{code}"}}"#).into_bytes();
    let response = auth.launch_for_test(&launch, &cfg, 1000, true);
    assert_eq!(response.status, 200);
    let cookie = response
        .cookies
        .iter()
        .find(|cookie| cookie.starts_with(&format!("{}=", super::pin::LOCAL_COOKIE)))
        .unwrap();
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"));
    let pair = cookie.split(';').next().unwrap().to_owned();
    page.headers.push(("Cookie".into(), pair.clone()));
    assert!(!auth.treated_remote(&page, &cfg, 1000));
    assert!(auth.guard(&page, &cfg, 48888, &["GET"], 1000).is_ok());
    // It does not make a proxied request local, nor outlive its 7 days,
    // nor survive a new cookie secret (revoking all access).
    let mut proxied = page.clone();
    proxied
        .headers
        .push(("X-Forwarded-For".into(), "203.0.113.9".into()));
    assert!(auth.treated_remote(&proxied, &cfg, 1000));
    assert!(!auth.treated_remote(&page, &cfg, 1000 + 7 * 24 * 60 * 60 - 1));
    assert!(auth.treated_remote(&page, &cfg, 1000 + 7 * 24 * 60 * 60));
    let rotated = Config {
        auth_cookie_secret: "rotated-secret".into(),
        ..cfg.clone()
    };
    assert!(auth.treated_remote(&page, &rotated, 1000));
    // Without a PIN nothing changes for loopback.
    let open = config();
    let mut plain = request();
    plain.path = "/api/input-config".into();
    assert!(!auth.treated_remote(&plain, &open, 1000));
}

/// A browser the Hub opened: the request it sends, with its local cookie.
fn opened_browser(auth: &super::pin::AuthService, cfg: &Config, now: i64) -> Request {
    let code = auth.mint_launch_code(now).unwrap();
    let mut launch = request();
    launch.path = "/api/auth/launch".into();
    launch.body = format!(r#"{{"code":"{code}"}}"#).into_bytes();
    let response = auth.launch_for_test(&launch, cfg, now, true);
    assert_eq!(response.status, 200);
    let pair = response
        .cookies
        .iter()
        .find(|cookie| cookie.starts_with(&format!("{}=", super::pin::LOCAL_COOKIE)))
        .and_then(|cookie| cookie.split(';').next())
        .unwrap()
        .to_owned();
    let mut page = request();
    page.path = "/api/input-config".into();
    page.method = "GET".into();
    page.headers.push(("Cookie".into(), pair));
    page
}

#[test]
fn audit_n25_the_local_cookie_counts_only_while_the_hub_remembers_handing_it_out() {
    let mut cfg = config();
    cfg.remote_pin_hash = bcrypt::hash("123456", 4).unwrap();
    cfg.auth_cookie_secret = "synthetic-secret".into();
    let auth = super::pin::AuthService::default();
    let page = opened_browser(&auth, &cfg, 1000);
    assert!(!auth.treated_remote(&page, &cfg, 1000));
    // The same cookie from a browser that looks different is not the one the
    // Hub opened.
    let mut other = page.clone();
    other.headers.push((
        "User-Agent".into(),
        "Mozilla/5.0 (X11; Linux x86_64) Firefox/130.0".into(),
    ));
    assert!(auth.treated_remote(&other, &cfg, 1000));
    // A Hub that was restarted remembers no cookie, however well signed.
    let restarted = super::pin::AuthService::default();
    assert!(restarted.treated_remote(&page, &cfg, 1000));
    // Logging out ends it, and tells the browser to drop the cookie.
    let response = auth.logout(&page, &cfg);
    assert!(response.cookies.iter().any(|cookie| {
        cookie.starts_with(&format!("{}=;", super::pin::LOCAL_COOKIE))
            && cookie.contains("Max-Age=0")
    }));
    assert!(auth.treated_remote(&page, &cfg, 1000));
    assert_eq!(
        auth.guard(&page, &cfg, 48888, &["GET"], 1000)
            .unwrap_err()
            .status,
        401
    );
    // Another browser's cookie is not touched by that logout.
    let second = opened_browser(&auth, &cfg, 1000);
    let third = opened_browser(&auth, &cfg, 1000);
    auth.logout(&second, &cfg);
    assert!(auth.treated_remote(&second, &cfg, 1000));
    assert!(!auth.treated_remote(&third, &cfg, 1000));
}

#[test]
fn audit_n25_changing_or_clearing_the_pin_ends_every_local_cookie() {
    for body in [r#"{"pin":"654321"}"#, r#"{"clear":true}"#] {
        let dir = tempfile::tempdir().unwrap();
        let trial = dir.path().join("trial");
        std::fs::create_dir(&trial).unwrap();
        let paths =
            crate::config::RuntimePaths::trial(&trial, 48888, &dir.path().join("installed"))
                .unwrap();
        let mut cfg = config();
        cfg.remote_pin_hash = bcrypt::hash("123456", 4).unwrap();
        cfg.auth_cookie_secret = "synthetic-secret".into();
        let store = crate::config::ConfigStore::new(paths, cfg.clone()).unwrap();
        let auth = super::pin::AuthService::default();
        let page = opened_browser(&auth, &cfg, 1000);
        let bystander = opened_browser(&auth, &cfg, 1000);
        let mut change = page.clone();
        change.method = "POST".into();
        change.path = "/api/auth/set-pin".into();
        change.body = body.as_bytes().to_vec();
        assert_eq!(auth.set_pin(&change, &store, 1000).status, 200, "{body}");
        // Judged against a config that still asks for a PIN: neither cookie
        // counts any more (the secret did not change, only the Hub's memory).
        assert!(auth.treated_remote(&page, &cfg, 1000), "{body}");
        assert!(auth.treated_remote(&bystander, &cfg, 1000), "{body}");
    }
}
#[test]
fn audit_u05_an_asset_ticket_reads_media_only_and_ends_with_the_token() {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let cfg = config();
    let ticket = asset_ticket(&cfg.token, now);
    let mut r = request();
    r.query = format!("ticket={ticket}&path=x");
    r.method = "GET".into();
    for path in [
        "/api/files-asset",
        "/api/files-download",
        "/api/avatar",
        "/api/user-prefs/notify-sound-custom",
        "/api/memo-images/a.png",
        "/api/provider-icons/claude",
    ] {
        r.path = path.into();
        assert!(token_or_trusted(&r, &cfg), "{path}");
    }
    // It opens no other route, and does not write.
    r.path = "/api/files-content".into();
    assert!(!token_or_trusted(&r, &cfg));
    r.path = "/api/asset-ticket".into();
    assert!(!token_or_trusted(&r, &cfg));
    r.path = "/api/files-asset".into();
    r.method = "POST".into();
    assert!(!token_or_trusted(&r, &cfg));
    r.method = "GET".into();
    // A rotated token, an expired or a forged ticket is refused.
    let rotated = Config {
        token: "rotated".into(),
        ..config()
    };
    assert!(!token_or_trusted(&r, &rotated));
    assert!(!valid_asset_ticket(
        &ticket,
        &cfg.token,
        now + ASSET_TICKET_TTL
    ));
    let forged = format!("{}.{}", now + 60, "0".repeat(64));
    assert!(!valid_asset_ticket(&forged, &cfg.token, now));
    let far = asset_ticket(&cfg.token, now + ASSET_TICKET_TTL);
    assert!(!valid_asset_ticket(&far, &cfg.token, now));
    // Only a token holder is given a ticket.
    let (_dir, router) = router();
    let mut r = request();
    r.path = "/api/asset-ticket".into();
    r.method = "GET".into();
    let response = router.handle(&r, 1000).response;
    assert_eq!(response.status, 200);
    let given = json_response(&response)["ticket"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(valid_asset_ticket(&given, "synthetic", 1000));
    r.query = format!("ticket={given}");
    assert_eq!(router.handle(&r, 1000).response.status, 401);
}

#[test]
fn audit_u04_the_dashboard_trades_a_launch_code_on_the_sign_in_page() {
    let (_dir, router) = router();
    let mut r = request();
    r.path = "/".into();
    r.method = "GET".into();
    r.headers.push(("Accept".into(), "text/html".into()));
    // Even a signed-in browser trades the code, so the token it keeps is
    // the one the code stands for.
    r.query = "token=synthetic&launch=0123".into();
    let response = router.handle(&r, 1000).response;
    assert_eq!(response.status, 401);
    assert!(
        String::from_utf8(response.body)
            .unwrap()
            .contains("/api/auth/launch")
    );
    // The launch route itself needs no token, but still the Host and Origin.
    let mut r = request();
    r.path = "/api/auth/launch".into();
    r.query.clear();
    r.body = br#"{"code":"0123"}"#.to_vec();
    assert_eq!(router.handle(&r, 1000).response.status, 401);
    r.host = "evil.invalid".into();
    assert_eq!(router.handle(&r, 1000).response.status, 403);
    let mut r = request();
    r.path = "/api/auth/launch".into();
    r.headers
        .push(("Origin".into(), "http://evil.invalid".into()));
    assert_eq!(router.handle(&r, 1000).response.status, 403);
}

#[test]
fn audit_u08_the_global_pin_lock_is_reported_as_global() {
    let mut limiter = super::pin::Limiter::default();
    for i in 0..30 {
        assert_eq!(limiter.begin(&format!("key-{i}"), 1000), 0);
    }
    assert_eq!(
        limiter.take_started(),
        vec![super::pin::Lockout {
            seconds: 60,
            global: true,
        }]
    );
    assert!(limiter.take_started().is_empty());
}

#[test]
fn audit_u08_pin_attempts_per_day_stay_low_for_one_key_and_for_new_keys() {
    // One unidentified key, tried whenever it is not locked for 24 hours.
    let mut limiter = super::pin::Limiter::default();
    let mut tries = 0;
    for now in 0..86_400 {
        if limiter.retry_after("remote:anon", now) == 0 && limiter.begin("remote:anon", now) == 0 {
            tries += 1;
        }
    }
    assert!(tries <= 330, "{tries} attempts in a day");
    // A new key for every attempt only meets the global counter, which is
    // staged as well: 30 attempts, then 60, 300 and 1800 seconds.
    let mut limiter = super::pin::Limiter::default();
    let mut lock_lengths = Vec::new();
    let mut now = 0;
    let mut key = 0;
    while lock_lengths.len() < 4 {
        key += 1;
        assert_eq!(limiter.begin(&format!("key-{key}"), now), 0);
        let retry = limiter.retry_after("", now);
        if retry > 0 {
            lock_lengths.push(retry - 1);
            now += retry - 1;
        }
    }
    assert_eq!(lock_lengths, [60, 300, 1800, 1800]);
    // An hour without attempts starts the global steps again.
    for _ in 0..29 {
        key += 1;
        assert_eq!(limiter.begin(&format!("key-{key}"), now + 3_601), 0);
    }
    assert_eq!(limiter.begin("key-last", now + 3_601), 0);
    assert_eq!(limiter.retry_after("", now + 3_601), 61);
}

/// The request `tailscale serve` forwards for a listed owner's device.
fn tailscale_request(login: &str) -> Request {
    let mut r = request();
    r.path = "/api/auth/tailscale".into();
    r.query.clear();
    // What the dashboard's own fetch looks like from another device, behind
    // the proxy: same-origin Fetch Metadata and the origin it addressed.
    r.headers.extend([
        ("X-Forwarded-Proto".to_string(), "https".to_string()),
        ("X-Forwarded-For".to_string(), "198.51.100.2".to_string()),
        (
            "X-Forwarded-Host".to_string(),
            "device.example.ts.net".to_string(),
        ),
        ("Sec-Fetch-Site".to_string(), "same-origin".to_string()),
        (
            "Origin".to_string(),
            "https://device.example.ts.net".to_string(),
        ),
        ("Tailscale-User-Login".to_string(), login.to_string()),
    ]);
    r
}
fn tailscale_config() -> Config {
    let mut cfg = config();
    cfg.token = "synthetic-tailscale-token".into();
    cfg.hub.tailscale_logins = vec!["owner@example.com".into()];
    cfg.hub.allowed_hosts = vec!["device.example.ts.net".into()];
    cfg
}
/// This machine's own tailnet address, for the "came back from here" case.
const THIS_MACHINE: [std::net::IpAddr; 1] = [std::net::IpAddr::V4(std::net::Ipv4Addr::new(
    198, 51, 100, 9,
))];

#[test]
fn tailscale_sign_in_hands_the_token_only_to_a_listed_login_through_root_https() {
    let (_dir, router) = router();
    let cfg = tailscale_config();
    let ok = router.auth.tailscale_for_test(
        &tailscale_request("Owner@Example.com"),
        &cfg,
        48888,
        true,
        &THIS_MACHINE,
    );
    assert_eq!(ok.status, 200);
    assert_eq!(json_response(&ok)["token"], "synthetic-tailscale-token");
    assert!(ok.cookies.is_empty());
    assert_eq!(
        ok.headers.get("Cache-Control").map(String::as_str),
        Some("no-store")
    );

    let refused = |r: &Request, cfg: &Config, root: bool| {
        let response = router
            .auth
            .tailscale_for_test(r, cfg, 48888, root, &THIS_MACHINE);
        assert_eq!(response.status, 401);
        assert!(!String::from_utf8_lossy(&response.body).contains("synthetic-tailscale-token"));
    };
    // Off unless logins are listed, and never without a token to hand out.
    let mut off = tailscale_config();
    off.hub.tailscale_logins.clear();
    refused(&tailscale_request("owner@example.com"), &off, true);
    let mut empty = tailscale_config();
    empty.token.clear();
    refused(&tailscale_request("owner@example.com"), &empty, true);
    // Another local user who sends the same headers is not root.
    refused(&tailscale_request("owner@example.com"), &cfg, false);
    // A login that is not listed, or none (tagged devices, Funnel).
    refused(&tailscale_request("someone@example.com"), &cfg, true);
    refused(&tailscale_request(""), &cfg, true);
    let mut none = tailscale_request("owner@example.com");
    none.headers.retain(|(k, _)| k != "Tailscale-User-Login");
    refused(&none, &cfg, true);
    // Two identities are ambiguous.
    let mut two = tailscale_request("owner@example.com");
    two.headers
        .push(("tailscale-user-login".into(), "someone@example.com".into()));
    refused(&two, &cfg, true);
    // Funnel, even with a login header.
    let mut funnel = tailscale_request("owner@example.com");
    funnel
        .headers
        .push(("Tailscale-Funnel-Request".into(), "?1".into()));
    refused(&funnel, &cfg, true);
    // Not HTTPS, or not through a loopback proxy.
    let mut plain = tailscale_request("owner@example.com");
    plain.headers.retain(|(k, _)| k != "X-Forwarded-Proto");
    refused(&plain, &cfg, true);
    let mut direct = tailscale_request("owner@example.com");
    direct.remote_addr = "203.0.113.2:5000".into();
    refused(&direct, &cfg, true);
    // Two X-Forwarded-Proto headers do not say which one the proxy wrote.
    let mut twice = tailscale_request("owner@example.com");
    twice
        .headers
        .push(("x-forwarded-proto".into(), "http".into()));
    refused(&twice, &cfg, true);
    let mut twice_https = tailscale_request("owner@example.com");
    twice_https
        .headers
        .push(("x-forwarded-proto".into(), "https".into()));
    refused(&twice_https, &cfg, true);
}

#[test]
fn audit_c01_tailscale_sign_in_is_only_the_dashboards_own_fetch_from_another_device() {
    let (_dir, router) = router();
    let cfg = tailscale_config();
    let refused = |r: &Request, this_machine: &[std::net::IpAddr]| {
        let response = router
            .auth
            .tailscale_for_test(r, &cfg, 48888, true, this_machine);
        assert_eq!(response.status, 401);
        assert!(!String::from_utf8_lossy(&response.body).contains("synthetic-tailscale-token"));
    };
    // A program that sends no Fetch Metadata and no Origin (curl, a script).
    let mut bare = tailscale_request("owner@example.com");
    bare.headers
        .retain(|(k, _)| k != "Sec-Fetch-Site" && k != "Origin");
    refused(&bare, &THIS_MACHINE);
    let mut no_origin = tailscale_request("owner@example.com");
    no_origin.headers.retain(|(k, _)| k != "Origin");
    refused(&no_origin, &THIS_MACHINE);
    let mut cross = tailscale_request("owner@example.com");
    for (k, v) in &mut cross.headers {
        if k == "Sec-Fetch-Site" {
            *v = "cross-site".into();
        }
    }
    refused(&cross, &THIS_MACHINE);
    let mut other_origin = tailscale_request("owner@example.com");
    for (k, v) in &mut other_origin.headers {
        if k == "Origin" {
            *v = "https://evil.example".into();
        }
    }
    refused(&other_origin, &THIS_MACHINE);
    // The connection went out of this machine and back through the proxy: the
    // address Tailscale saw is this machine's own, or loopback, or missing.
    let mut own = tailscale_request("owner@example.com");
    for (k, v) in &mut own.headers {
        if k == "X-Forwarded-For" {
            *v = "198.51.100.9".into();
        }
    }
    refused(&own, &THIS_MACHINE);
    let mut loopback = tailscale_request("owner@example.com");
    for (k, v) in &mut loopback.headers {
        if k == "X-Forwarded-For" {
            *v = "127.0.0.1".into();
        }
    }
    refused(&loopback, &[]);
    let mut mapped = tailscale_request("owner@example.com");
    for (k, v) in &mut mapped.headers {
        if k == "X-Forwarded-For" {
            *v = "::ffff:198.51.100.9".into();
        }
    }
    refused(&mapped, &THIS_MACHINE);
    let mut missing = tailscale_request("owner@example.com");
    missing.headers.retain(|(k, _)| k != "X-Forwarded-For");
    refused(&missing, &[]);
    let mut two = tailscale_request("owner@example.com");
    two.headers
        .push(("X-Forwarded-For".into(), "198.51.100.3".into()));
    refused(&two, &[]);
    let mut list = tailscale_request("owner@example.com");
    for (k, v) in &mut list.headers {
        if k == "X-Forwarded-For" {
            *v = "198.51.100.2, 198.51.100.9".into();
        }
    }
    refused(&list, &[]);
}

// Audit 2026-12-18 M1/M6: root opened the connection, but the headers are
// tailscaled's only behind its own HTTP(S) proxy. A raw TCP forward passes the
// client's bytes (login, X-Forwarded-*, Origin, Sec-Fetch-Site) unchanged,
// Funnel lets anyone in, and another app on the Hub's https origin can make
// the dashboard's own same-origin request.
#[test]
fn tailscale_sign_in_trusts_only_tailscaleds_http_proxy_in_front_of_the_hub_alone() {
    let (_dir, router) = router();
    let cfg = tailscale_config();
    let sign_in = |status: Option<&str>| {
        router.auth.tailscale_served_for_test(
            &tailscale_request("owner@example.com"),
            &cfg,
            48888,
            true,
            &THIS_MACHINE,
            status,
        )
    };
    let wizard = crate::process::tailscale_serve::tests::wizard_status(48888);
    let ok = sign_in(Some(&wizard));
    assert_eq!(ok.status, 200);
    assert_eq!(json_response(&ok)["token"], "synthetic-tailscale-token");
    let with = |patch: serde_json::Value| {
        let mut status: serde_json::Value = serde_json::from_str(&wizard).unwrap();
        for (key, value) in patch.as_object().unwrap() {
            status[key] = value.clone();
        }
        status.to_string()
    };
    for status in [
        // `tailscale serve --tcp` / `--tls-terminated-tcp` to the Hub's port.
        serde_json::json!({"TCP": {"2222": {"TCPForward": "127.0.0.1:48888"}}}).to_string(),
        serde_json::json!({"TCP": {"443": {"TCPForward": "127.0.0.1:48888", "TerminateTLS": "device.example.ts.net"}}}).to_string(),
        // Funnel on the Hub's site.
        with(serde_json::json!({"AllowFunnel": {"device.example.ts.net:443": true}})),
        // Another app mounted on the same host:port (`serve --set-path`).
        with(serde_json::json!({"Web": {"device.example.ts.net:443": {"Handlers": {
            "/": {"Proxy": "http://127.0.0.1:48888"},
            "/other": {"Proxy": "http://127.0.0.1:3000"}
        }}}})),
    ] {
        let response = sign_in(Some(&status));
        assert_eq!(response.status, 401, "{status}");
        assert!(!String::from_utf8_lossy(&response.body).contains("synthetic-tailscale-token"));
    }
    // The CLI is missing, failed or did not answer: the token stays.
    let response = sign_in(None);
    assert_eq!(response.status, 401);
    assert!(!String::from_utf8_lossy(&response.body).contains("synthetic-tailscale-token"));
}

#[test]
fn tailscale_sign_in_route_refuses_a_local_process_that_forges_the_headers() {
    let dir = tempfile::tempdir().unwrap();
    let trial = dir.path().join("trial");
    std::fs::create_dir(&trial).unwrap();
    let paths =
        crate::config::RuntimePaths::trial(&trial, 48888, &dir.path().join("installed")).unwrap();
    let store = std::sync::Arc::new(
        crate::config::ConfigStore::new(paths.clone(), tailscale_config()).unwrap(),
    );
    let router = super::ServiceRouter::isolated(store, paths);
    // Through the real route the OS is asked who opened the connection; this
    // test's made-up connection is no root process's, so the token stays.
    let response = router
        .handle(&tailscale_request("owner@example.com"), 1000)
        .response;
    assert_eq!(response.status, 401);
    assert!(!String::from_utf8_lossy(&response.body).contains("synthetic-tailscale-token"));
    // The route still checks the method, Host and Origin first.
    let mut get = tailscale_request("owner@example.com");
    get.method = "GET".into();
    assert_eq!(router.handle(&get, 1000).response.status, 405);
    let mut host = tailscale_request("owner@example.com");
    host.host = "evil.invalid".into();
    assert_eq!(router.handle(&host, 1000).response.status, 403);
    let mut origin = tailscale_request("owner@example.com");
    origin.headers.retain(|(k, _)| k != "Origin");
    origin
        .headers
        .push(("Origin".into(), "http://evil.invalid".into()));
    assert_eq!(router.handle(&origin, 1000).response.status, 403);
}

// Audit C02: the signed UI cookie is not handed to a request that holds
// nothing. It comes with the first load that carries the token, and again
// from the status call a dashboard makes when it reloads without the token.
#[test]
fn audit_c02_the_ui_cookie_goes_only_to_an_authenticated_request() {
    let (_dir, router) = router();
    let cookie_of = |response: &Response| {
        response
            .cookies
            .iter()
            .find(|c| c.starts_with(super::pin::UI_ORIGIN_COOKIE))
            .and_then(|c| c.split(';').next())
            .map(str::to_owned)
    };
    let get = |path: &str, query: &str| {
        let mut r = request();
        r.method = "GET".into();
        r.path = path.into();
        r.query = query.into();
        r
    };
    // The page with no token, and with a wrong one: served, with no cookie.
    let anonymous = router.handle(&get("/", ""), 1000).response;
    assert_eq!(anonymous.status, 200);
    assert!(cookie_of(&anonymous).is_none());
    let wrong = router.handle(&get("/", "token=wrong"), 1000).response;
    assert_eq!(wrong.status, 200);
    assert!(cookie_of(&wrong).is_none());
    // A load that carries the token gets it.
    let loaded = router.handle(&get("/", "token=synthetic"), 1000).response;
    let cookie = cookie_of(&loaded).expect("authenticated load");
    // The dashboard reloads without the token in its address: the page gets
    // nothing, the status call it makes with the token it kept does.
    let mut status = get("/api/auth/status", "");
    status
        .headers
        .push(("Authorization".into(), "Bearer synthetic".into()));
    let renewed = router.handle(&status, 1000).response;
    assert_eq!(renewed.status, 200);
    assert!(cookie_of(&renewed).is_some());
    // A cookie that still works is not replaced on every call.
    status.headers.push(("Cookie".into(), cookie));
    let again = router.handle(&status, 1000).response;
    assert_eq!(again.status, 200);
    assert!(cookie_of(&again).is_none());
    // A status call with no token is refused and sets nothing.
    let none = router.handle(&get("/api/auth/status", ""), 1000).response;
    assert_eq!(none.status, 401);
    assert!(cookie_of(&none).is_none());
}

#[test]
fn tailscale_logins_must_be_exact_login_names() {
    // The bare test config may fail other checks; look only at this one.
    let about_logins = |cfg: &Config| {
        cfg.validate()
            .err()
            .is_some_and(|error| error.to_string().contains("hub.tailscale_logins"))
    };
    for bad in ["", " ", "*@example.com", "owner", "owner @example.com"] {
        let mut cfg = config();
        cfg.hub.tailscale_logins = vec![bad.into()];
        assert!(about_logins(&cfg), "{bad:?}");
    }
    let mut cfg = config();
    cfg.hub.tailscale_logins = vec!["owner@example.com".into()];
    assert!(!about_logins(&cfg));
}

/// The board-run routes take only the picker's key (`board_run_routes`): a
/// Hub that has no board-run owner keeps them closed, and the Hub's own token,
/// in the query or as a Bearer, does not open them.
#[test]
fn board_run_routes_do_not_take_the_hub_token() {
    let (_dir, router) = router();
    for (method, path) in [
        ("POST", "/api/board-runs"),
        ("GET", "/api/board-runs/REQ-20260102-0a0b0c0d"),
    ] {
        let mut r = request();
        r.method = method.into();
        r.path = path.into();
        assert_eq!(
            router.preflight(&r, 1000).unwrap_err().status,
            503,
            "{path}"
        );
        r.query.clear();
        r.headers
            .push(("Authorization".into(), "Bearer synthetic".into()));
        assert_eq!(
            router.preflight(&r, 1000).unwrap_err().status,
            503,
            "{path}"
        );
        let at = UNIX_EPOCH + std::time::Duration::from_secs(1000);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let answered = runtime.block_on(router.handle_async_at(&r, at)).response;
        assert_eq!(answered.status, 503, "{path}");
    }
}
