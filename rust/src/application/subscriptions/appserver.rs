use super::cli::{NativeSubscriptionCli, SubscriptionCli};
use crate::core_provider_usage::official::{Account, RawAccount, RawLimits};
pub use crate::core_provider_usage::{CodexUsage, Credits, Window};
use crate::{
    process::{InputSender, ManagedProcess, OutputStream, ProcessEvent, SpawnOptions},
    proto::core::{CoreFuture, TaskCancellation},
};
use std::{io, path::Path, time::Duration};
pub trait SubscriptionUsageCli: SubscriptionCli {
    fn codex_usage<'a>(
        &'a self,
        profile: &'a Path,
        cancel: &'a TaskCancellation,
    ) -> CoreFuture<'a, io::Result<CodexUsage>>;
}
impl SubscriptionUsageCli for NativeSubscriptionCli {
    fn codex_usage<'a>(
        &'a self,
        profile: &'a Path,
        cancel: &'a TaskCancellation,
    ) -> CoreFuture<'a, io::Result<CodexUsage>> {
        Box::pin(async move {
            if cancel.token().is_cancelled() {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "codex subscription usage unavailable",
                ));
            }
            if profile.as_os_str().is_empty() || !profile.is_dir() {
                return Err(unavailable());
            }
            let mut plan = self
                .command("codex", profile, Duration::from_secs(15))
                .map_err(|_| unavailable())?;
            let args = vec!["app-server".into(), "--stdio".into()];
            let (executable, args) = super::cli::vendor_command(
                &self.environment,
                self.lookup("codex").map_err(|_| unavailable())?,
                args,
            );
            plan.executable = executable.into();
            plan.args = args;
            plan.timeout = Duration::ZERO;
            let (mut child, input, mut events) =
                ManagedProcess::spawn_interactive_owned_with_options(
                    plan,
                    1024,
                    SpawnOptions {
                        no_window: true,
                        stderr_null: true,
                        env_clear: true,
                        ..Default::default()
                    },
                );
            let operation = async {
                let mut buffer = vec![];
                rpc(&input,&mut events,&mut buffer,0,"initialize",Some(serde_json::json!({"clientInfo":{"name":"many_ai_cli","title":"many-ai-cli","version":"1"}}))).await?;
                input
                    .write(b"{\"method\":\"initialized\",\"params\":{}}\n".to_vec())
                    .await
                    .map_err(|_| unavailable())?;
                let account = rpc(
                    &input,
                    &mut events,
                    &mut buffer,
                    1,
                    "account/read",
                    Some(serde_json::json!({"refreshToken":false})),
                )
                .await?;
                validate_account(&account)?;
                let limits = rpc(
                    &input,
                    &mut events,
                    &mut buffer,
                    2,
                    "account/rateLimits/read",
                    None,
                )
                .await?;
                parse_usage(&account, &limits)
            };
            let result = tokio::select! {result=tokio::time::timeout(Duration::from_secs(15),operation)=>result.unwrap_or_else(|_|Err(io::Error::new(io::ErrorKind::TimedOut,"codex subscription usage unavailable"))),_=cancel.token().cancelled()=>Err(io::Error::new(io::ErrorKind::Interrupted,"codex subscription usage unavailable"))};
            child.close();
            let _ = child.wait().await;
            result
        })
    }
}
fn unavailable() -> io::Error {
    io::Error::other("codex subscription usage unavailable")
}
async fn rpc(
    input: &InputSender,
    events: &mut tokio::sync::broadcast::Receiver<ProcessEvent>,
    buffer: &mut Vec<u8>,
    id: i64,
    method: &str,
    params: Option<serde_json::Value>,
) -> io::Result<Vec<u8>> {
    let mut message = serde_json::json!({"method":method,"id":id});
    if let Some(params) = params {
        message["params"] = params;
    }
    let mut encoded = serde_json::to_vec(&message).map_err(|_| unavailable())?;
    encoded.push(b'\n');
    input.write(encoded).await.map_err(|_| unavailable())?;
    loop {
        while let Some(end) = buffer.iter().position(|byte| *byte == b'\n') {
            if end >= 4 * 1024 * 1024 {
                return Err(unavailable());
            }
            let line: Vec<u8> = buffer.drain(..=end).collect();
            let members = match crate::proto::wire::decode_go_json_members(&line) {
                Ok(Some(members)) => members,
                _ => continue,
            };
            let mut reply_id = None;
            let mut invalid_id = false;
            for (key, raw) in &members {
                if crate::proto::unicode::simple_fold_key(key)
                    == crate::proto::unicode::simple_fold_key("id")
                {
                    match serde_json::from_slice::<Option<i64>>(raw) {
                        Ok(id) => reply_id = id,
                        Err(_) => {
                            invalid_id = true;
                            break;
                        }
                    }
                }
            }
            if invalid_id || reply_id != Some(id) {
                continue;
            }
            if crate::proto::wire::last_go_raw_field(&members, "error").is_some() {
                return Err(unavailable());
            }
            return crate::proto::wire::last_go_raw_field(&members, "result")
                .map(Vec::from)
                .ok_or_else(unavailable);
        }
        if buffer.len() >= 4 * 1024 * 1024 {
            return Err(unavailable());
        }
        match events.recv().await {
            Ok(ProcessEvent::Output {
                stream: OutputStream::Stdout,
                bytes,
            }) => buffer.extend(bytes),
            Ok(_) => {}
            Err(_) => return Err(unavailable()),
        }
    }
}
use crate::proto::wire::{Field, GoWire, Schema};
const SCHEMAS: &[Schema] = &[
    Schema {
        name: "RawAccount",
        fields: &[Field {
            name: "account",
            kind: "*Account",
        }],
    },
    Schema {
        name: "Account",
        fields: &[
            Field {
                name: "type",
                kind: "string",
            },
            Field {
                name: "planType",
                kind: "string",
            },
        ],
    },
    Schema {
        name: "RawLimits",
        fields: &[Field {
            name: "rateLimits",
            kind: "*Limits",
        }],
    },
    Schema {
        name: "Limits",
        fields: &[
            Field {
                name: "primary",
                kind: "*RawWindow",
            },
            Field {
                name: "secondary",
                kind: "*RawWindow",
            },
            Field {
                name: "credits",
                kind: "*RawCredits",
            },
        ],
    },
    Schema {
        name: "RawWindow",
        fields: &[
            Field {
                name: "usedPercent",
                kind: "*float64",
            },
            Field {
                name: "windowDurationMins",
                kind: "int",
            },
            Field {
                name: "resetsAt",
                kind: "int64",
            },
        ],
    },
    Schema {
        name: "RawCredits",
        fields: &[
            Field {
                name: "hasCredits",
                kind: "bool",
            },
            Field {
                name: "unlimited",
                kind: "bool",
            },
            Field {
                name: "balance",
                kind: "string",
            },
        ],
    },
];
impl GoWire for RawAccount {
    const GO_TYPE: &'static str = "RawAccount";
    const SCHEMAS: &'static [Schema] = SCHEMAS;
}
impl GoWire for RawLimits {
    const GO_TYPE: &'static str = "RawLimits";
    const SCHEMAS: &'static [Schema] = SCHEMAS;
}
fn validate_account(raw: &[u8]) -> io::Result<Account> {
    let account: RawAccount = crate::proto::wire::decode(raw).map_err(|_| unavailable())?;
    account.chatgpt().ok_or_else(unavailable)
}
pub fn parse_usage(account: &[u8], limits: &[u8]) -> io::Result<CodexUsage> {
    let account = validate_account(account)?;
    let limits: RawLimits = crate::proto::wire::decode(limits).map_err(|_| unavailable())?;
    crate::core_provider_usage::official::usage(account, limits).ok_or_else(unavailable)
}

#[cfg(test)]
mod tests;
