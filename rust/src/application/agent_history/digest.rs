//! The two lines a conversation card shows, taken from the AI CLI's own
//! record: the first thing the person asked and the last thing said. Read-only,
//! masked like the chat view, and bounded (the head until the first request,
//! the tail from the end), so a list of many conversations stays quick.
use super::{AgentHistory, ResumeSource, declared, discovery, opencode_store};
use crate::{
    application::session_observations::subagents::open_artifact,
    approval::transcript::parser::{AgentChatMessage, ParseState, ProviderFormat},
    proto::core::TranscriptSessionIdentity,
};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
};

const REQUEST_CHARS: usize = 120;
const LINE_CHARS: usize = 160;
/// How far into a record the first request is looked for.
const HEAD_MAX: u64 = 2 * 1024 * 1024;
/// The tail windows tried in turn until one holds something said.
const TAIL_STEPS: [u64; 3] = [64 * 1024, 512 * 1024, 4 * 1024 * 1024];

/// What one conversation record says about itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConversationDigest {
    /// The first thing the person asked (commands and the CLI's own notes are
    /// not requests); empty when the record holds none in the part read.
    pub first_request: String,
    pub last_line: String,
    /// The whole record was read and nobody said anything in it (only commands).
    pub silent: bool,
}

/// The CLIs' own commands that open no conversation.
const INFO_COMMANDS: &[&str] = &[
    "/agents",
    "/clear",
    "/config",
    "/context",
    "/cost",
    "/doctor",
    "/effort",
    "/exit",
    "/fast",
    "/help",
    "/hooks",
    "/ide",
    "/login",
    "/logout",
    "/mcp",
    "/memory",
    "/model",
    "/new",
    "/permissions",
    "/plugin",
    "/quit",
    "/resume",
    "/stats",
    "/status",
    "/theme",
    "/usage",
    "/vim",
];

/// Whether a typed line is one of those commands.
pub(crate) fn is_info_command(text: &str) -> bool {
    text.split_whitespace()
        .next()
        .is_some_and(|word| INFO_COMMANDS.contains(&word))
}

/// Text the CLI writes under the person's name, or around a command.
fn is_note(text: &str) -> bool {
    const NOTES: &[&str] = &[
        "<local-command",
        "<command-",
        "<bash-",
        "<environment_context",
        "<user_instructions",
        "<permissions",
        "<turn_aborted",
        "<system",
        "Caveat:",
        "[Request interrupted",
        "Base directory for this skill:",
        "# AGENTS.md instructions",
        "This session is being continued",
        "No response requested",
    ];
    let text = text.trim_start();
    NOTES.iter().any(|note| text.starts_with(note))
}

fn one_line(text: &str, max: usize) -> String {
    let text = crate::storage::mask_secrets(text);
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(max) {
        Some((cut, _)) => format!("{}…", &line[..cut]),
        None => line,
    }
}

impl ConversationDigest {
    /// Takes in one message of a record read oldest first.
    fn take(&mut self, role: &str, text: &str) {
        let text = text.trim();
        if text.is_empty() || is_note(text) {
            return;
        }
        if self.first_request.is_empty() && role == "user" {
            self.first_request = one_line(text, REQUEST_CHARS);
        }
        self.last_line = one_line(text, LINE_CHARS);
    }
}

/// Something the person asked, not a command or a note.
pub(super) fn is_request(message: &AgentChatMessage) -> bool {
    message.role == "user" && !is_info_command(&message.text) && !is_note(&message.text)
}

fn parse_line(
    state: &mut ParseState,
    format: ProviderFormat,
    line: &[u8],
) -> Vec<AgentChatMessage> {
    // Claude marks the text it adds itself (skill bodies, caveats).
    if matches!(format, ProviderFormat::Claude)
        && [&b"\"isMeta\":true"[..], b"\"isCompactSummary\":true"]
            .iter()
            .any(|mark| line.windows(mark.len()).any(|w| w == *mark))
    {
        return Vec::new();
    }
    state.begin_batch();
    state.parse_record(format, line);
    state.output_messages()
}

