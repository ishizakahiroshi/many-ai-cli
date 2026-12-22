//! Read-only seed metadata, profile capability inspection, and key-name drift.
//! Never returns credential values.
pub use super::seed::{
    BrowserCapability, DiagnosticEntry, McpCapability, ProfileCapabilities, SeedDriftCapability,
    SkillsCapability, diagnostic_entries, profile_capabilities, sync_drift,
};
#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::seed::SettingsFormat;
    use std::collections::BTreeSet;
    #[test]
    fn toml_and_json_drift_compare_meaning_and_never_return_values_or_write() {
        let t = tempfile::tempdir().unwrap();
        let source = t.path().join("source.toml");
        let destination = t.path().join("profile.toml");
        std::fs::write(
            &source,
            "model = 'gpt-5.1-codex' # comment\nmodel_reasoning_effort = 'high'\nunknown = 'secret-value'\nhide_agent_reasoning = true\n",
        )
        .unwrap();
        std::fs::write(
            &destination,
            "model = 'gpt-5.1-codex'\nmodel_reasoning_effort = 'low'\n",
        )
        .unwrap();
        let original = std::fs::read(&destination).unwrap();
        let entry = DiagnosticEntry {
            format: Some(SettingsFormat::Codex),
            trial_root: None,
            source: source.clone(),
            dest: "config.toml",
            label: "fixture".into(),
            mirror: false,
            sync_owned: Some(BTreeSet::from(["owned".into()])),
        };
        let (added, changed) = sync_drift(&entry, &destination).unwrap();
        assert_eq!(added, vec!["hide_agent_reasoning"]);
        assert_eq!(changed, vec!["model_reasoning_effort"]);
        assert!(!format!("{added:?}{changed:?}").contains("secret-value"));
        assert_eq!(std::fs::read(&destination).unwrap(), original);
        std::fs::write(
            &source,
            r#"{"theme":"dark","env":{"arbitrary":"never-return"},"voiceEnabled":{"secret":"never-return"}}"#,
        )
        .unwrap();
        std::fs::write(&destination, r#"{"theme":"light"}"#).unwrap();
        let entry = DiagnosticEntry {
            format: Some(SettingsFormat::Claude),
            dest: "settings.json",
            ..entry
        };
        assert_eq!(
            sync_drift(&entry, &destination).unwrap(),
            (vec![], vec!["theme".into()])
        );
        std::fs::write(&destination, b"not JSON").unwrap();
        assert!(sync_drift(&entry, &destination).is_err());
    }
    #[test]
    fn diagnostic_trial_reader_rejects_outside_and_parent_paths_without_opening_them() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("runtime");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(
            t.path().join("private.json"),
            br#"{"token":"must-not-be-returned"}"#,
        )
        .unwrap();
        std::fs::write(root.join("safe.json"), br#"{"setting":true}"#).unwrap();
        let entry = DiagnosticEntry {
            format: None,
            trial_root: Some(root.clone()),
            source: root.join("safe.json"),
            dest: "safe.json",
            label: "fixture".into(),
            mirror: false,
            sync_owned: Some(BTreeSet::new()),
        };
        assert_eq!(entry.read(&entry.source).unwrap(), br#"{"setting":true}"#);
        assert!(entry.read(&t.path().join("private.json")).is_err());
        assert!(entry.read(&root.join("../private.json")).is_err());
    }
    #[test]
    fn profile_capabilities_inspects_claude_and_codex_without_leaking_secrets_or_writing() {
        let temp = tempfile::tempdir().unwrap();
        let installed = temp.path().join("installed");
        let trial = temp.path().join("trial");
        std::fs::create_dir_all(&installed).unwrap();
        std::fs::create_dir_all(&trial).unwrap();
        let paths = crate::config::RuntimePaths::trial(&trial, 49181, &installed).unwrap();
        let home = paths.root().join("home");
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        std::fs::write(
            home.join(".claude/settings.json"),
            r#"{"theme":"dark","voiceEnabled":true}"#,
        )
        .unwrap();

        let claude_profile = crate::config::SubscriptionProfile {
            id: "work".into(),
            browser_use: Some(true),
            ..Default::default()
        };
        let claude_dir = crate::config::resolve_subscription_profile_dir(
            &paths,
            "claude",
            &claude_profile,
            Some(&home),
        )
        .unwrap();
        std::fs::create_dir_all(claude_dir.join("skills/my-skill")).unwrap();
        std::fs::write(claude_dir.join("skills/my-skill/SKILL.md"), "# skill").unwrap();
        std::fs::write(
            claude_dir.join("settings.json"),
            r#"{"theme":"light","voiceEnabled":true}"#,
        )
        .unwrap();
        let claude_state = claude_dir.join(".claude.json"); // doxguard: allow claude.json
        std::fs::write(
            &claude_state,
            r#"{
                "claudeInChromeDefaultEnabled": true,
                "hasCompletedClaudeInChromeOnboarding": true,
                "oauthAccount": "SYNTHETIC_OAUTH_SECRET",
                "mcpServers": {
                    "internal-host": {"command":"node","env":{"API_KEY":"SYNTHETIC_MCP_SECRET"}},
                    "second-server": {"url":"https://secret.example","headers":{"Authorization":"Bearer SYNTHETIC_BEARER"}}
                }
            }"#,
        )
        .unwrap();
        std::fs::write(claude_dir.join("auth.json"), "SYNTHETIC_CRED").unwrap();

        let cap = profile_capabilities(&paths, &home, paths.root(), &[], "claude", &claude_profile)
            .unwrap();
        assert!(cap.exists);
        assert_eq!(cap.browser.status, "ready");
        assert_eq!(cap.browser.declared, "yes");
        assert_eq!(cap.skills.status, "ready");
        assert_eq!(cap.skills.count, 1);
        assert!(cap.mcp.supported);
        assert_eq!(cap.mcp.count, 2);
        assert_eq!(cap.mcp.active_count, 2);
        assert_eq!(cap.seed.status, "clean");
        let serialized = serde_json::to_string(&cap).unwrap();
        for forbidden in [
            "SYNTHETIC_OAUTH_SECRET",
            "SYNTHETIC_MCP_SECRET",
            "SYNTHETIC_BEARER",
            "SYNTHETIC_CRED",
            "internal-host",
            "secret.example",
        ] {
            assert!(
                !serialized.contains(forbidden),
                "capability payload leaked {forbidden}: {serialized}"
            );
        }

        // Codex profile: bundled plugins, active/disabled MCP servers, config.toml drift.
        std::fs::create_dir_all(home.join(".codex/.tmp/bundled-marketplaces/openai-bundled"))
            .unwrap();
        std::fs::write(
            home.join(".codex/config.toml"),
            "model_reasoning_effort = 'high'\nhide_agent_reasoning = true\nshow_raw_agent_reasoning = true\n",
        )
        .unwrap();
        let codex_profile = crate::config::SubscriptionProfile {
            id: "plus".into(),
            ..Default::default()
        };
        let codex_dir = crate::config::resolve_subscription_profile_dir(
            &paths,
            "codex",
            &codex_profile,
            Some(&home),
        )
        .unwrap();
        std::fs::create_dir_all(codex_dir.join(".tmp/bundled-marketplaces/openai-bundled"))
            .unwrap();
        std::fs::create_dir_all(codex_dir.join("plugins/cache/openai-bundled/browser")).unwrap();
        std::fs::create_dir_all(codex_dir.join("plugins/cache/openai-bundled/chrome")).unwrap();
        std::fs::write(
            codex_dir.join("config.toml"),
            "model_reasoning_effort = 'low'\nshow_raw_agent_reasoning = false\n[mcp_servers.node_repl]\ncommand = 'node'\n[mcp_servers.off]\nenabled = false\n[mcp_servers.off.env]\nTOKEN = 'SYNTHETIC_CODEX_SECRET'\n",
        )
        .unwrap();
        std::fs::write(codex_dir.join("auth.json"), "SYNTHETIC_AUTH_JSON").unwrap();
        let before_toml = std::fs::read(codex_dir.join("config.toml")).unwrap();

        let codex_cap =
            profile_capabilities(&paths, &home, paths.root(), &[], "codex", &codex_profile)
                .unwrap();
        assert!(codex_cap.exists);
        assert_eq!(codex_cap.browser.status, "ready");
        assert!(codex_cap.browser.detail.contains(&"node_repl".to_owned()));
        assert!(codex_cap.mcp.supported);
        assert_eq!(codex_cap.mcp.count, 2);
        assert_eq!(codex_cap.mcp.active_count, 1);
        assert_eq!(codex_cap.seed.status, "drifted");
        assert_eq!(codex_cap.seed.added, vec!["hide_agent_reasoning"]);
        assert_eq!(codex_cap.seed.changed, vec!["show_raw_agent_reasoning"]);
        assert_eq!(
            std::fs::read(codex_dir.join("config.toml")).unwrap(),
            before_toml
        );
        let codex_json = serde_json::to_string(&codex_cap).unwrap();
        assert!(!codex_json.contains("SYNTHETIC_CODEX_SECRET"));
        assert!(!codex_json.contains("SYNTHETIC_AUTH_JSON"));

        // Trial confinement rejects a profile pointing outside the trial root.
        let outside = temp.path().join("outside-profile");
        std::fs::create_dir_all(&outside).unwrap();
        let bad_profile = crate::config::SubscriptionProfile {
            id: "escape".into(),
            profile_dir: outside.to_string_lossy().into_owned(),
            ..Default::default()
        };
        assert!(
            profile_capabilities(&paths, &home, paths.root(), &[], "claude", &bad_profile).is_err()
        );
    }
}
