//! Pure launch plan for the existing explicit-API-key Claude print workers.
//! Callers retain responsibility for credentials, stdin, tool rules and process ownership.
use serde::{Deserialize, Serialize};

pub const PERMISSION_MODES: [&str; 3] = ["default", "acceptEdits", "plan"];
pub const API_KEY_ENV: &str = "ANTHROPIC_API_KEY";
pub const REMOVE_ENV: [&str; 2] = ["CLAUDE_CODE_OAUTH_TOKEN", "MANY_AI_CLI"];

pub fn conflicting_auth_name(key: &str) -> bool {
    key.starts_with("ANTHROPIC_")
        && [
            "KEY",
            "TOKEN",
            "BASE_URL",
            "AUTH",
            "CUSTOM_HEADERS",
            "FEDERATION",
            "ORGANIZATION",
            "UNIX_SOCKET",
            "PROFILE",
        ]
        .iter()
        .any(|part| key.contains(part))
        || key.starts_with("CLAUDE_CODE_USE_")
        || key.starts_with("CLAUDE_CODE_OAUTH")
        || key.starts_with("CLAUDE_CODE_HOST_")
        || key.starts_with("CLAUDE_CODE_PROVIDER_")
        || key.starts_with("CLAUDE_CODE_PROJECT_DIR")
        || key.starts_with("CLAUDE_CODE_API_KEY")
        || key.starts_with("CLAUDE_CODE_")
            && (key.contains("SETTINGS") || key.contains("TOKEN") || key.contains("GATEWAY"))
        || matches!(
            key,
            "CLAUDE_CODE_API_BASE_URL"
                | "CCR_SESSION_PROFILE"
                | "CLAUDE_CODE_REMOTE"
                | "CLAUDE_CONFIG_DIR_OVERRIDE"
                | "CLAUDE_CODE_SIMPLE"
                | "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC"
                | "CCR_OAUTH_TOKEN_FILE"
                | "CCR_API_KEY_FILE"
        )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanRequest {
    pub protocol_version: u32,
    pub billing: String,
    pub output_format: String,
    pub permission_mode: String,
    /// Names only. The explicit worker overwrites its API key and removes OAuth.
    #[serde(default)]
    pub ambient_auth_names: Vec<String>,
}

#[derive(Serialize)]
pub struct LaunchPlan {
    pub protocol_version: u32,
    pub command: &'static str,
    pub args: Vec<String>,
    pub api_key_env: &'static str,
    pub remove_env: [&'static str; 2],
}

pub fn plan(request: &PlanRequest) -> Result<LaunchPlan, &'static str> {
    if request.protocol_version != 1 {
        return Err("protocol_mismatch");
    }
    if request.billing != "explicit_api_key" {
        return Err("billing_mismatch");
    }
    if request.ambient_auth_names.iter().any(|name| {
        !matches!(name.as_str(), API_KEY_ENV | "CLAUDE_CODE_OAUTH_TOKEN")
            && conflicting_auth_name(&name.to_ascii_uppercase())
    }) {
        return Err("billing_conflict");
    }
    if !PERMISSION_MODES.contains(&request.permission_mode.as_str()) {
        return Err("unsupported_permission");
    }
    let mut args = vec![
        "-p".into(),
        "--output-format".into(),
        request.output_format.clone(),
    ];
    match request.output_format.as_str() {
        "stream-json" => args.push("--verbose".into()),
        "json" => {}
        _ => return Err("unsupported_output_format"),
    }
    args.extend(["--permission-mode".into(), request.permission_mode.clone()]);
    Ok(LaunchPlan {
        protocol_version: 1,
        command: "claude",
        args,
        api_key_env: API_KEY_ENV,
        remove_env: REMOVE_ENV,
    })
}

/// Only structural facts about the terminal frame cross the process boundary.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResultEvidence {
    pub protocol_version: u32,
    pub exit_success: bool,
    pub message_type: Option<String>,
    pub has_result_text: bool,
    pub is_error: Option<bool>,
    pub subtype: Option<String>,
    #[serde(default)]
    pub permission_denied: bool,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ResultStatus {
    Success,
    Failed,
    InvalidResult,
}

pub fn result_status(evidence: &ResultEvidence) -> Result<ResultStatus, &'static str> {
    if evidence.protocol_version != 1 {
        return Err("protocol_mismatch");
    }
    if !matches!(evidence.message_type.as_deref(), None | Some("result"))
        || !matches!(
            evidence.subtype.as_deref(),
            None | Some("success" | "other")
        )
    {
        return Err("invalid_request");
    }
    if evidence.message_type.is_none() {
        return Ok(ResultStatus::InvalidResult);
    }
    if !evidence.exit_success
        || evidence.permission_denied
        || evidence.is_error == Some(true)
        || evidence.subtype.as_deref() == Some("other")
    {
        return Ok(ResultStatus::Failed);
    }
    if !evidence.has_result_text {
        return Ok(ResultStatus::InvalidResult);
    }
    Ok(ResultStatus::Success)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(format: &str, mode: &str) -> PlanRequest {
        PlanRequest {
            protocol_version: 1,
            billing: "explicit_api_key".into(),
            output_format: format.into(),
            permission_mode: mode.into(),
            ambient_auth_names: Vec::new(),
        }
    }

    #[test]
    fn matches_both_existing_workers_for_all_supported_modes() {
        for mode in ["default", "acceptEdits", "plan"] {
            for (format, expected) in [
                (
                    "json",
                    vec!["-p", "--output-format", "json", "--permission-mode", mode],
                ),
                (
                    "stream-json",
                    vec![
                        "-p",
                        "--output-format",
                        "stream-json",
                        "--verbose",
                        "--permission-mode",
                        mode,
                    ],
                ),
            ] {
                let launch = plan(&request(format, mode)).unwrap();
                assert_eq!(launch.command, "claude");
                assert_eq!(launch.args, expected);
                assert_eq!(launch.api_key_env, "ANTHROPIC_API_KEY");
                assert_eq!(
                    launch.remove_env,
                    ["CLAUDE_CODE_OAUTH_TOKEN", "MANY_AI_CLI"]
                );
            }
        }
    }

    #[test]
    fn rejects_unrecognized_versions_billing_modes_and_formats() {
        let mut input = request("text", "plan");
        assert_eq!(plan(&input).err(), Some("unsupported_output_format"));
        input.output_format = "json".into();
        input.permission_mode = "bypassPermissions".into();
        assert_eq!(plan(&input).err(), Some("unsupported_permission"));
        input.permission_mode = "plan".into();
        input.billing = "subscription".into();
        assert_eq!(plan(&input).err(), Some("billing_mismatch"));
        input.protocol_version = 2;
        assert_eq!(plan(&input).err(), Some("protocol_mismatch"));
    }
}
