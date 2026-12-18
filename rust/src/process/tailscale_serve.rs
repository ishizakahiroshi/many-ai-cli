//! Whether `tailscale serve` puts the Hub behind tailscaled's own HTTP(S)
//! reverse proxy, and behind nothing else, judged from the configuration that
//! `tailscale serve status --json` prints (tailscaled's `ServeConfig`).
//!
//! The Hub takes `Tailscale-User-Login` (and `X-Forwarded-*`) as Tailscale's
//! only when tailscaled's HTTP proxy wrote them: that proxy removes whatever a
//! client sent under those names. A raw TCP forward (`--tcp`,
//! `--tls-terminated-tcp`) passes the client's bytes on unchanged, so every
//! header, `Origin` and `Sec-Fetch-Site` included, is the client's own. Funnel
//! lets anyone on the internet in. Another app mounted on the same
//! `host:port` (`serve --set-path`) shares the Hub's https origin and could
//! make the dashboard's own same-origin request. Each of these makes the
//! answer no, and so does anything the Hub cannot read: the token is then
//! needed, as without Tailscale.

use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Whether the serve configuration `status` (the text of
/// `tailscale serve status --json`; `None` when it could not be read) proxies
/// the Hub on 127.0.0.1:`port` only through tailscaled's HTTP(S) handler: at
/// least one site does, no TCP forward reaches the port, no site that holds the
/// Hub is open to Funnel, and every handler on such a site is the Hub.
pub(crate) fn fronts_only_the_hub(status: Option<&str>, port: u16) -> bool {
    let Some(text) = status else {
        return false;
    };
    let Ok(Value::Object(root)) = serde_json::from_str::<Value>(text) else {
        return false;
    };
    check(&root, port).unwrap_or(false)
}

/// What one `host:port` site serves, across every configuration.
#[derive(Default)]
struct Site {
    hub: bool,
    other: bool,
}

/// `None` for a configuration whose shape the Hub cannot read.
fn check(root: &Map<String, Value>, port: u16) -> Option<bool> {
    // The background configuration, each foreground one (`tailscale serve`
    // without `--bg`) and each service's carry the same TCP and Web maps.
    let mut configs = vec![root];
    for key in ["Foreground", "Services"] {
        for (_, nested) in map(root.get(key))?.into_iter().flatten() {
            configs.extend(map(Some(nested))?);
        }
    }
    let mut sites: BTreeMap<String, Site> = BTreeMap::new();
    let mut funnel = BTreeSet::new();
    for config in configs {
        let tcp = map(config.get("TCP"))?;
        for (_, handler) in tcp.into_iter().flatten() {
            let Some(handler) = map(Some(handler))? else {
                continue;
            };
            let forward = string(handler.get("TCPForward"))?;
            // A raw TCP forward to the Hub's port, by whatever host name.
            if !forward.is_empty() && target(forward)?.1 == port {
                return Some(false);
            }
        }
        for (name, server) in map(config.get("Web"))?.into_iter().flatten() {
            let name = name.to_ascii_lowercase();
            let Some(server) = map(Some(server))? else {
                continue;
            };
            // The listener of the site's port must be tailscaled's HTTP(S)
            // handler, not a TCP forward.
            let http = name
                .rsplit_once(':')
                .and_then(|(_, site_port)| tcp?.get(site_port))
                .and_then(Value::as_object)
                .is_some_and(|handler| {
                    (handler.get("HTTPS") == Some(&Value::Bool(true))
                        || handler.get("HTTP") == Some(&Value::Bool(true)))
                        && handler
                            .get("TCPForward")
                            .and_then(Value::as_str)
                            .is_none_or(str::is_empty)
                });
            let site = sites.entry(name).or_default();
            for (_, handler) in map(server.get("Handlers"))?.into_iter().flatten() {
                let Some(handler) = map(Some(handler))? else {
                    continue;
                };
                let proxy = string(handler.get("Proxy"))?;
                let hub = !proxy.is_empty()
                    && target(proxy).is_some_and(|(host, p)| p == port && loopback(&host));
                if hub && !http {
                    return Some(false);
                }
                site.hub |= hub;
                site.other |= !hub;
            }
        }
        for (name, allowed) in map(config.get("AllowFunnel"))?.into_iter().flatten() {
            if allowed.as_bool()? {
                funnel.insert(name.to_ascii_lowercase());
            }
        }
    }
    let mut found = false;
    for (name, site) in &sites {
        if !site.hub {
            continue;
        }
        if site.other || funnel.contains(name) {
            return Some(false);
        }
        found = true;
    }
    Some(found)
}

/// The map `value` holds: `Some(None)` when it is absent or `null`, `None`
/// for any other type.
fn map(value: Option<&Value>) -> Option<Option<&Map<String, Value>>> {
    match value {
        None | Some(Value::Null) => Some(None),
        Some(Value::Object(map)) => Some(Some(map)),
        Some(_) => None,
    }
}
/// A string field, empty when absent; `None` for any other type.
fn string(value: Option<&Value>) -> Option<&str> {
    match value {
        None | Some(Value::Null) => Some(""),
        Some(Value::String(text)) => Some(text),
        Some(_) => None,
    }
}

/// The host and port a proxy target (`http://127.0.0.1:47777`,
/// `https+insecure://localhost:8443/path`) or a TCP forward
/// (`127.0.0.1:47777`, `[::1]:47777`) names. A bare port means 127.0.0.1.
fn target(text: &str) -> Option<(String, u16)> {
    let text = text.trim();
    let (scheme, rest) = match text.split_once("://") {
        Some((scheme, rest)) => (scheme.to_ascii_lowercase(), rest),
        None => (String::new(), text),
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let default = || match scheme.as_str() {
        "http" => Some(80),
        "https" | "https+insecure" => Some(443),
        _ => None,
    };
    if let Some(bracketed) = authority.strip_prefix('[') {
        let (host, after) = bracketed.split_once(']')?;
        let port = match after.strip_prefix(':') {
            Some(port) => port.parse().ok()?,
            None if after.is_empty() => default()?,
            None => return None,
        };
        return Some((host.to_owned(), port));
    }
    if let Some((host, port)) = authority.rsplit_once(':') {
        return Some((host.to_owned(), port.parse().ok()?));
    }
    if scheme.is_empty()
        && let Ok(port) = authority.parse::<u16>()
    {
        return Some(("127.0.0.1".to_owned(), port));
    }
    if authority.is_empty() {
        return None;
    }
    default().map(|port| (authority.to_owned(), port))
}
fn loopback(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::fronts_only_the_hub;

    const PORT: u16 = 47777;

    /// What `tailscale serve --bg 47777` (the setup wizard's command) leaves:
    /// tailnet-only HTTPS on 443, the Hub mounted at `/`.
    pub(crate) fn wizard_status(port: u16) -> String {
        serde_json::json!({
            "TCP": {"443": {"HTTPS": true}},
            "Web": {"device.example.ts.net:443": {"Handlers": {"/": {"Proxy": format!("http://127.0.0.1:{port}")}}}}
        })
        .to_string()
    }

    #[test]
    fn the_hub_behind_tailscaleds_https_proxy_alone_is_trusted() {
        assert!(fronts_only_the_hub(Some(&wizard_status(PORT)), PORT));
        // `localhost`, a trailing path and plain HTTP are the same handler.
        let other_forms = serde_json::json!({
            "TCP": {"80": {"HTTP": true}, "443": {"HTTPS": true}},
            "Web": {
                "Device.Example.ts.net:443": {"Handlers": {"/": {"Proxy": "http://localhost:47777/"}}},
                "device.example.ts.net:80": {"Handlers": {"/": {"Proxy": "http://127.0.0.1:47777"}}}
            }
        })
        .to_string();
        assert!(fronts_only_the_hub(Some(&other_forms), PORT));
        // A foreground `tailscale serve 47777` is read too.
        let foreground = serde_json::json!({
            "Foreground": {"session-1": serde_json::from_str::<serde_json::Value>(&wizard_status(PORT)).unwrap()}
        })
        .to_string();
        assert!(fronts_only_the_hub(Some(&foreground), PORT));
        // Another app on another port of the same name is another origin.
        let neighbour = serde_json::json!({
            "TCP": {"443": {"HTTPS": true}, "8443": {"HTTPS": true}},
            "Web": {
                "device.example.ts.net:443": {"Handlers": {"/": {"Proxy": "http://127.0.0.1:47777"}}},
                "device.example.ts.net:8443": {"Handlers": {"/": {"Proxy": "http://127.0.0.1:3000"}}}
            }
        })
        .to_string();
        assert!(fronts_only_the_hub(Some(&neighbour), PORT));
    }

    #[test]
    fn a_raw_tcp_forward_to_the_hub_is_not_trusted() {
        for (listen, handler) in [
            ("2222", serde_json::json!({"TCPForward": "127.0.0.1:47777"})),
            ("2222", serde_json::json!({"TCPForward": "localhost:47777"})),
            ("2222", serde_json::json!({"TCPForward": "[::1]:47777"})),
            // `--tls-terminated-tcp`: TLS ends at tailscaled, the bytes after
            // it are still the client's.
            (
                "443",
                serde_json::json!({"TCPForward": "127.0.0.1:47777", "TerminateTLS": "device.example.ts.net"}),
            ),
        ] {
            let alone = serde_json::json!({"TCP": {listen: handler}}).to_string();
            assert!(!fronts_only_the_hub(Some(&alone), PORT), "{alone}");
            // Even next to the wizard's HTTPS proxy on another port.
            let mut both: serde_json::Value = serde_json::from_str(&wizard_status(PORT)).unwrap();
            if listen != "443" {
                both["TCP"][listen] = handler.clone();
                let both = both.to_string();
                assert!(!fronts_only_the_hub(Some(&both), PORT), "{both}");
            }
        }
        // A web site whose port is a TCP forward is not tailscaled's proxy.
        let mixed = serde_json::json!({
            "TCP": {"443": {"TCPForward": "127.0.0.1:9999"}},
            "Web": {"device.example.ts.net:443": {"Handlers": {"/": {"Proxy": "http://127.0.0.1:47777"}}}}
        })
        .to_string();
        assert!(!fronts_only_the_hub(Some(&mixed), PORT));
        // A forward to another port is not the Hub's business.
        let mut other: serde_json::Value = serde_json::from_str(&wizard_status(PORT)).unwrap();
        other["TCP"]["2222"] = serde_json::json!({"TCPForward": "127.0.0.1:22"});
        assert!(fronts_only_the_hub(Some(&other.to_string()), PORT));
    }

    #[test]
    fn the_hub_open_to_funnel_is_not_trusted() {
        let mut funnel: serde_json::Value = serde_json::from_str(&wizard_status(PORT)).unwrap();
        funnel["AllowFunnel"] = serde_json::json!({"device.example.ts.net:443": true});
        assert!(!fronts_only_the_hub(Some(&funnel.to_string()), PORT));
        // A foreground `tailscale funnel 47777`.
        let foreground = serde_json::json!({"Foreground": {"session-1": funnel}}).to_string();
        assert!(!fronts_only_the_hub(Some(&foreground), PORT));
        // Funnel switched off, or on for a site without the Hub.
        let mut off: serde_json::Value = serde_json::from_str(&wizard_status(PORT)).unwrap();
        off["AllowFunnel"] = serde_json::json!({"device.example.ts.net:443": false, "device.example.ts.net:8443": true});
        assert!(fronts_only_the_hub(Some(&off.to_string()), PORT));
    }

    #[test]
    fn another_app_on_the_hubs_site_is_not_trusted() {
        for other in [
            serde_json::json!({"Proxy": "http://127.0.0.1:3000"}),
            serde_json::json!({"Path": "/srv/www"}),
            serde_json::json!({"Text": "hello"}),
            // The Hub's port on another machine is not this Hub.
            serde_json::json!({"Proxy": "http://192.0.2.5:47777"}),
        ] {
            let mut shared: serde_json::Value = serde_json::from_str(&wizard_status(PORT)).unwrap();
            shared["Web"]["device.example.ts.net:443"]["Handlers"]["/other"] = other;
            let shared = shared.to_string();
            assert!(!fronts_only_the_hub(Some(&shared), PORT), "{shared}");
        }
        // The Hub under a path and another app at `/` of the same site.
        let set_path = serde_json::json!({
            "TCP": {"443": {"HTTPS": true}},
            "Web": {"device.example.ts.net:443": {"Handlers": {
                "/": {"Proxy": "http://127.0.0.1:3000"},
                "/hub": {"Proxy": "http://127.0.0.1:47777"}
            }}}
        })
        .to_string();
        assert!(!fronts_only_the_hub(Some(&set_path), PORT));
        // The other app comes from a foreground configuration.
        let mut background: serde_json::Value = serde_json::from_str(&wizard_status(PORT)).unwrap();
        background["Foreground"] = serde_json::json!({"session-2": {
            "TCP": {"443": {"HTTPS": true}},
            "Web": {"device.example.ts.net:443": {"Handlers": {"/other": {"Proxy": "http://127.0.0.1:3000"}}}}
        }});
        assert!(!fronts_only_the_hub(Some(&background.to_string()), PORT));
    }

    #[test]
    fn an_unreadable_or_missing_configuration_is_not_trusted() {
        // The CLI could not run, failed or timed out.
        assert!(!fronts_only_the_hub(None, PORT));
        for text in [
            "",
            "null",
            "{}",
            "not json",
            "[]",
            r#"{"TCP": []}"#,
            r#"{"TCP": {"443": {"HTTPS": true}}, "Web": {"device.example.ts.net:443": {"Handlers": {"/": {"Proxy": 47777}}}}}"#,
            r#"{"TCP": {"2222": {"TCPForward": "not a target"}}}"#,
        ] {
            assert!(!fronts_only_the_hub(Some(text), PORT), "{text}");
        }
        // Served, but not this Hub's port.
        assert!(!fronts_only_the_hub(Some(&wizard_status(PORT + 1)), PORT));
    }
}
