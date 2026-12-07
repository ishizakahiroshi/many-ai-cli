//! Provider-neutral approval facts/risk, ported from internal/approval/summary.go.
use crate::proto::ApprovalSummary;
use regex::Regex;
use std::{collections::HashSet, sync::LazyLock};
static PREFIX: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"(?i)^(?-u:\s)*(?:run|command|bash command|shell command)(?-u:\s)*:(?-u:\s)*(.+)$",
        r"(?i)^(?-u:\s)*not in allowlist(?-u:\s)*:(?-u:\s)*(.+)$",
        r"(?i)^(?-u:\s)*(?:execute|executing)(?-u:\s)+(.+)$",
    ]
    .map(|p| Regex::new(p).unwrap())
    .into()
});
static HIGH: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
 r"(?i)(?-u:\b)rm(?-u:\s)+(?:-[a-z]*r[a-z]*|--recursive)",
 r"(?i)(?-u:\b)(?:chmod|chown)(?-u:\s)+(?:-[a-z]*r[a-z]*|--recursive)",
 r"(?i)(?-u:\b)remove-item(?-u:\b)[^\n]*-recurse",
 r"(?i)(?-u:\b)(?:curl|wget|iwr|invoke-webrequest)(?-u:\b)[^\n]*\|(?-u:\s)*(?:sudo(?-u:\s)+)?(?:sh|bash|zsh|python[0-9.]*|perl|node|pwsh|powershell|iex)(?-u:\b)",
 r"(?i)(?-u:\b)git(?-u:\s)+reset(?-u:\s)+--hard(?-u:\b)",r"(?i)(?-u:\b)git(?-u:\s)+clean(?-u:\s)+-",r"(?i)(?-u:\b)git(?-u:\s)+push(?-u:\b)[^\n]*(?:--force|--force-with-lease|(?-u:\s)-f(?-u:\b))",
 r"(?i)(?-u:\b)(?:sudo|doas)(?-u:\s)",r"(?i)(?-u:\b)(?:mkfs[^\t\n\f\r ]*|shutdown|reboot|halt|poweroff)(?-u:\b)",r"(?i)(?-u:\b)dd(?-u:\s)+[^\n]*(?-u:\b)of=",r"(?i)(?:^|(?-u:\s))(?:del|rmdir)(?-u:\s)+/s(?-u:\b)",r"(?i)(?-u:\b)format(?-u:\s)+[a-z]:"
].map(|p|Regex::new(p).unwrap()).into()
});
static FIND_EFFECT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?-u:\b)find(?-u:\b)[^\n]*(?-u:\s)-(?:exec|execdir|ok|okdir|delete|fls|fprint|fprint0|fprintf)(?-u:\b)",
    )
    .unwrap()
});
static GIT_OUTPUT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?-u:\b)git(?-u:\b)[^\n]*(?-u:\s)--output(?-u:\b)").unwrap());
static GIT_BRANCH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?-u:\s)*git(?-u:\s)+branch(?:(?-u:\s)|$)").unwrap());
static EXTERNAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(?:^|(?-u:\s))["']?--(?:pre|hostname-bin)(?:=|(?-u:\s)|["']|$)"#).unwrap()
});
static PATHS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(?:[a-z]:[\\/][^\t\n\f\r '"`<>|]+|(?:\.\.?[\\/]|/)[^\t\n\f\r '"`<>|]+|\*\.[a-z0-9_-]+)"#)
        .unwrap()
});
static SPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?-u:\s)+").unwrap());
fn compact(s: &str) -> String {
    SPACE.replace_all(s, " ").trim().to_owned()
}

