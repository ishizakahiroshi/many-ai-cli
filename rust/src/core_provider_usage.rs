//! Offline interpretation of provider usage reports. No files, account
//! credentials, process launch or network access are needed here.
use serde::{Deserialize, Serialize};

#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Window {
    pub used_percent: f64,
    pub remaining_percent: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub window_minutes: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub resets_at: i64,
}
fn is_zero(value: &i64) -> bool {
    *value == 0
}
#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Credits {
    pub has_credits: bool,
    pub unlimited: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub balance: String,
}
#[derive(Clone, Default, Serialize, PartialEq)]
pub struct CodexUsage {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub primary: Option<Window>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secondary: Option<Window>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub plan_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credits: Option<Credits>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub credits_balance: String,
}
impl CodexUsage {
    fn new(
        primary: Option<Window>,
        secondary: Option<Window>,
        plan_type: String,
        credits: Option<Credits>,
    ) -> Self {
        let credits_balance = credits
            .as_ref()
            .filter(|c| c.has_credits && !c.unlimited)
            .map(|c| c.balance.clone())
            .unwrap_or_default();
        Self {
            primary,
            secondary,
            plan_type,
            credits,
            credits_balance,
        }
    }
}
pub mod official {
    use super::*;
    #[derive(Default, Deserialize)]
    #[serde(default)]
    pub struct RawAccount {
        account: Option<Account>,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    pub struct Account {
        #[serde(rename = "type")]
        kind: String,
        #[serde(rename = "planType")]
        plan_type: String,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    pub struct RawLimits {
        #[serde(rename = "rateLimits")]
        limits: Option<Limits>,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Limits {
        primary: Option<RawWindow>,
        secondary: Option<RawWindow>,
        credits: Option<RawCredits>,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct RawWindow {
        #[serde(rename = "usedPercent")]
        used: Option<f64>,
        #[serde(rename = "windowDurationMins")]
        minutes: i64,
        #[serde(rename = "resetsAt")]
        resets: i64,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct RawCredits {
        #[serde(rename = "hasCredits")]
        has: bool,
        unlimited: bool,
        balance: String,
    }
    impl RawAccount {
        pub fn chatgpt(self) -> Option<Account> {
            self.account.filter(|account| account.kind == "chatgpt")
        }
    }
    pub fn usage(account: Account, limits: RawLimits) -> Option<CodexUsage> {
        let limits = limits.limits?;
        let window = |value: Option<RawWindow>| -> Option<Window> {
            let value = value?;
            let used = value.used?;
            if !(0.0..=100.0).contains(&used) || value.minutes <= 0 {
                return None;
            }
            Some(Window {
                used_percent: used,
                remaining_percent: 100.0 - used,
                window_minutes: value.minutes,
                resets_at: value.resets,
            })
        };
        let primary = window(limits.primary);
        let secondary = window(limits.secondary);
        if primary.is_none() && secondary.is_none() {
            return None;
        }
        let credits = limits.credits.map(|value| Credits {
            has_credits: value.has,
            unlimited: value.unlimited,
            balance: value.balance,
        });
        Some(CodexUsage::new(
            primary,
            secondary,
            account.plan_type,
            credits,
        ))
    }
}
#[derive(Clone, Default, Serialize, PartialEq)]
pub struct GrokUsage {
    pub used_percent: f64,
    pub remaining_percent: f64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub period_start: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub period_end: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub period_type: String,
}
pub mod logs {
    use super::*;
    #[derive(Default, Deserialize)]
    #[serde(default)]
    pub struct RateLimits {
        primary: Option<RawWindow>,
        secondary: Option<RawWindow>,
        credits: Option<Credits>,
        plan_type: String,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct RawWindow {
        used_percent: f64,
        window_minutes: i64,
        resets_at: i64,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    pub struct GrokRecord {
        ts: String,
        msg: String,
        ctx: GrokContext,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct GrokContext {
        config: GrokConfig,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct GrokConfig {
        #[serde(rename = "creditUsagePercent")]
        used: Option<f64>,
        #[serde(rename = "currentPeriod")]
        period: GrokPeriod,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct GrokPeriod {
        start: String,
        end: String,
        #[serde(rename = "type")]
        kind: String,
    }
    fn convert_window(window: RawWindow) -> Option<Window> {
        if window.used_percent.is_nan() {
            return None;
        }
        let used = window.used_percent.clamp(0.0, 100.0);
        Some(Window {
            used_percent: used,
            remaining_percent: 100.0 - used,
            window_minutes: window.window_minutes,
            resets_at: window.resets_at,
        })
    }
    impl RateLimits {
        pub fn usage(self) -> CodexUsage {
            CodexUsage::new(
                self.primary.and_then(convert_window),
                self.secondary.and_then(convert_window),
                self.plan_type,
                self.credits,
            )
        }
    }
    impl GrokRecord {
        pub fn usage(self) -> Option<(String, GrokUsage)> {
            if self.msg != "billing: fetched credits config" {
                return None;
            }
            let used = self.ctx.config.used?.clamp(0.0, 100.0);
            let period = self.ctx.config.period;
            Some((
                self.ts,
                GrokUsage {
                    used_percent: used,
                    remaining_percent: 100.0 - used,
                    period_start: period.start,
                    period_end: period.end,
                    period_type: period.kind,
                },
            ))
        }
    }
}

pub mod relay {
    #[derive(Default, Clone, Debug, serde::Deserialize)]
    #[serde(default)]
    pub struct Numbers {
        pub input: i64,
        pub output: i64,
        pub cached: i64,
        pub total: i64,
        pub input_tokens: i64,
        pub output_tokens: i64,
        pub cached_input_tokens: i64,
        pub cached_tokens: i64,
        pub prompt_tokens: i64,
        pub completion_tokens: i64,
        pub total_tokens: i64,
        pub reasoning_output_tokens: i64,
    }
    #[derive(Default, Clone, Debug, serde::Deserialize)]
    #[serde(default)]
    pub struct Info {
        pub total_token_usage: Numbers,
        pub last_token_usage: Numbers,
        pub model_context_window: i64,
    }
    #[derive(Default, Clone, Debug, serde::Deserialize)]
    #[serde(default)]
    pub struct Payload {
        pub r#type: String,
        pub info: Info,
        pub model_context_window: i64,
    }
    #[derive(Default, Clone, Debug, serde::Deserialize)]
    #[serde(default)]
    pub struct Event {
        #[serde(flatten)]
        pub numbers: Numbers,
        pub timestamp: String,
        pub info: Info,
        pub usage: Numbers,
        pub payload: Payload,
        pub model_context_window: i64,
    }
    pub fn go_float_int(v: f64) -> i64 {
        if (-9223372036854775808.0..9223372036854775808.0).contains(&v) {
            v as i64
        } else {
            i64::MIN
        }
    }
    pub fn tokens(n: i64) -> String {
        if n >= 1_000_000 {
            format!("{:.1}M", n as f64 / 1_000_000.0)
        } else if n >= 1000 {
            format!("{:.1}k", n as f64 / 1000.0)
        } else {
            n.to_string()
        }
    }
    impl Numbers {
        fn resolve(&self) -> [i64; 5] {
            let input = first(&[self.input_tokens, self.input, self.prompt_tokens]);
            let output = first(&[self.output_tokens, self.output, self.completion_tokens]);
            let cache = first(&[self.cached_input_tokens, self.cached, self.cached_tokens]);
            let mut total = first(&[self.total_tokens, self.total]);
            if total == 0 && (input > 0 || output > 0) {
                total = input.wrapping_add(output);
            }
            [input, output, cache, total, self.reasoning_output_tokens]
        }
    }
    fn first(values: &[i64]) -> i64 {
        values.iter().copied().find(|v| *v != 0).unwrap_or(0)
    }
    fn positive(v: &[i64; 5]) -> bool {
        v[0] > 0 || v[1] > 0 || v[3] > 0
    }
    impl Event {
        pub fn resolve(&self) -> [i64; 6] {
            let merge = |v: [i64; 5], ctx| [v[0], v[1], v[2], v[3], ctx, v[4]];
            if self.payload.r#type == "token_count" {
                for u in [
                    &self.payload.info.total_token_usage,
                    &self.payload.info.last_token_usage,
                ] {
                    let v = u.resolve();
                    if positive(&v) {
                        return merge(
                            v,
                            first(&[
                                self.payload.info.model_context_window,
                                self.payload.model_context_window,
                            ]),
                        );
                    }
                }
            }
            for (u, ctx) in [
                (&self.numbers, self.model_context_window),
                (&self.info.total_token_usage, self.info.model_context_window),
                (&self.info.last_token_usage, self.info.model_context_window),
                (&self.usage, 0),
            ] {
                let v = u.resolve();
                if positive(&v) {
                    return merge(v, ctx);
                }
            }
            [0; 6]
        }
    }
}
