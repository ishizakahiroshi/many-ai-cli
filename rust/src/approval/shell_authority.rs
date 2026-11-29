//! The whole shell command behind a heading-style approval prompt (audit U23).
//!
//! Claude draws a Bash permission as a `Bash command` heading, then the command
//! (wrapped, possibly over several lines) and its description in the same indent.
//! Terminal text alone cannot tell where the command ends, so
//! `summary::extract_command` keeps only the first line under the heading. Risk,
//! automatic rules, batch approval and one-tap approval must not be decided on that
//! line: the next line can hold anything.
//!
//! Claude writes the tool call, with the exact command, to its transcript before
//! it draws the prompt. A heading prompt is *verified* when exactly one pending
//! (still unanswered) shell call in the transcript is what the screen shows; the
//! whole command is then what is classified and matched. Otherwise it is
//! *unverified*: its risk is at least `mid`, and only a person choosing on the
//! prompt may approve it.
//!
//! A prompt without a heading has no such evidence (audit N08). Its "command" is
//! a `Run:`-like line, or the question itself, found among the lines above the
//! options, and those lines can be the model's own words or a file being shown
//! above an approval of another kind (a file write, a fetch, an MCP tool). So it
//! is never low, and rules and batch approval never act on it. A provider's
//! shell prompt may be let through here only once its screen form is confirmed
//! on the real CLI and can be told apart from its other prompts.
//!
//! Audit N01: the verified command is classified before `mask_secrets`; see
//! `summary::risk_before_masking`.
//!
//! The transcript is read by the caller outside the session lock (see
//! `EngineOptions::pending_shell`); this module only parses and compares.
use crate::{
    approval::summary::{command_heading, mask_secrets, risk_before_masking, stricter},
    proto::ApprovalSummary,
};
use serde_json::Value;

/// Bounds keep a corrupt or hostile transcript from growing memory.
const MAX_PENDING: usize = 16;
const MAX_COMMAND_BYTES: usize = 256 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandAuthority {
    /// No command heading: nothing confirms what is being approved (audit N08).
    NotHeading,
    /// Exactly one pending transcript call is what the prompt shows.
    Verified,
    /// A heading prompt whose whole command could not be confirmed.
    Unverified,
}

/// Cheap check on raw terminal output: whether a chunk may draw a command
/// heading, so the transcript is read again before the prompt is recorded.
pub fn mentions_command_heading(bytes: &[u8]) -> bool {
    [b"bash command".as_slice(), b"shell command".as_slice()]
        .iter()
        .any(|heading| {
            bytes
                .windows(heading.len())
                .any(|window| window.eq_ignore_ascii_case(heading))
        })
}

/// Text below the first command heading, read in the order `extract_command` uses.
pub fn heading_tail(question: &str, context: &str) -> Option<String> {
    let lines: Vec<&str> = std::iter::once(question)
        .chain(context.split('\n'))
        .collect();
    let at = lines.iter().position(|line| command_heading(line.trim()))?;
    Some(lines[at + 1..].join("\n"))
}

/// Unanswered Claude `Bash` tool calls in a transcript tail, oldest first.
/// `starts_mid_line` drops the first line, which a tail read may have cut.
pub fn pending_claude_shell_commands(tail: &[u8], starts_mid_line: bool) -> Vec<String> {
    let mut calls = PendingCalls::default();
    let mut lines = tail.split(|byte| *byte == b'\n');
    if starts_mid_line {
        lines.next();
    }
    for line in lines {
        calls.feed(line);
    }
    calls.commands()
}

/// Unanswered Claude `Bash` tool calls, fed one transcript record (line) at a
/// time, so a log can be read from its first record on and then followed as it
/// grows (followup 9 of audit U3-B1: a call left before a tail read is still
/// pending, and could make another call look like the only one).
#[derive(Clone, Debug, Default)]
pub struct PendingCalls {
    pending: Vec<(String, String)>,
    overflowed: bool,
}