pub fn command_from_line(line: &str) -> Option<String> {
    PREFIX
        .iter()
        .find_map(|p| p.captures(line.trim()).map(|c| c[1].to_owned()))
}
pub(crate) fn command_heading(line: &str) -> bool {
    matches!(
        line.trim_end_matches(':').trim().to_lowercase().as_str(),
        "bash command" | "shell command"
    )
}
pub fn extract_command(question: &str, context: &str) -> String {
    let lines: Vec<_> = std::iter::once(question)
        .chain(context.split('\n'))
        .collect();
    let mut candidates = Vec::new();
    let mut seen = HashSet::new();
    for (i, raw) in lines.iter().enumerate() {
        let line = raw.trim();
        let candidate = if let Some(c) = command_from_line(line) {
            Some(c)
        } else if command_heading(line) {
            lines[i + 1..]
                .iter()
                .map(|s| s.trim())
                .find(|s| !s.is_empty() && !command_heading(s))
                .map(|s| command_from_line(s).unwrap_or_else(|| s.to_owned()))
        } else {
            None
        };
        if let Some(candidate) = candidate {
            let c = compact(&candidate);
            if !c.is_empty() && seen.insert(c.clone()) {
                candidates.push(c);
            }
        }
    }
    if candidates.is_empty() {
        compact(question)
    } else {
        candidates.join("\n")
    }
}
pub fn summarize(question: &str, context: &str) -> ApprovalSummary {
    let command = extract_command(question, context);
    let risk = classify_risk(&command).into();
    let mut paths = Vec::new();
    let mut seen = HashSet::new();
    let text = format!("{command}\n{context}");
    for found in PATHS.find_iter(&text) {
        let path = found
            .as_str()
            .trim_end_matches(['.', ',', ';', ':', ')', ']', '}']);
        if !path.is_empty() && seen.insert(path.to_lowercase()) {
            paths.push(path.into());
        }
        if paths.len() == 4 {
            break;
        }
    }
    ApprovalSummary {
        command,
        paths,
        risk,
        raw: context.trim().into(),
    }
}
pub fn has_external_command_option(command: &str) -> bool {
    EXTERNAL.is_match(command)
}
pub fn classify_risk(command: &str) -> &'static str {
    let value = command.trim().to_lowercase();
    if value.is_empty() {
        return "mid";
    }
    let signals = [
        "rm -rf",
        "rmdir /s",
        "del /s",
        "remove-item -recurse",
        "git reset --hard",
        "git clean -",
        "push --force",
        "push -f",
        "sudo ",
        "doas ",
        "mkfs",
        "dd ",
        "shutdown",
        "reboot",
        "format ",
        "curl |",
        "wget |",
        "chmod -r",
        "chown -r",
    ];
    if HIGH.iter().any(|p| p.is_match(&value)) || signals.iter().any(|s| value.contains(s)) {
        return "high";
    }
    if has_write_redirect(&value)
        || is_git_branch_mutation(&value)
        || FIND_EFFECT.is_match(&value)
        || GIT_OUTPUT.is_match(&value)
        || EXTERNAL.is_match(&value)
        || names_network_device(&value)
        || ["$(", "`", "<(", "=(", "@("]
            .iter()
            .any(|s| value.contains(s))
    {
        return "mid";
    }
    let low = [
        "cat ",
        "head ",
        "tail ",
        "ls",
        "dir",
        "pwd",
        "git status",
        "git diff",
        "git log",
        "git show",
        "git branch",
        "find ",
        "rg ",
        "grep ",
        "type ",
    ];
    // Audit N07: `split_segments` only knows plain quoting. Low is an allowlist:
    // anything it cannot be sure to cut the way the shell does is not low.
    // Audit K10: nor a blank bash keeps inside a word, read on the text before
    // `trim`; without one, every blank left below is a space.
    if !plain_shell(&value) || has_ambiguous_blank(command) {
        return "mid";
    }
    // Audit U3-S1: the option patterns above read the text as written, but the
    // shell removes quotes and backslashes first ("-exec", -'exec', -ex\ec,
    // --p''re=). Check them again on the words the program receives. Write
    // redirection stays a check on the text as written: `cat \> file` is a
    // literal `>`. A word the text cannot tell (an expansion, a glob that can
    // start an option) is not low, and a branch change after `;` is not either.
    let words = shell_words(&value);
    if HIGH.iter().any(|p| p.is_match(&words.text))
        || signals.iter().any(|s| words.text.contains(s))
    {
        return "high";
    }
    if words.unknown
        || mutates_branch_in_any_segment(&value)
        || FIND_EFFECT.is_match(&words.text)
        || GIT_OUTPUT.is_match(&words.text)
        || EXTERNAL.is_match(&words.text)
        || names_network_device(&words.text)
    {
        return "mid";
    }
    let mut saw_low = false;
    for segment in split_segments(&value) {
        let s = segment.trim();
        if s.is_empty() {
            continue;
        }
        // A low prefix must end at a word boundary: "git diff" is low, but
        // "git difftool -x ./tool", "lsof" and "dirname" are not (audit U24).
        if low.iter().any(|p| {
            let p = p.trim();
            s == p
                || s.strip_prefix(p)
                    .is_some_and(|rest| rest.starts_with(|c: char| c.is_whitespace()))
        }) {
            saw_low = true;
        } else {
            return "mid";
        }
    }
    if saw_low { "low" } else { "mid" }
}
/// Whether `split_segments` reads this text the way every supported shell does
/// (audit N07). Refused, because they start a construct it does not model or one
/// that shells read differently: a line break or other control character; outside
/// quotes `#` (comment), `( ) { }` (grouping, PowerShell expression, zsh glob
/// qualifier) and `$'` / `$"` (ANSI-C and locale quoting); `${` outside single
/// quotes; a backslash before a quote (an escape in sh, an ordinary character in
/// PowerShell and cmd); and a quote left open.
fn plain_shell(value: &str) -> bool {
    if value.chars().any(char::is_control) {
        return false;
    }
    let bytes = value.as_bytes();
    let mut quote = 0;
    for (i, &c) in bytes.iter().enumerate() {
        let next = bytes.get(i + 1).copied();
        if quote == b'\'' {
            if c == b'\'' {
                quote = 0;
            }
            continue;
        }
        if c == b'\\' && matches!(next, Some(b'\'' | b'"')) {
            return false;
        }
        if c == b'$' && next == Some(b'{') {
            return false;
        }
        if quote == b'"' {
            if c == b'"' {
                quote = 0;
            }
            continue;
        }
        match c {
            b'#' | b'(' | b')' | b'{' | b'}' => return false,
            b'$' if matches!(next, Some(b'\'' | b'"')) => return false,
            b'\'' | b'"' => quote = c,
            _ => {}
        }
    }
    quote == 0
}
/// Audit K10: whether the text holds a blank that `char::is_whitespace` (so
/// `trim`, `split_whitespace` and the word checks here) reads as a word break
/// but bash does not: U+00A0, U+3000 and the other Unicode blanks, and VT, FF
/// and CR. bash splits words only at space, tab and line feed.
pub(crate) fn has_ambiguous_blank(text: &str) -> bool {
    text.chars()
        .any(|c| c.is_whitespace() && !matches!(c, ' ' | '\t' | '\n'))
}
/// Audit K12: bash opens a TCP or UDP connection, with a name lookup, for a
/// redirection to or from `/dev/tcp/HOST/PORT` or `/dev/udp/HOST/PORT`. Read in
/// any case, on the text as written and on the words after quote removal.
pub(crate) fn names_network_device(text: &str) -> bool {
    text.as_bytes().windows(8).any(|window| {
        window.eq_ignore_ascii_case(b"/dev/tcp") || window.eq_ignore_ascii_case(b"/dev/udp")
    })
}
/// The words of a command after POSIX quote removal (audit U3-S1), joined by one
/// space, with `;`, `|`, `&` and redirection operators outside quotes kept as
/// words of their own.
pub(crate) struct ShellWords {
    pub(crate) text: String,
    /// The same words cut into commands at `;`, `|` and `&` outside quotes.
    pub(crate) segments: Vec<String>,
    /// Some word the program receives cannot be read from the text: a glob
    /// (`*`, `?`, `[` outside quotes) in a word that starts with `-` or at the
    /// start of a word can match a file named like an option, and a parameter
    /// expansion (`$@`, `$9`, `$name` outside single quotes) can be empty and
    /// join the two halves of an option word, or hold one. The target of an
    /// output redirection (`>"$null"`) is not a word the program receives. The
    /// target of an input redirection is the file the shell opens, and with an
    /// expansion or a glob it can be any file, `/dev/tcp/...` too (audit K12).
    pub(crate) unknown: bool,
}
/// Whether the character after a `$` (outside single quotes) starts an expansion.
/// A `$` before a space, a quote or the end of the text stays a literal `$`.
fn starts_expansion(next: Option<char>) -> bool {
    next.is_some_and(|c| c.is_ascii_alphanumeric() || "_@*#?-$!{([".contains(c))
}
/// Whether an unquoted `[` that starts a word can match a name starting with
/// `-`. `rest` is the text after the `[`. Without a closing `]` the `[` is an
/// ordinary character. A set that is negated, names `-`, uses a class or holds
/// a quote or a backslash is taken as able to match it.
fn bracket_can_match_dash(mut rest: impl Iterator<Item = char>) -> bool {
    let mut set = Vec::new();
    loop {
        match rest.next() {
            None => return false,
            Some('\'' | '"' | '\\' | '[' | '$') => return true,
            Some(c) if c.is_whitespace() || matches!(c, ';' | '|' | '&' | '<' | '>') => {
                return false;
            }
            Some(']') if !set.is_empty() => break,
            Some(c) => set.push(c),
        }
    }
    if matches!(set.first(), Some('!' | '^')) {
        return true;
    }
    set.iter().enumerate().any(|(i, &c)| {
        c == '-' && (i == 0 || i + 1 == set.len() || (set[i - 1] <= '-' && '-' <= set[i + 1]))
    })
}
pub(crate) fn shell_words(command: &str) -> ShellWords {
    #[derive(Default)]
    struct Word {
        text: String,
        started: bool,
        glob: bool,
        leading_glob: bool,
        expansion: bool,
    }
    impl Word {
        fn push(&mut self, c: char) {
            self.started = true;
            self.text.push(c);
        }
    }
    #[derive(Clone, Copy)]
    enum Redirect {
        Input,
        Output,
    }
    #[derive(Default)]
    struct Words {
        done: Vec<String>,
        segments: Vec<String>,
        current: Vec<String>,
        unknown: bool,
        redirect_target: Option<Redirect>,
    }
    impl Words {
        fn finish(&mut self, word: &mut Word) {
            let word = std::mem::take(word);
            if !word.started {
                return;
            }
            let unknown = match std::mem::take(&mut self.redirect_target) {
                Some(Redirect::Output) => false,
                Some(Redirect::Input) => word.expansion || word.glob,
                None => {
                    word.expansion || word.leading_glob || (word.glob && word.text.starts_with('-'))
                }
            };
            if unknown {
                self.unknown = true;
            }
            self.push(word.text);
        }
        fn push(&mut self, text: String) {
            self.done.push(text.clone());
            self.current.push(text);
        }
        fn end_segment(&mut self) {
            self.redirect_target = None;
            let current = std::mem::take(&mut self.current);
            if !current.is_empty() {
                self.segments.push(current.join(" "));
            }
        }
    }
    let mut out = Words::default();
    let mut word = Word::default();
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                word.started = true;
                for q in chars.by_ref() {
                    if q == '\'' {
                        break;
                    }
                    word.push(q);
                }
            }
            '"' => {
                word.started = true;
                while let Some(q) = chars.next() {
                    match q {
                        '"' => break,
                        '\\' => match chars.peek().copied() {
                            Some(n @ ('$' | '`' | '"' | '\\')) => {
                                chars.next();
                                word.push(n);
                            }
                            Some('\n') => {
                                chars.next();
                            }
                            _ => word.push('\\'),
                        },
                        '$' => {
                            word.expansion |= starts_expansion(chars.peek().copied());
                            word.push(q);
                        }
                        _ => word.push(q),
                    }
                }
            }
            '\\' => match chars.next() {
                Some('\n') | None => {}
                Some(n) => word.push(n),
            },
            ';' | '|' | '&' => {
                out.finish(&mut word);
                out.end_segment();
                out.done.push(c.to_string());
            }
            '>' | '<' => {
                // `2>` keeps the descriptor as its own word; the next word is
                // where the output goes (or the input comes from), not an
                // argument.
                out.finish(&mut word);
                let mut operator = c.to_string();
                while let Some(&n) = chars.peek() {
                    if !matches!(n, '>' | '<' | '&' | '|') {
                        break;
                    }
                    operator.push(n);
                    chars.next();
                }
                out.redirect_target = Some(if operator.contains('>') {
                    Redirect::Output
                } else {
                    Redirect::Input
                });
                out.push(operator);
            }
            c if c.is_whitespace() => out.finish(&mut word),
            '$' => {
                word.expansion |= starts_expansion(chars.peek().copied());
                word.push(c);
            }
            '*' | '?' | '[' => {
                word.glob = true;
                if word.text.is_empty() && (c != '[' || bracket_can_match_dash(chars.clone())) {
                    word.leading_glob = true;
                }
                word.push(c);
            }
            c => word.push(c),
        }
    }
    out.finish(&mut word);
    out.end_segment();
    ShellWords {
        text: out.done.join(" "),
        segments: out.segments,
        unknown: out.unknown,
    }
}
/// Whether any command in the text changes a branch (`git status; git branch -D
/// x`). `is_git_branch_mutation` reads one command from the start of the text.
/// Both the commands as written and the commands after quote removal are read.
pub(crate) fn mutates_branch_in_any_segment(value: &str) -> bool {
    split_segments(value)
        .into_iter()
        .any(is_git_branch_mutation)
        || shell_words(value)
            .segments
            .iter()
            .any(|segment| is_git_branch_mutation(segment))
}
fn rank(risk: &str) -> u8 {
    match risk {
        "low" => 0,
        "high" => 2,
        _ => 1,
    }
}
/// The higher of two risks.
pub(crate) fn stricter<'a>(left: &'a str, right: &'a str) -> &'a str {
    if rank(right) > rank(left) {
        right
    } else {
        left
    }
}
/// The risk of a command that is shown as `shown` after `mask_secrets` (audit
/// N01). It is classified before masking: masking replaces a whole `name=value`
/// value, and that value can hold a substitution, a pipe or a second command. A
/// command masking changed is never low, so no rule, batch or stored literal is
/// ever decided on text that differs from what runs.
pub(crate) fn risk_before_masking(plain: &str, shown: &str) -> &'static str {
    let risk = stricter(classify_risk(plain), classify_risk(shown));
    if plain == shown {
        risk
    } else {
        stricter("mid", risk)
    }
}
fn split_segments(value: &str) -> Vec<&str> {
    let bytes = value.as_bytes();
    let (mut start, mut quote, mut escaped) = (0, 0, false);
    let mut result = Vec::new();
    for (i, &c) in bytes.iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        if quote == b'\'' {
            if c == b'\'' {
                quote = 0;
            }
            continue;
        }
        if quote == b'"' {
            if c == b'\\' {
                escaped = true;
            } else if c == b'"' {
                quote = 0;
            }
            continue;
        }
        match c {
            b'\\' => {
                escaped = !bytes
                    .get(i + 1)
                    .is_some_and(|c| matches!(c, b'&' | b'|' | b';'));
            }
            b'\'' | b'"' => quote = c,
            b';' | b'\n' | b'|' | b'&' if !(c == b'&' && i > 0 && bytes[i - 1] == b'>') => {
                result.push(&value[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    result.push(&value[start..]);
    result
}
pub fn has_write_redirect(command: &str) -> bool {
    let bytes = command.as_bytes();
    let (mut quote, mut escaped) = (0, false);
    for (i, &c) in bytes.iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        if quote == b'\'' {
            if c == b'\'' {
                quote = 0;
            }
            continue;
        }
        if quote == b'"' {
            if c == b'\\' {
                escaped = true;
            } else if c == b'"' {
                quote = 0;
            }
            continue;
        }
        match c {
            b'\\' => {
                let path = i > 0
                    && !matches!(
                        bytes[i - 1],
                        b' ' | b'\t'
                            | b'\n'
                            | b'\r'
                            | b';'
                            | b'|'
                            | b'&'
                            | b'('
                            | b')'
                            | b'<'
                            | b'>'
                    );
                escaped = !(bytes.get(i + 1) == Some(&b'>') && path);
            }
            b'^' => escaped = true,
            b'\'' | b'"' => quote = c,
            b'>' if !safe_redirect_target(&command[i + 1..]) => return true,
            _ => {}
        }
    }
    false
}
fn safe_redirect_target(after: &str) -> bool {
    let target = after
        .strip_prefix('>')
        .unwrap_or(after)
        .trim_start_matches([' ', '\t']);
    if let Some(rest) = target.strip_prefix('&') {
        return rest.starts_with('-') || rest.as_bytes().first().is_some_and(u8::is_ascii_digit);
    }
    let mut target = target;
    if let Some(quote) = target.chars().next().filter(|c| *c == '\'' || *c == '"') {
        if let Some(end) = target[1..].find(quote) {
            target = &target[1..end + 1];
        } else {
            return false;
        }
    } else if let Some(end) = target.find([' ', '\t', '\r', '\n', ';', '|', '&', '>']) {
        target = &target[..end];
    }
    matches!(
        target.trim().to_lowercase().as_str(),
        "/dev/null" | "nul" | "$null"
    )
}
pub fn is_git_branch_mutation(command: &str) -> bool {
    let command = command.trim();
    let Some(found) = GIT_BRANCH.find(command) else {
        return false;
    };
    let mut words = command[found.end()..].split_whitespace();
    let mut allow = false;
    while let Some(token) = words.next() {
        if token == "--" {
            return !allow;
        }
        if token.starts_with("--") {
            let (name, value) = token
                .split_once('=')
                .map(|(a, _)| (a, true))
                .unwrap_or((token, false));
            match name {
                "--all" | "--remotes" | "--verbose" | "--show-current" | "--no-color"
                | "--omit-empty" => {}
                "--list" => allow = true,
                "--format" | "--column" | "--sort" | "--color" | "--contains" | "--no-contains"
                | "--merged" | "--no-merged" | "--points-at" => {
                    if !value && words.next().is_none() {
                        return true;
                    }
                }
                _ => return true,
            }
        } else if let Some(flags) = token.strip_prefix('-') {
            if flags.is_empty() || flags.chars().any(|c| !"aAvVrRlL".contains(c)) {
                return true;
            }
            allow = true;
        } else if !allow {
            return true;
        }
    }
    false
}

// Provider adapter masking differs from transcript/sessionlog masking. Keep its
// exact thresholds and replacement labels rather than silently sharing patterns.
static BEARER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?-u:\b)(Bearer(?-u:\s)+)[A-Za-z0-9_\-\.]{8,}").unwrap());
static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(?-u:\b)((?:api[_-]?key|token|secret|password|auth|private[_-]?key)(?-u:\s)*[:=](?-u:\s)*["']?)([^"'\t\n\f\r ,;]{6,})(["']?)"#).unwrap()
});
static KNOWN_TOKEN: LazyLock<Regex> =
    LazyLock::new(|| {
        Regex::new(&format!("{}|{}", crate::hub::child_token::REDACTION_PATTERN,
        r"(?-u:\b)(?:sk-[A-Za-z0-9_-]{16,}|ghp_[A-Za-z0-9_-]{16,}|xox[baprs]-[A-Za-z0-9_-]{16,})"))
    .unwrap()
    });
