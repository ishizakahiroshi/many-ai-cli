//! Construct the temporary permission document without touching the filesystem.
//!
//! The overlay never loosens a rule. Every allow/ask/deny value in the global
//! `permission` block and in each agent (or legacy mode) block is raised to at
//! least the requested level, and the denied bash patterns are added to the
//! global bash rules and to every agent (or mode) permission block, since an
//! agent's rules take precedence. OpenCode applies the last matching bash pattern and the
//! document is written with sorted keys, so a pattern that sorts after a denied
//! pattern and is not stricter than its rule set's default is dropped: the
//! default already gives it that level, and it cannot follow a denied pattern
//! and turn it into allow. A kept pattern there is stricter than the default,
//! so at most it turns an overlapping denied pattern into ask. Rules held
//! outside this file (the user's global config, agent Markdown files) are not
//! changed here.
use serde_json::{Map, Value, json};
use std::io;

fn rank(level: &str) -> Option<u8> {
    match level {
        "allow" => Some(0),
        "ask" => Some(1),
        "deny" => Some(2),
        _ => None,
    }
}

fn level_rank(value: &Value) -> Option<u8> {
    value.as_str().and_then(rank)
}

/// Raise every known level below the floor; unknown values are left to OpenCode.
fn raise(value: &mut Value, floor: u8, level: &str) {
    match value {
        Value::String(current) if rank(current).is_some_and(|r| r < floor) => {
            *current = level.into();
        }
        Value::Object(map) => map.values_mut().for_each(|v| raise(v, floor, level)),
        _ => {}
    }
}

/// A bare level applies to every key; keep it as the `*` entry of a rule set.
fn as_rules(value: &mut Value) -> &mut Map<String, Value> {
    if value.is_string() {
        *value = json!({"*": value.take()});
    }
    if !value.is_object() {
        *value = json!({});
    }
    value.as_object_mut().expect("rule set is an object")
}

/// Add the denied patterns to one bash rule set. `fallback` is the level the
/// set's patterns fall back to when it has no `*` entry of its own.
fn deny_bash(rules: &mut Map<String, Value>, fallback: &Value, deny: &[String]) {
    let Some(first_denied) = deny.iter().min() else {
        return;
    };
    let bash = as_rules(rules.entry("bash").or_insert_with(|| json!({})));
    let default = bash.get("*").and_then(level_rank).or(level_rank(fallback));
    bash.retain(|pattern, level| {
        let follows_a_denied_pattern = pattern != "*" && pattern > first_denied;
        let stricter = match (level_rank(level), default) {
            (Some(level), Some(default)) => level > default,
            _ => true,
        };
        !follows_a_denied_pattern || stricter
    });
    for pattern in deny {
        bash.remove(pattern);
        bash.insert(pattern.clone(), "deny".into());
    }
}

pub fn permissions(
    original: Option<&[u8]>,
    permission: &str,
    deny: &[String],
) -> io::Result<Vec<u8>> {
    let floor = rank(permission).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "permission level must be allow, ask or deny",
        )
    })?;
    let mut doc = match original {
        Some(bytes) => serde_json::from_slice::<Value>(bytes).map_err(io::Error::other)?,
        None => json!({}),
    };
    if doc.is_null() {
        doc = json!({});
    }
    let object = doc.as_object_mut().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "opencode.json must be an object",
        )
    })?;
    let perms = object.entry("permission").or_insert(json!({}));
    raise(perms, floor, permission);
    let perms = as_rules(perms);
    perms.entry("*").or_insert(permission.into());
    let mut bash_default = perms["*"].clone();
    if !deny.is_empty() {
        let bash = as_rules(perms.entry("bash").or_insert_with(|| json!({})));
        bash_default = bash.entry("*").or_insert(bash_default).clone();
        deny_bash(perms, &bash_default, deny);
    }
    for section in ["agent", "mode"] {
        let Some(Value::Object(entries)) = object.get_mut(section) else {
            continue;
        };
        for entry in entries.values_mut() {
            let Some(rules) = entry.as_object_mut().and_then(|e| e.get_mut("permission")) else {
                continue;
            };
            raise(rules, floor, permission);
            // Agent rules take precedence over the global ones, so any agent
            // block (a bare level, a `*` entry or its own bash rules) could
            // override the global denials; repeat them in every block.
            if !deny.is_empty() {
                let rules = as_rules(rules);
                let fallback = match rules.get("bash") {
                    Some(Value::String(level)) => Value::String(level.clone()),
                    _ => rules.get("*").cloned().unwrap_or(bash_default.clone()),
                };
                deny_bash(rules, &fallback, deny);
            }
        }
    }
    v2_permissions(object, floor, permission, deny);
    serde_json::to_vec_pretty(&doc).map_err(io::Error::other)
}