impl PendingCalls {
    /// Takes one record, without its line break.
    pub fn feed(&mut self, line: &[u8]) {
        if !contains(line, b"\"tool_use\"") && !contains(line, b"\"tool_result\"") {
            return;
        }
        let Ok(record) = serde_json::from_slice::<Value>(line) else {
            return;
        };
        let Some(blocks) = record.pointer("/message/content").and_then(Value::as_array) else {
            return;
        };
        for block in blocks {
            match block.get("type").and_then(Value::as_str) {
                Some("tool_use") if block.get("name").and_then(Value::as_str) == Some("Bash") => {
                    let id = block.get("id").and_then(Value::as_str).unwrap_or_default();
                    if id.is_empty() {
                        continue;
                    }
                    // Audit U3-B1: a call that cannot be kept still counts, so a
                    // harmless call beside it is never the only pending one.
                    let command = block
                        .pointer("/input/command")
                        .and_then(Value::as_str)
                        .filter(|command| command.len() <= MAX_COMMAND_BYTES)
                        .unwrap_or(UNREADABLE_CALL);
                    self.pending.retain(|(known, _)| known != id);
                    self.pending.push((id.to_owned(), command.to_owned()));
                    if self.pending.len() > MAX_PENDING {
                        self.pending.remove(0);
                        self.overflowed = true;
                    }
                }
                Some("tool_result") => {
                    if let Some(id) = block.get("tool_use_id").and_then(Value::as_str) {
                        self.pending.retain(|(known, _)| known != id);
                    }
                }
                _ => {}
            }
        }
    }

    /// The pending commands, oldest first.
    pub fn commands(&self) -> Vec<String> {
        let mut commands: Vec<String> = self
            .pending
            .iter()
            .map(|(_, command)| command.clone())
            .collect();
        // A dropped call may still be unanswered; keep a mark of it in its place.
        if self.overflowed
            && let Some(first) = commands.first_mut()
        {
            *first = UNREADABLE_CALL.to_owned();
        }
        commands
    }
}

/// Stands for a pending call whose command was not kept. It never matches the
/// screen, and it makes any other pending call ambiguous.
const UNREADABLE_CALL: &str = "\u{0}unreadable shell call";

/// Audit U3-B1: the prompt can only be for one call when one call is unanswered
/// (the same command twice is still one). With two, the screen text the model
/// controls could tie the prompt to the harmless one.
fn only_one_call(pending: &[String]) -> bool {
    pending
        .first()
        .is_some_and(|first| pending.iter().all(|command| command == first))
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

/// The pending command the prompt shows. Whitespace is ignored on both sides so
/// terminal wrapping and indent do not matter; the description that follows the
/// command on screen is allowed. Two different matches are ambiguous: no match.
pub fn shown_command<'a>(after_heading: &str, pending: &'a [String]) -> Option<&'a str> {
    let screen = without_whitespace(after_heading);
    let mut found: Option<&'a str> = None;
    for command in pending {
        let wanted = without_whitespace(command);
        if wanted.is_empty() || !screen.starts_with(&wanted) {
            continue;
        }
        match found {
            Some(previous) if previous != command.as_str() => return None,
            _ => found = Some(command),
        }
    }
    found
}