pub fn mask_secrets(text: &str) -> String {
    let text = BEARER.replace_all(text, "${1}[REDACTED]");
    let text = SECRET.replace_all(&text, "${1}[REDACTED]${3}");
    KNOWN_TOKEN
        .replace_all(&text, "[REDACTED_TOKEN]")
        .into_owned()
}

#[cfg(test)]
mod audit_n07_n01_tests {
    use super::{classify_risk, mask_secrets, risk_before_masking, split_segments};

    #[test]
    fn low_is_only_for_text_the_segment_splitter_reads_like_the_shell() {
        // Each of these was one low segment: the splitter lost count of the
        // quotes, or did not know the construct, and never saw the second command.
        for command in [
            // (a) ANSI-C quoting: `\'` does not end the string in bash.
            r"ls $'\'' ; ./run.sh ; echo '",
            r"git status $'a\'b' ; ./run.sh '",
            // (b) a comment holding a quote, then another line.
            "git status # it's fine\n./run.sh\n# it's done",
            "ls -la # don't\n./run.sh '",
            // (c) a PowerShell expression in argument position.
            "ls (./run.ps1)",
            "dir -Path (Invoke-Thing)",
            "type {./run.ps1}",
            // A backslash before a quote ends the string in PowerShell and cmd.
            r#"ls "a\" ; ./run.exe ; "b\" "c""#,
            // Locale quoting, parameter expansion with operators, zsh qualifiers.
            r#"ls $"a""#,
            r#"cat "${x@P}""#,
            "ls *(e:./run.sh:)",
            // Never one line.
            "git status\ngit status",
            "git status\r\ngit diff",
            "ls -la\u{1b}[2K",
            // A quote left open.
            "cat 'a",
            r#"cat "a"#,
        ] {
            assert_eq!(classify_risk(command), "mid", "{command:?}");
        }
        assert_eq!(
            split_segments(r"ls $'\'' ; ./run.sh ; echo '").len(),
            1,
            "fixture must reproduce the lost quote"
        );
        // Still low: ordinary quoting, globs, pipes between low commands, and
        // the same characters where they are only characters.
        for command in [
            "git status",
            "ls -la",
            "cat 'a (1).txt'",
            r#"cat "a {b} #c.txt""#,
            "grep 'end$' a.txt",
            r#"grep "end$" a.txt"#,
            "rg 'fn main\\(\\)' src",
            r"cat C:\synthetic\a.txt",
            "git log --oneline | head -n 5",
            "git branch --list f*",
            "cat a >\"$null\"",
            "cat \\> file",
        ] {
            assert_eq!(classify_risk(command), "low", "{command:?}");
        }
    }