/// OpenCode 2 reads its rules from a `permissions` list of
/// `{action, resource, effect}` (not the `permission` map above), and the rule
/// that comes later wins (the same order `withhold` relies on). A list the
/// project already carries is treated as the map is: every `effect` below the
/// floor is raised to it (`allow` to `ask` in the ask mode, so a project rule
/// that allows everything does not let OpenCode run without asking), and the
/// denied bash patterns follow the project's own rules. A project without that
/// list is left without one: an older OpenCode need not accept the key. That
/// `effect` takes the value `ask` is the one thing here this tree has not
/// verified against OpenCode 2 itself.
fn v2_permissions(object: &mut Map<String, Value>, floor: u8, permission: &str, deny: &[String]) {
    let Some(Value::Array(rules)) = object.get_mut("permissions") else {
        return;
    };
    for rule in rules.iter_mut() {
        if let Some(effect) = rule.get_mut("effect") {
            raise(effect, floor, permission);
        }
    }
    for pattern in deny {
        let rule = json!({"action": "bash", "resource": pattern, "effect": "deny"});
        rules.retain(|existing| *existing != rule);
        rules.push(rule);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_v2_permissions_list_gets_the_denied_bash_patterns_last() {
        let original = br#"{"permissions":[{"action":"bash","resource":"*","effect":"allow"},{"action":"bash","resource":"rm*","effect":"deny"}],"permission":{"*":"ask"}}"#;
        let deny = vec!["rm*".to_owned(), "git push*".to_owned()];
        let written = permissions(Some(original), "allow", &deny).unwrap();
        let doc: Value = serde_json::from_slice(&written).unwrap();
        let rules = doc["permissions"].as_array().unwrap();
        // The project's own rules stay in front, ours come after them.
        assert_eq!(
            rules[0],
            json!({"action":"bash","resource":"*","effect":"allow"})
        );
        let tail: Vec<_> = rules.iter().rev().take(2).rev().cloned().collect();
        assert_eq!(
            tail,
            vec![
                json!({"action":"bash","resource":"rm*","effect":"deny"}),
                json!({"action":"bash","resource":"git push*","effect":"deny"}),
            ]
        );
        // A deny already there is not repeated.
        assert_eq!(
            rules
                .iter()
                .filter(|r| r["resource"] == "rm*" && r["effect"] == "deny")
                .count(),
            1
        );
        // The v1 map still gets them too.
        assert_eq!(doc["permission"]["bash"]["rm*"], "deny");
        // The ask mode raises what the project allows, as it does the v1 map.
        let all = br#"{"permissions":[{"action":"*","resource":"*","effect":"allow"}],"permission":{"*":"allow"}}"#;
        let asked = permissions(Some(all), "ask", &[]).unwrap();
        let asked: Value = serde_json::from_slice(&asked).unwrap();
        assert_eq!(asked["permission"]["*"], "ask");
        assert_eq!(asked["permissions"][0]["effect"], "ask");
        // The bounded tier's own floor (allow) leaves them as they are.
        let kept = permissions(Some(all), "allow", &[]).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&kept).unwrap()["permissions"][0]["effect"],
            "allow"
        );
        // No list in the project: none is added; no deny: nothing changes.
        let plain = permissions(Some(br#"{"theme":"x"}"#), "allow", &deny).unwrap();
        assert!(serde_json::from_slice::<Value>(&plain).unwrap()["permissions"].is_null());
        let unchanged = permissions(Some(original), "allow", &[]).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&unchanged).unwrap()["permissions"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }
}