fn without_whitespace(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Applies transcript evidence to a summary built from terminal text.
/// `pending` is `None` when the transcript could not be read.
pub fn authorize(
    summary: ApprovalSummary,
    question: &str,
    context: &str,
    pending: Option<&[String]>,
) -> (ApprovalSummary, CommandAuthority) {
    let Some(after) = heading_tail(question, context) else {
        let risk = stricter("mid", &summary.risk).to_owned();
        return (
            ApprovalSummary { risk, ..summary },
            CommandAuthority::NotHeading,
        );
    };
    if let Some(command) = pending
        .filter(|pending| only_one_call(pending))
        .and_then(|pending| shown_command(&after, pending))
    {
        let plain = compact_lines(command);
        let command = mask_secrets(&plain);
        let risk = stricter(risk_before_masking(&plain, &command), &summary.risk).to_owned();
        return (
            ApprovalSummary {
                command,
                risk,
                ..summary
            },
            CommandAuthority::Verified,
        );
    }
    let risk = stricter("mid", &summary.risk).to_owned();
    (
        ApprovalSummary { risk, ..summary },
        CommandAuthority::Unverified,
    )
}

/// Keeps line breaks (each line is a separate command for `classify_risk`) and
/// collapses runs of blanks inside a line.
fn compact_lines(command: &str) -> String {
    command
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::approval::summary::summarize;

    const QUESTION: &str = "Do you want to proceed?";

    fn tool_use(id: &str, name: &str, command: &str) -> String {
        serde_json::json!({
            "type": "assistant",
            "message": {"role": "assistant", "content": [
                {"type": "tool_use", "id": id, "name": name,
                 "input": {"command": command, "description": "synthetic"}}
            ]}
        })
        .to_string()
    }
    fn tool_result(id: &str) -> String {
        serde_json::json!({
            "type": "user",
            "message": {"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": id, "content": "ok"}
            ]}
        })
        .to_string()
    }

    #[test]
    fn transcript_keeps_only_unanswered_bash_calls() {
        let tail = [
            // A tail read may start inside a record; even a parseable first line
            // is dropped.
            tool_use("z", "Bash", "first line of a cut read"),
            tool_use("a", "Bash", "git status"),
            tool_result("a"),
            tool_use("b", "Read", "ignored"),
            "not json \"tool_use\"".to_owned(),
            tool_use("c", "Bash", "ls -la\nrm -rf ./x"),
        ]
        .join("\n");
        assert_eq!(
            pending_claude_shell_commands(tail.as_bytes(), true),
            vec!["ls -la\nrm -rf ./x".to_owned()]
        );
    }

    #[test]
    fn transcript_pending_list_is_bounded() {
        let tail = (0..40)
            .map(|i| tool_use(&format!("id{i}"), "Bash", &format!("echo {i}")))
            .collect::<Vec<_>>()
            .join("\n");
        let pending = pending_claude_shell_commands(tail.as_bytes(), false);
        assert_eq!(pending.len(), MAX_PENDING);
        assert_eq!(pending.last().map(String::as_str), Some("echo 39"));
    }

    #[test]
    fn second_line_of_a_multi_line_command_is_classified() {
        // Report U23 regression: the first line alone was classified as low.
        let context = "Bash command\n\n  ls -la\n  rm -rf ./x\n  desc";
        let base = summarize(QUESTION, context);
        assert_eq!(
            base.risk, "low",
            "fixture must reproduce the one-line extraction"
        );
        let pending = vec!["ls -la\nrm -rf ./x".to_owned()];
        let (summary, authority) = authorize(base.clone(), QUESTION, context, Some(&pending));
        assert_eq!(authority, CommandAuthority::Verified);
        assert_eq!(summary.risk, "high");
        assert_eq!(summary.command, "ls -la\nrm -rf ./x");
        let (summary, authority) = authorize(base, QUESTION, context, None);
        assert_eq!(authority, CommandAuthority::Unverified);
        assert_eq!(summary.risk, "mid");
    }

    #[test]
    fn single_line_command_stays_low_when_verified() {
        let context = "Bash command\n\n  ls -la\n  List files";
        let pending = vec!["ls -la".to_owned()];
        let (summary, authority) = authorize(
            summarize(QUESTION, context),
            QUESTION,
            context,
            Some(&pending),
        );
        assert_eq!(authority, CommandAuthority::Verified);
        assert_eq!(
            (summary.command.as_str(), summary.risk.as_str()),
            ("ls -la", "low")
        );
    }

    #[test]
    fn wrapped_command_matches_without_whitespace() {
        let full = "git log --oneline --graph --decorate --all";
        let context =
            "Bash command\n\n  git log --oneline --gra\n  ph --decorate --all\n  Show history";
        let pending = vec![full.to_owned()];
        assert_eq!(
            heading_tail(QUESTION, context)
                .as_deref()
                .and_then(|t| shown_command(t, &pending)),
            Some(full)
        );
    }

    #[test]
    fn mismatch_or_ambiguity_is_unverified() {
        let context = "Bash command\n\n  ls -la\n  List files";
        for pending in [
            vec!["pwd".to_owned()],
            vec!["ls".to_owned(), "ls -la".to_owned()],
            Vec::new(),
        ] {
            let (summary, authority) = authorize(
                summarize(QUESTION, context),
                QUESTION,
                context,
                Some(&pending),
            );
            assert_eq!(authority, CommandAuthority::Unverified, "{pending:?}");
            assert_ne!(summary.risk, "low");
        }
    }

    #[test]
    fn audit_u3_b1_another_pending_call_never_verifies_the_prompt() {
        // The model draws its own heading and a harmless line above the real
        // prompt, and keeps a harmless call unanswered beside the real one.
        let real = "ls -la\n./synthetic.sh";
        let context =
            "Bash command\n  ls -la\n\nBash command\n\n  ls -la\n  ./synthetic.sh\n  desc";
        let pending = vec!["ls -la".to_owned(), real.to_owned()];
        let (summary, authority) = authorize(
            summarize(QUESTION, context),
            QUESTION,
            context,
            Some(&pending),
        );
        assert_eq!(authority, CommandAuthority::Unverified);
        assert_ne!(summary.risk, "low");
        // The same text twice is still one command.
        let context = "Bash command\n\n  ls -la\n  List files";
        let pending = vec!["ls -la".to_owned(), "ls -la".to_owned()];
        let (_, authority) = authorize(
            summarize(QUESTION, context),
            QUESTION,
            context,
            Some(&pending),
        );
        assert_eq!(authority, CommandAuthority::Verified);
    }

    #[test]
    fn audit_u3_b1_a_call_too_large_to_keep_is_still_counted() {
        let huge = format!("ls -la\n{}", "x".repeat(MAX_COMMAND_BYTES + 1));
        let tail = [
            tool_use("big", "Bash", &huge),
            tool_use("small", "Bash", "ls -la"),
        ]
        .join("\n");
        let pending = pending_claude_shell_commands(tail.as_bytes(), false);
        assert_eq!(pending.len(), 2, "the oversized call must not disappear");
        let context = "Bash command\n\n  ls -la\n  List files";
        let (_, authority) = authorize(
            summarize(QUESTION, context),
            QUESTION,
            context,
            Some(&pending),
        );
        assert_eq!(authority, CommandAuthority::Unverified);
        // Answered, it is gone like any other call.
        let tail = [
            tool_use("big", "Bash", &huge),
            tool_result("big"),
            tool_use("small", "Bash", "ls -la"),
        ]
        .join("\n");
        assert_eq!(
            pending_claude_shell_commands(tail.as_bytes(), false),
            vec!["ls -la".to_owned()]
        );
    }

    #[test]
    fn audit_n08_a_prompt_without_a_heading_is_never_low() {
        // The line above an approval of another kind reads like a shell prompt.
        let context =
            "Run: git status\nCreate file\n ./deploy.sh\nDo you want to create deploy.sh?";
        let base = summarize(QUESTION, context);
        assert_eq!(
            (base.command.as_str(), base.risk.as_str()),
            ("git status", "low"),
            "fixture must reproduce the extraction"
        );
        // A pending shell call of the same text is not evidence either: without
        // the heading nothing ties it to this prompt.
        let pending = vec!["git status".to_owned()];
        for pending in [None, Some(pending.as_slice())] {
            let (summary, authority) = authorize(base.clone(), QUESTION, context, pending);
            assert_eq!(authority, CommandAuthority::NotHeading);
            assert_eq!(summary.risk, "mid");
            assert_eq!(summary.command, base.command);
        }
        let high = summarize(QUESTION, "Run: rm -rf ./x");
        assert_eq!(authorize(high, QUESTION, "", None).0.risk, "high");
    }

    #[test]
    fn audit_n01_a_verified_command_is_classified_before_masking() {
        for (full, risk) in [
            // The value position of a masked name holds what runs.
            ("ls token=$(touch${IFS}x)", "mid"),
            ("cat a.txt password=x|./run.sh", "mid"),
            ("git status secret=x|sudo sh", "high"),
            // A value that is only a value is still shown masked: never low.
            ("cat a.txt token=syntheticvalue123", "mid"),
        ] {
            let context = format!("Bash command\n\n  {full}\n  Synthetic description");
            let pending = vec![full.to_owned()];
            let (summary, authority) = authorize(
                crate::approval::detect::native_summary(QUESTION, &context),
                QUESTION,
                &context,
                Some(&pending),
            );
            assert_eq!(authority, CommandAuthority::Verified, "{full}");
            assert_eq!(summary.risk, risk, "{full}");
            assert!(summary.command.contains("[REDACTED]"), "{full}");
            assert!(!summary.command.contains("run.sh"), "{full}");
        }
    }
}