/// The first request, reading forward only as far as it.
fn head(file: &mut File, format: ProviderFormat) -> io::Result<(String, bool)> {
    let mut reader = BufReader::with_capacity(64 * 1024, file.take(HEAD_MAX + 1));
    let mut state = ParseState::new(8, 8 * 1024 * 1024);
    let (mut line, mut read, mut said) = (Vec::new(), 0u64, false);
    loop {
        line.clear();
        let n = reader.read_until(b'\n', &mut line)?;
        if n == 0 {
            return Ok((String::new(), !said && read <= HEAD_MAX));
        }
        read += n as u64;
        for message in parse_line(&mut state, format, &line) {
            if is_note(&message.text) {
                continue;
            }
            said = true;
            if message.role == "user" && !message.text.trim().is_empty() {
                return Ok((one_line(&message.text, REQUEST_CHARS), false));
            }
        }
    }
}

/// The last thing said, reading back from the end.
fn tail(file: &mut File, format: ProviderFormat) -> io::Result<String> {
    let size = file.metadata()?.len();
    for window in TAIL_STEPS {
        let start = size.saturating_sub(window);
        file.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::new();
        (&mut *file).take(window).read_to_end(&mut bytes)?;
        let mut lines = bytes.split(|b| *b == b'\n');
        if start > 0 {
            lines.next();
        }
        let mut state = ParseState::new(8, 8 * 1024 * 1024);
        let mut last = String::new();
        for line in lines {
            for message in parse_line(&mut state, format, line) {
                let text = message.text.trim();
                if !text.is_empty() && !is_note(text) {
                    last = one_line(text, LINE_CHARS);
                }
            }
        }
        if !last.is_empty() || start == 0 {
            return Ok(last);
        }
    }
    Ok(String::new())
}

impl AgentHistory {
    /// The digest of this session's record; `None` when the record cannot be
    /// found or read (which says nothing about what was in it).
    pub fn conversation_digest(
        &self,
        identity: &TranscriptSessionIdentity,
    ) -> Option<ConversationDigest> {
        // A CLI that names no conversation is read only once one is known:
        // the nearest record is not necessarily this session's.
        if let Some(source) = ResumeSource::of(&identity.provider) {
            let messages = self.store_messages(identity, source)?;
            let mut digest = ConversationDigest::default();
            let mut commands = false;
            for message in &messages {
                if message.role == "user" && is_info_command(&message.text) {
                    commands = true;
                } else {
                    digest.take(&message.role, &message.text);
                }
            }
            if commands && !messages.iter().any(is_request) {
                digest = ConversationDigest {
                    silent: true,
                    ..Default::default()
                };
            }
            return Some(digest);
        }
        if let Some(t) = declared::declaration(&identity.provider)
            && let Some(reader) = t.reader.as_ref()
        {
            let messages = if reader.format == "opencode_sqlite" {
                let path = declared::shared_file(&self.paths, identity, &t)?;
                opencode_store::read_messages(&self.paths, &path, identity).ok()??
            } else {
                let path = declared::find(&self.paths, identity, &t)?;
                declared::read_messages(&self.paths, &path, reader).ok()?
            };
            // Never `silent`: a declared reader that understands nothing
            // looks the same as an empty conversation.
            let mut digest = ConversationDigest::default();
            for message in &messages {
                digest.take(&message.role, &message.text);
            }
            return Some(digest);
        }
        let format = ProviderFormat::for_provider(&identity.provider)?;
        let path = discovery::structured_path(&self.paths, identity)?;
        // Codex is found by its start time; with a known conversation id, a
        // file that is not that conversation's is not this session's record.
        if format == ProviderFormat::Codex
            && !identity.agent_session_id.is_empty()
            && !path
                .file_name()
                .is_some_and(|n| n.to_string_lossy().contains(&identity.agent_session_id))
        {
            return None;
        }
        let mut file = open_artifact(&self.paths, &path).ok()?;
        let (first_request, silent) = head(&mut file, format).ok()?;
        let last_line = if silent {
            String::new()
        } else {
            tail(&mut file, format).ok()?
        };
        Some(ConversationDigest {
            first_request,
            last_line,
            silent,
        })
    }

    /// Claude writes `<conversation id>.jsonl` under the folder's project
    /// directory: whether that directory is there to be looked into.
    pub fn claude_records_readable(&self, identity: &TranscriptSessionIdentity) -> bool {
        ProviderFormat::for_provider(&identity.provider) == Some(ProviderFormat::Claude)
            && !identity.agent_session_id.is_empty()
            && discovery::home(&identity.claude_dir, &identity.home_dir, ".claude").is_some_and(
                |root| {
                    discovery::claude_dirs(&root, &identity.cwd)
                        .iter()
                        .any(|dir| discovery::existing_dir(&self.paths, dir))
                },
            )
    }
}