    #[test]
    fn a_command_masking_changed_is_never_low_and_keeps_the_risk_of_what_runs() {
        for (plain, risk) in [
            ("ls token=$(./run.sh)", "mid"),
            ("cat a.txt password=x|./run.sh", "mid"),
            ("git status secret=x|sudo sh", "high"),
            ("ls api_key=x&&rm${IFS}-rf${IFS}./x", "mid"),
            ("cat a.txt auth:x>./owned.txt", "mid"),
            ("cat a.txt token=syntheticvalue123", "mid"),
            ("cat a.txt sk-syntheticsyntheticsynthetic", "mid"),
        ] {
            let shown = mask_secrets(plain);
            assert_ne!(shown, plain, "{plain}");
            assert_eq!(
                classify_risk(&shown),
                "low",
                "{plain}: the masked text alone must be low for this to be a test"
            );
            assert_eq!(risk_before_masking(plain, &shown), risk, "{plain}");
        }
        for plain in ["git status", "cat ./a.txt"] {
            assert_eq!(risk_before_masking(plain, &mask_secrets(plain)), "low");
        }
    }
}

#[cfg(test)]
mod audit_u3_s1_tests {
    use super::classify_risk;

    #[test]
    fn an_option_word_split_by_quotes_or_backslashes_is_read_as_the_shell_reads_it() {
        // The shell removes the quotes and backslashes before the program sees
        // the word, so each of these runs an external program or writes a file.
        for command in [
            r#"git status; find . "-exec" ./synthetic.sh ";""#,
            "find . -'exec' sh ./synthetic.sh ';'",
            r"find . -ex\ec sh ./synthetic.sh \;",
            r#"find . "-delete""#,
            "rg --p''re=./synthetic.sh needle",
            r#"rg --hostname-b""in=./synthetic.sh needle"#,
            "git log --out''put=./synthetic.txt",
            r"git diff --outpu\t=./synthetic.txt",
            // A glob in an option word can become `-exec` from a file name.
            "find . -exe? sh ./synthetic.sh",
        ] {
            assert_ne!(classify_risk(command), "low", "{command:?}");
        }
        // Still low: quoting that does not change an option name.
        for command in [
            r#"git log --format="%h %s""#,
            "grep 'end$' a.txt",
            "cat \\> file",
            r#"cat "a>b""#,
            "find . -name '*.rs'",
            "git branch --list f*",
        ] {
            assert_eq!(classify_risk(command), "low", "{command:?}");
        }
    }

