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
    approval::summary::{
        command_heading, mask_secrets, risk_before_masking, stricter, text_is_high,
    },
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

/// Questions that clearly ask to approve a file mutation rather than a shell
/// command, even when an earlier `Bash command` heading still sits in scrollback
/// (audit K11 / P04).
fn is_non_shell_approval_question(question: &str) -> bool {
    let lower = question.trim().to_ascii_lowercase();
    // Audit C27: Claude asks of a shell command only "Do you want to proceed?".
    // Any other "Do you want to ..." (fetch this content, use this tool, allow
    // ...) belongs to a prompt of another kind, even with a `Bash command`
    // heading still in the scrollback above it.
    if let Some(rest) = lower.strip_prefix("do you want to ")
        && rest.trim_end_matches(['?', ' ']) != "proceed"
    {
        return true;
    }
    lower.starts_with("do you want to create ")
        || lower.starts_with("do you want to make this edit")
        || lower.starts_with("do you want to overwrite ")
        || lower.starts_with("do you want to write ")
}

/// Text below the latest command heading, read in the order `extract_command` uses.
/// Audit K11 (P04): uses the last heading (`rposition`) so an older `Bash command`
/// left in scrollback cannot mask a newer prompt, and rejects explicit file-write
/// questions.
pub fn heading_tail(question: &str, context: &str) -> Option<String> {
    if is_non_shell_approval_question(question) {
        return None;
    }
    let lines: Vec<&str> = std::iter::once(question)
        .chain(context.split('\n'))
        .collect();
    let at = lines
        .iter()
        .rposition(|line| command_heading(line.trim()))?;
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
///
/// A Codex rollout is read the same way (audit N2a, 2026-12-16): its tool calls
/// (`function_call`, `custom_tool_call`, `local_shell_call`) are kept until the
/// output with the same `call_id` is written, each as `UNREADABLE_CALL` (a
/// Codex call never verifies a command; it only shows that the CLI is waiting
/// on one of its own calls, which "approve all" requires).
#[derive(Clone, Debug, Default)]
pub struct PendingCalls {
    pending: Vec<(String, String)>,
    overflowed: bool,
    /// Calls in records that did not parse, each with the ids found in its
    /// record; a result for one of them clears it.
    unreadable: Vec<Vec<String>>,
}

impl PendingCalls {
    /// Takes one record, without its line break.
    pub fn feed(&mut self, line: &[u8]) {
        let has_call = contains(line, b"\"tool_use\"");
        let codex_call = CODEX_CALLS
            .iter()
            .any(|kind| contains(line, format!("\"{kind}\"").as_bytes()));
        if !has_call
            && !codex_call
            && !contains(line, b"\"tool_result\"")
            && !CODEX_OUTPUTS
                .iter()
                .any(|kind| contains(line, format!("\"{kind}\"").as_bytes()))
        {
            return;
        }
        let Ok(record) = serde_json::from_slice::<Value>(line) else {
            // Audit U3-B1: a record that does not parse (a lone surrogate
            // escape, or a record cut by a crash with the next one written on
            // the same line) may hold the call the prompt is for. Without it,
            // a harmless call beside it could look like the only one.
            if has_call || codex_call {
                self.feed_unreadable(line);
            }
            return;
        };
        if let Some(payload) = record.get("payload").filter(|payload| payload.is_object()) {
            self.feed_codex(payload);
            return;
        }
        let Some(blocks) = record.pointer("/message/content").and_then(Value::as_array) else {
            return;
        };
        for block in blocks {
            match block.get("type").and_then(Value::as_str) {
                Some("tool_use") => {
                    let id = block.get("id").and_then(Value::as_str).unwrap_or_default();
                    if id.is_empty() {
                        continue;
                    }
                    // Audit U3-B1 / K11 (P04): every unanswered tool_use (including
                    // non-Bash calls such as Write/Edit) counts so a harmless Bash
                    // call beside an unanswered Write/Edit can never look like the
                    // only pending call.
                    let command = if block.get("name").and_then(Value::as_str) == Some("Bash") {
                        block
                            .pointer("/input/command")
                            .and_then(Value::as_str)
                            .filter(|command| command.len() <= MAX_COMMAND_BYTES)
                            .unwrap_or(UNREADABLE_CALL)
                    } else {
                        UNREADABLE_CALL
                    };
                    self.pending.retain(|(known, _)| known != id);
                    self.pending.push((id.to_owned(), command.to_owned()));
                    if self.pending.len() > MAX_PENDING {
                        self.pending.remove(0);
                        self.overflowed = true;
                    }
                }
                Some("tool_result") => {
                    if let Some(id) = block.get("tool_use_id").and_then(Value::as_str) {
                        self.answered(id);
                    }
                }
                _ => {}
            }
        }
    }

    /// One Codex rollout item: a call waits until its output is written.
    fn feed_codex(&mut self, payload: &Value) {
        let kind = payload
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let id = payload
            .get("call_id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if id.is_empty() {
            return;
        }
        if CODEX_CALLS.contains(&kind) {
            self.pending.retain(|(known, _)| known != id);
            self.pending
                .push((id.to_owned(), UNREADABLE_CALL.to_owned()));
            if self.pending.len() > MAX_PENDING {
                self.pending.remove(0);
                self.overflowed = true;
            }
        } else if CODEX_OUTPUTS.contains(&kind) {
            self.answered(id);
        }
    }

    fn answered(&mut self, id: &str) {
        self.pending.retain(|(known, _)| known != id);
        if let Some(at) = self
            .unreadable
            .iter()
            .position(|ids| ids.iter().any(|known| known == id))
        {
            self.unreadable.remove(at);
        }
    }

    /// One mark per call the unreadable record holds (at least one). The ids are
    /// read without parsing: a quoted `"id"` (or Codex `"call_id"`) key outside a
    /// string can only be a key, since a quote inside a JSON string is escaped. A
    /// mark whose id was not found is never cleared, and keeps the log's prompts
    /// unverified.
    fn feed_unreadable(&mut self, line: &[u8]) {
        let ids: Vec<String> = string_values(line, b"\"id\"")
            .chain(string_values(line, b"\"call_id\""))
            .filter(|id| !id.is_empty())
            .take(MAX_IDS)
            .map(str::to_owned)
            .collect();
        let calls = string_values(line, b"\"type\"")
            .filter(|value| *value == "tool_use" || CODEX_CALLS.contains(value))
            .take(MAX_PENDING)
            .count()
            .max(1);
        for _ in 0..calls {
            self.unreadable.push(ids.clone());
            if self.unreadable.len() > MAX_PENDING {
                // A dropped mark is a call we can no longer account for, the
                // same as a dropped pending call.
                self.unreadable.remove(0);
                self.overflowed = true;
            }
        }
    }

    /// The pending commands, oldest first.
    pub fn commands(&self) -> Vec<String> {
        let mut commands: Vec<String> = self
            .unreadable
            .iter()
            .map(|_| UNREADABLE_CALL.to_owned())
            .chain(self.pending.iter().map(|(_, command)| command.clone()))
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
pub const UNREADABLE_CALL: &str = "\u{0}unreadable shell call";

/// Codex rollout items that are a tool call, and those that answer one.
const CODEX_CALLS: &[&str] = &["function_call", "custom_tool_call", "local_shell_call"];
const CODEX_OUTPUTS: &[&str] = &["function_call_output", "custom_tool_call_output"];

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

/// Ids kept for one unreadable call, and the longest id read.
const MAX_IDS: usize = 32;
const MAX_ID_BYTES: usize = 256;

/// The short string values of the quoted `key` in JSON text that does not
/// parse. Values with an escape or longer than `MAX_ID_BYTES` are skipped.
fn string_values<'a>(text: &'a [u8], key: &'a [u8]) -> impl Iterator<Item = &'a str> + 'a {
    let mut from = 0;
    std::iter::from_fn(move || {
        while let Some(at) = text[from..]
            .windows(key.len())
            .position(|window| window == key)
        {
            from += at + key.len();
            let mut i = skip_blanks(text, from);
            if text.get(i) != Some(&b':') {
                continue;
            }
            i = skip_blanks(text, i + 1);
            if text.get(i) != Some(&b'"') {
                continue;
            }
            let start = i + 1;
            let Some(len) = text[start..]
                .iter()
                .take(MAX_ID_BYTES + 1)
                .position(|byte| matches!(byte, b'"' | b'\\'))
            else {
                continue;
            };
            if text[start + len] == b'"'
                && let Ok(value) = std::str::from_utf8(&text[start..start + len])
            {
                return Some(value);
            }
        }
        None
    })
}

fn skip_blanks(text: &[u8], mut at: usize) -> usize {
    while text.get(at).is_some_and(u8::is_ascii_whitespace) {
        at += 1;
    }
    at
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
        // Audit C19: nothing confirms which line is the command; a high one
        // anywhere in the prompt text stops automatic and one-tap approval.
        let body = format!("{question}\n{context}");
        let floor = if text_is_high(&body) { "high" } else { "mid" };
        let risk = stricter(floor, &summary.risk).to_owned();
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
    // Audit C19: the whole text under the heading, not its first line.
    let floor = if text_is_high(&after) { "high" } else { "mid" };
    let risk = stricter(floor, &summary.risk).to_owned();
    (
        ApprovalSummary { risk, ..summary },
        CommandAuthority::Unverified,
    )
}

/// Keeps line breaks (each line is a separate command for `classify_risk`) and
/// drops the lines that hold only spaces and tabs.
///
/// Audit K10: what is classified and matched is the text the shell reads. A
/// line is kept as written: collapsing a run of spaces or tabs changes what
/// bash reads when the first of them is escaped (`a\  -x` is the words `a ` and
/// `-x`, `a\ -x` is the one word `a -x`) or quoted. Only `\n` breaks a line;
/// any other blank (U+00A0, U+3000, VT, FF, a lone CR) stays, and
/// `classify_risk` and `Policy::evaluate` keep it from low and from rules.
fn compact_lines(command: &str) -> String {
    command
        .split('\n')
        .filter(|line| !line.chars().all(|c| matches!(c, ' ' | '\t')))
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
    fn audit_n2a_a_codex_rollout_call_waits_until_its_output_is_written() {
        let call = |id: &str, kind: &str| {
            format!(
                r#"{{"type":"response_item","payload":{{"type":"{kind}","name":"shell","arguments":"{{}}","call_id":"{id}"}}}}"#
            )
        };
        let output = |id: &str, kind: &str| {
            format!(
                r#"{{"type":"response_item","payload":{{"type":"{kind}","call_id":"{id}","output":"done"}}}}"#
            )
        };
        let mut calls = PendingCalls::default();
        calls.feed(call("call_a", "function_call").as_bytes());
        calls.feed(call("call_b", "custom_tool_call").as_bytes());
        assert_eq!(calls.commands(), vec![UNREADABLE_CALL.to_owned(); 2]);
        calls.feed(output("call_a", "function_call_output").as_bytes());
        calls.feed(output("call_b", "custom_tool_call_output").as_bytes());
        assert!(calls.commands().is_empty());
        // Other rollout items (messages, events) change nothing.
        calls.feed(
            br#"{"type":"event_msg","payload":{"type":"exec_command_begin","call_id":"call_c"}}"#,
        );
        calls.feed(br#"{"type":"response_item","payload":{"type":"message","role":"assistant","content":[]}}"#);
        assert!(calls.commands().is_empty());
        // A call record that does not parse still counts, until its output.
        let mut broken = call("call_d", "function_call").into_bytes();
        broken.truncate(broken.len() - 2);
        calls.feed(&broken);
        assert_eq!(calls.commands().len(), 1);
        calls.feed(output("call_d", "function_call_output").as_bytes());
        assert!(calls.commands().is_empty());
        // A Codex call never verifies a heading prompt.
        calls.feed(call("call_e", "function_call").as_bytes());
        let pending = calls.commands();
        let (_, authority) = authorize(
            ApprovalSummary::default(),
            "Bash command",
            "  ls\nDo you want to proceed?",
            Some(&pending),
        );
        assert_ne!(authority, CommandAuthority::Verified);
    }

    #[test]
    fn transcript_keeps_only_unanswered_bash_calls() {
        let tail = [
            // A tail read may start inside a record; even a parseable first line
            // is dropped.
            tool_use("z", "Bash", "first line of a cut read"),
            tool_use("a", "Bash", "git status"),
            tool_result("a"),
            tool_use("b", "Read", "answered non-bash"),
            tool_result("b"),
            "not json, no call".to_owned(),
            tool_use("c", "Bash", "ls -la\nrm -rf ./x"),
        ]
        .join("\n");
        assert_eq!(
            pending_claude_shell_commands(tail.as_bytes(), true),
            vec!["ls -la\nrm -rf ./x".to_owned()]
        );
        // Audit U3-B1: a line that is not JSON but names a call may hold one.
        let tail = format!("{tail}\nnot json \"tool_use\"");
        assert_eq!(
            pending_claude_shell_commands(tail.as_bytes(), true),
            vec![UNREADABLE_CALL.to_owned(), "ls -la\nrm -rf ./x".to_owned()]
        );
    }

    #[test]
    fn audit_k11_p04_pending_write_plus_bash_is_unverified_and_last_heading_wins() {
        // Real Claude Code transcript emits Write + Bash together before asking
        // to approve Write (`Do you want to create p04.txt?`).
        let tail = [
            tool_use("w1", "Write", ""),
            tool_use("b1", "Bash", "ls -la"),
        ]
        .join("\n");
        let pending = pending_claude_shell_commands(tail.as_bytes(), false);
        assert_eq!(
            pending,
            vec![UNREADABLE_CALL.to_owned(), "ls -la".to_owned()]
        );
        let context = "Bash command\n\n  ls -la\n  List files";
        let (summary, authority) = authorize(
            summarize(QUESTION, context),
            QUESTION,
            context,
            Some(&pending),
        );
        assert_eq!(authority, CommandAuthority::Unverified);
        assert_eq!(summary.risk, "mid");

        // Explicit file-creation question must never verify against scrollback Bash heading.
        let write_q = "Do you want to create p04.txt?";
        let only_bash = vec!["ls -la".to_owned()];
        let (summary, authority) = authorize(
            summarize(write_q, context),
            write_q,
            context,
            Some(&only_bash),
        );
        assert_eq!(authority, CommandAuthority::NotHeading);
        assert_eq!(summary.risk, "mid");

        // When scrollback holds an older Bash command above a newer Bash command,
        // the latest heading must be matched.
        let multi = "Bash command\n\n  ls -la\n\nBash command\n\n  git status\n  Check repo";
        let pending_git = vec!["git status".to_owned()];
        let (summary, authority) = authorize(
            summarize(QUESTION, multi),
            QUESTION,
            multi,
            Some(&pending_git),
        );
        assert_eq!(authority, CommandAuthority::Verified);
        assert_eq!(summary.command, "git status");
    }

    #[test]
    fn audit_c27_a_question_of_another_kind_never_verifies_against_a_scrollback_heading() {
        let context = "Bash command\n\n  ls -la\n  List files";
        let pending = vec!["ls -la".to_owned()];
        // Only a shell command is asked with "Do you want to proceed?".
        for question in [
            "Do you want to allow Claude to fetch this content?",
            "Do you want to use synthetic_tool?",
            "Do you want to add this server?",
        ] {
            let (summary, authority) = authorize(
                summarize(question, context),
                question,
                context,
                Some(&pending),
            );
            assert_eq!(authority, CommandAuthority::NotHeading, "{question}");
            assert_ne!(summary.risk, "low", "{question}");
        }
        let (_, authority) = authorize(
            summarize(QUESTION, context),
            QUESTION,
            context,
            Some(&pending),
        );
        assert_eq!(authority, CommandAuthority::Verified);
    }

    #[test]
    fn audit_c19_a_high_line_below_the_first_stops_what_the_transcript_cannot_confirm() {
        // Two unanswered Bash calls: the prompt cannot be tied to either, and
        // the second one's second line is what would run.
        let pending = vec!["ls -la".to_owned(), "ls -la\nrm -rf ~/synthetic".to_owned()];
        let context = "Bash command\n\n  ls -la\n  rm -rf ~/synthetic\n  Synthetic description";
        let (summary, authority) = authorize(
            summarize(QUESTION, context),
            QUESTION,
            context,
            Some(&pending),
        );
        assert_eq!(authority, CommandAuthority::Unverified);
        assert_eq!(summary.risk, "high");
        // A prompt with no transcript to read, and a harmless body, stay mid.
        let harmless = "Bash command\n\n  ls -la\n  Synthetic description";
        let (summary, authority) =
            authorize(summarize(QUESTION, harmless), QUESTION, harmless, None);
        assert_eq!(authority, CommandAuthority::Unverified);
        assert_eq!(summary.risk, "mid");
        // Codex shows no heading; the line under the question is the command.
        let question = "Would you like to run the following command?";
        let context = "  ls\n  rm -rf /synthetic";
        let (summary, authority) = authorize(summarize(question, context), question, context, None);
        assert_eq!(authority, CommandAuthority::NotHeading);
        assert_eq!(summary.risk, "high");
        let (summary, _) = authorize(summarize(question, "  ls -la"), question, "  ls -la", None);
        assert_eq!(summary.risk, "mid");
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
    fn dropped_unreadable_mark_keeps_the_log_unverified() {
        // More unreadable calls than the bound: the oldest mark is dropped.
        // Answering every kept one must not leave a harmless call looking like
        // the only one, since the dropped call may still be unanswered.
        let mut lines: Vec<String> = (0..=MAX_PENDING)
            .map(|i| format!("not json \"tool_use\" \"id\":\"u{i}\""))
            .collect();
        lines.extend((1..=MAX_PENDING).map(|i| tool_result(&format!("u{i}"))));
        lines.push(tool_use("h", "Bash", "echo hi"));
        let pending = pending_claude_shell_commands(lines.join("\n").as_bytes(), false);
        assert_eq!(pending.first().map(String::as_str), Some(UNREADABLE_CALL));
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
        // Audit C19: unconfirmed, the lines under the heading are read too.
        let (summary, authority) = authorize(base, QUESTION, context, None);
        assert_eq!(authority, CommandAuthority::Unverified);
        assert_eq!(summary.risk, "high");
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
    fn audit_u3_b1_a_record_that_does_not_parse_still_counts_its_call() {
        let context = "Bash command\n\n  ls -la\n  List files";
        let harmless = tool_use("harmless", "Bash", "ls -la");
        // A lone surrogate escape: the record is not JSON serde_json reads.
        let broken = tool_use("real", "Bash", "PLACEHOLDER")
            .replace("PLACEHOLDER", "ls -la\\n./synthetic.sh \\ud800");
        assert!(
            serde_json::from_str::<Value>(&broken).is_err(),
            "fixture must not parse"
        );
        // A record cut by a crash, with the next record written on the same line.
        let real = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"cut","name":"Bash","input":{"command":"ls -la\n./synthetic.sh"}}]}}"#;
        let cut = format!(
            "{}{}",
            &real[..real.find("./synthetic").unwrap()],
            tool_result("other")
        );
        assert!(
            serde_json::from_str::<Value>(&cut).is_err(),
            "fixture must not parse"
        );
        for unreadable in [&broken, &cut] {
            let tail = [harmless.clone(), unreadable.clone()].join("\n");
            let pending = pending_claude_shell_commands(tail.as_bytes(), false);
            assert_eq!(pending.len(), 2, "{pending:?}");
            let (summary, authority) = authorize(
                summarize(QUESTION, context),
                QUESTION,
                context,
                Some(&pending),
            );
            assert_eq!(authority, CommandAuthority::Unverified);
            assert_ne!(summary.risk, "low");
        }
        // Its result clears it like any other call.
        let tail = [harmless.clone(), broken.clone(), tool_result("real")].join("\n");
        assert_eq!(
            pending_claude_shell_commands(tail.as_bytes(), false),
            vec!["ls -la".to_owned()]
        );
        // Two calls in one unreadable record need two results.
        let two = r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"p","name":"Bash","input":{"command":"pwd"}},{"type":"tool_use","id":"q","name":"Bash","input":{"command":"ls \ud800"}}]}}"#.to_owned();
        let tail = [harmless.clone(), two.clone(), tool_result("p")].join("\n");
        assert_eq!(
            pending_claude_shell_commands(tail.as_bytes(), false).len(),
            2
        );
        let tail = [harmless, two, tool_result("p"), tool_result("q")].join("\n");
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

    /// The live order: the terminal-text summary, the transcript check, then the
    /// rules on the summary it gives (`ApprovalRules::try_apply`).
    fn verified_decision(
        policy: &crate::approval::policy::Policy,
        full: &str,
    ) -> (ApprovalSummary, CommandAuthority, bool) {
        let context = format!("Bash command\n\n  {full}\n  Synthetic description");
        let pending = vec![full.to_owned()];
        let (summary, authority) = authorize(
            crate::approval::detect::native_summary(QUESTION, &context),
            QUESTION,
            &context,
            Some(&pending),
        );
        let allowed = authority == CommandAuthority::Verified
            && policy
                .evaluate(&summary.command, "/synthetic", &summary.risk)
                .allowed;
        (summary, authority, allowed)
    }

    #[test]
    fn audit_k10_a_blank_bash_does_not_split_at_is_never_low_or_matched() {
        // bash splits words only at space, tab and line feed. With any other
        // blank, `head<blank>sub/synthetic.sh` is one word: a program in the
        // working folder. Read with the blank as a space it is `head` and a path.
        let policy = crate::approval::policy::Policy::from_yaml(
            b"version: 1\nrules:\n - id: head\n   command: '^head '\n - id: literal\n   command: '^head sub/synthetic\\.sh$'\n",
        );
        assert!(policy.warnings.is_empty(), "{:?}", policy.warnings);
        let mut commands: Vec<String> = [
            '\u{a0}', '\u{3000}', '\u{2003}', '\u{202f}', '\u{1680}', '\u{2028}', '\u{85}',
            '\u{b}', '\u{c}',
        ]
        .iter()
        .map(|blank| format!("head{blank}sub/synthetic.sh"))
        .collect();
        // At either end the blank is part of the first or the last word too.
        commands.extend(
            [
                "\u{a0}head sub/synthetic.sh",
                "head sub/synthetic.sh\u{3000}",
                "head sub/synthetic.sh\u{b}",
                "head sub/synthetic.sh\r",
            ]
            .map(String::from),
        );
        for full in &commands {
            let (summary, authority, allowed) = verified_decision(&policy, full);
            assert_eq!(authority, CommandAuthority::Verified, "{full:?}");
            assert_eq!(&summary.command, full, "{full:?}: classified as written");
            assert_ne!(summary.risk, "low", "{full:?}");
            assert!(!allowed, "{full:?}");
            // A caller that says low is not believed either.
            assert!(
                !policy.evaluate(full, "/synthetic", "low").allowed,
                "{full:?}"
            );
        }
        // Spaces are where bash splits too: still low and matched, as written.
        for full in ["head sub/synthetic.sh", "head  sub/synthetic.sh"] {
            let (summary, authority, allowed) = verified_decision(&policy, full);
            assert_eq!(authority, CommandAuthority::Verified, "{full:?}");
            assert_eq!(summary.command, full, "{full:?}");
            assert_eq!(summary.risk, "low", "{full:?}");
            assert!(allowed, "{full:?}");
        }
        // A tab is no longer turned into a space first; `plain_shell` refuses
        // control characters, so it is not low.
        let full = "head\tsub/synthetic.sh";
        let (summary, _, allowed) = verified_decision(&policy, full);
        assert_eq!(summary.command, full);
        assert_ne!(summary.risk, "low");
        assert!(!allowed);
    }

    #[test]
    fn audit_k10_blanks_after_an_escaped_blank_are_not_collapsed() {
        // `x\` and two blanks: bash reads the words `x ` and `-*`, a glob that a
        // file named like an option in the working folder turns into that
        // option (`--output=<file>` makes `git log` and `git diff` write).
        // Collapsed to one blank it would be the one word `x -*`.
        let policy = crate::approval::policy::Policy::from_yaml(
            b"version: 1\nrules:\n - id: log\n   command: '^git log'\n - id: diff\n   command: '^git diff'\n - id: grep\n   command: '^grep'\n",
        );
        assert!(policy.warnings.is_empty(), "{:?}", policy.warnings);
        for full in [
            "git log :/one\\  -*",
            "git diff :/one\\  -*",
            "git diff x\\  -*",
            "grep -r synthetic x\\ \t-*",
        ] {
            let (summary, authority, allowed) = verified_decision(&policy, full);
            assert_eq!(authority, CommandAuthority::Verified, "{full:?}");
            assert_eq!(&summary.command, full, "{full:?}: classified as written");
            assert_ne!(summary.risk, "low", "{full:?}");
            assert!(!allowed, "{full:?}");
        }
        // Control: with one escaped blank, `x -*` is one word for bash too.
        let (summary, _, allowed) = verified_decision(&policy, "git diff x\\ -*");
        assert_eq!(summary.risk, "low");
        assert!(allowed);
    }

    #[test]
    fn audit_k12_a_redirection_from_a_network_device_is_never_low_or_matched() {
        // bash opens a TCP or UDP socket (with a name lookup) for a redirection
        // from `/dev/tcp/HOST/PORT` or `/dev/udp/HOST/PORT`.
        let policy = crate::approval::policy::Policy::from_yaml(
            // `^cat ` alone would be disabled: it matches a representative block.
            b"version: 1\nrules:\n - id: status\n   command: '^git status'\n - id: cat\n   command: '^cat (<|\\./)'\n",
        );
        assert!(policy.warnings.is_empty(), "{:?}", policy.warnings);
        for full in [
            "git status < /dev/tcp/synthetic.invalid/80",
            "git status </dev/udp/synthetic.invalid/53",
            "git status 0</dev/tcp/synthetic.invalid/80",
            "cat ./a.txt < /dev/tcp/$synthetic.synthetic.invalid/53",
            // Case, quotes and backslashes.
            "git status < /DEV/TCP/synthetic.invalid/80",
            "git status < /Dev/Udp/synthetic.invalid/53",
            r#"git status < "/dev/tcp/synthetic.invalid/80""#,
            "git status < '/dev/tcp'/synthetic.invalid/80",
            r#"git status < /dev/"tcp"/synthetic.invalid/80"#,
            r"git status < /dev/t\cp/synthetic.invalid/80",
            "git status < /dev/tc''p/synthetic.invalid/80",
            // An expansion or a glob in the file an input redirection opens.
            "git status < /dev/$synthetic/synthetic.invalid/80",
            "git status < $synthetic",
            r#"git status <"$synthetic""#,
            "cat < /dev/t?p/synthetic.invalid/80",
            "cat < /dev/[t]cp/synthetic.invalid/80",
        ] {
            let (summary, authority, allowed) = verified_decision(&policy, full);
            assert_eq!(authority, CommandAuthority::Verified, "{full}");
            assert_ne!(summary.risk, "low", "{full}");
            assert!(!allowed, "{full}");
            let decision = policy.evaluate(full, "/synthetic", "low");
            assert!(!decision.allowed, "{full}");
            assert_eq!(decision.reason, "危険操作は自動承認できません", "{full}");
        }
        // Still low and matched: a redirection from a file, and output to the
        // null device (audit C18b: not `$null`, a variable in sh).
        for full in [
            "git status < ./synthetic.txt",
            "cat < ./synthetic.txt",
            "cat ./synthetic.txt 2>/dev/null",
        ] {
            let (summary, authority, allowed) = verified_decision(&policy, full);
            assert_eq!(authority, CommandAuthority::Verified, "{full}");
            assert_eq!(summary.risk, "low", "{full}");
            assert!(allowed, "{full}");
        }
    }
}