    #[test]
    fn an_expansion_or_a_leading_glob_can_turn_a_word_into_an_option() {
        // An empty parameter expansion joins the two halves of an option word,
        // and a glob at the start of a word can match a file named like an
        // option. Neither can be read from the text, so neither is low.
        for command in [
            r"git status; find . -e$@xec sh ./synthetic.sh \;",
            r"find . -e$9xec sh ./synthetic.sh \;",
            "git status; find . -de$@lete",
            r#"find . "-e$@xec" sh ./synthetic.sh \;"#,
            "rg --p$@re=./synthetic.sh needle",
            "git log --out$@put=./synthetic.txt",
            "rg $synthetic needle",
            r"find . ?exec sh ./synthetic.sh \;",
            r"find . [-]exec sh ./synthetic.sh \;",
            r"find . *xec sh ./synthetic.sh \;",
            r"find . ''?exec sh ./synthetic.sh \;",
            r#"find . ["-"]exec sh ./synthetic.sh \;"#,
            r"find . [!a]exec sh ./synthetic.sh \;",
            r"find . [+-/]exec sh ./synthetic.sh \;",
            "rg * needle",
            // A branch change after `;` is not low either.
            "git status; git branch -D synthetic",
            "git log -1 && git branch -m synthetic",
        ] {
            assert_ne!(classify_risk(command), "low", "{command:?}");
        }
        // Still low: a `$` the shell keeps as it is, a glob that cannot start an
        // option, and a branch listing after `;`.
        for command in [
            "grep end$ a.txt",
            "grep 'a$b' a.txt",
            "ls ./*.rs",
            "ls [a-z]*.rs",
            "rg [synthetic] needle",
            "git status; git branch --list",
            "git status; git branch",
        ] {
            assert_eq!(classify_risk(command), "low", "{command:?}");
        }
    }
}

#[cfg(test)]
mod word_boundary_tests {
    use super::classify_risk;

    #[test]
    fn low_prefixes_end_at_a_word_boundary() {
        // Audit U24: "git diff" as a prefix used to make difftool low.
        for command in [
            "git difftool -y -x 'bash /tmp/p.sh' HEAD~1 HEAD",
            "git difftool --extcmd=sh",
            "git difftool -x sh",
            "lsof -i",
            "dirname ./a",
            "git diff-tree HEAD",
        ] {
            assert_eq!(classify_risk(command), "mid", "{command}");
        }
        for command in [
            "git diff",
            "git diff HEAD~1",
            "ls",
            "ls -la",
            "pwd",
            "cat ./a.txt",
            "git status --short",
        ] {
            assert_eq!(classify_risk(command), "low", "{command}");
        }
    }
}
