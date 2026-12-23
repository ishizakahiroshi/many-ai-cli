//! The recent conversations: every conversation a person had, closed ones
//! included, one card each (`GET /api/session-cards?view=all`). Listing starts
//! nothing.
//!
//! - One conversation is one card: the rows that continued each other
//!   (`resumed_from`) or name the same conversation id of one AI CLI.
//! - A conversation with a row still open is in the live list, not here.
//! - A conversation in which only commands were typed is left out, and only
//!   when that is known: what cannot be read is shown.
//! - The title and last line come from the AI CLI's own record. They are read
//!   once per stopped state and kept on the row; a listing spends a bounded
//!   time on rows not read yet and reads the rest in the background
//!   (`pending`). They are kept on the row only when the person turned
//!   `hub.save_conversation_lines` on; otherwise in this process's memory, and
//!   the database holds none.
use super::resume::{SessionCard, has_input, rivalled};
use super::*;
use crate::{
    application::agent_history::{AgentHistory, LocateCache, ResumeSource, is_info_command},
    approval::transcript::parser::ProviderFormat,
    proto::core::{DbSessionId, SessionCardDigest, SessionCardRow, SessionStorage, StorageError},
};
use serde::Serialize;
use std::{
    collections::HashMap,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

pub const DEFAULT_LIMIT: usize = 20;
pub const MAX_LIMIT: usize = 10_000;
pub const MAX_QUERY: usize = 200;
/// How long one listing reads records before leaving the rest to the background.
const INLINE_BUDGET: Duration = Duration::from_millis(700);
/// Raised when the way a record is read changes, so kept lines are read again.
const DIGEST_VERSION: &str = "3";
#[derive(Debug, Serialize)]
pub struct ConversationList {
    pub ok: bool,
    pub view: &'static str,
    pub limit: usize,
    /// Conversations in all, pinned ones included.
    pub total: usize,
    /// Those the filter keeps (`total` without one), pinned ones included.
    pub matched: usize,
    /// Conversations whose record is still to be read: ask again shortly.
    pub pending: usize,
    /// Pinned conversations, all of them, outside `limit`.
    pub pinned: Vec<SessionCard>,
    /// The others, newest first, at most `limit`.
    pub cards: Vec<SessionCard>,
}

/// The rows of one conversation, as indexes into the newest-first list.
struct Group {
    members: Vec<usize>,
    /// The row the card stands for: the newest one no other row continued.
    tip: usize,
}

fn find(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

/// Conversations in the order of their newest row.
fn group(rows: &[SessionCardRow]) -> Vec<Group> {
    let by_id: HashMap<DbSessionId, usize> =
        rows.iter().enumerate().map(|(i, r)| (r.id, i)).collect();
    let mut parent: Vec<usize> = (0..rows.len()).collect();
    let mut continued = vec![false; rows.len()];
    let mut by_conversation: HashMap<(&str, &str), usize> = HashMap::new();
    for (i, row) in rows.iter().enumerate() {
        let id = row.agent_session_id.trim();
        let join = |parent: &mut [usize], other: usize| {
            let (a, b) = (find(parent, i), find(parent, other));
            parent[a.max(b)] = a.min(b);
        };
        if let Some(&from) = row.resumed_from.and_then(|from| by_id.get(&from)) {
            // A CLI that moved on to another conversation inside a continued
            // session (`/clear`) leaves the earlier one its own card.
            let before = rows[from].agent_session_id.trim();
            if id.is_empty() || before.is_empty() || id == before {
                continued[from] = true;
                join(&mut parent, from);
            }
        }
        if !id.is_empty() {
            match by_conversation.entry((row.provider.as_str(), id)) {
                std::collections::hash_map::Entry::Occupied(first) => {
                    join(&mut parent, *first.get())
                }
                std::collections::hash_map::Entry::Vacant(slot) => {
                    slot.insert(i);
                }
            }
        }
    }
    let mut at: HashMap<usize, usize> = HashMap::new();
    let mut groups: Vec<Group> = Vec::new();
    for i in 0..rows.len() {
        let root = find(&mut parent, i);
        let n = *at.entry(root).or_insert_with(|| {
            groups.push(Group {
                members: Vec::new(),
                tip: i,
            });
            groups.len() - 1
        });
        groups[n].members.push(i);
    }
    for g in &mut groups {
        if let Some(&tip) = g.members.iter().find(|&&i| !continued[i]) {
            g.tip = tip;
        }
    }
    groups
}

fn digest_key(row: &SessionCardRow) -> String {
    format!("{DIGEST_VERSION}|{}|{}", row.ended_at, row.agent_session_id)
}

fn is_read(row: &SessionCardRow) -> bool {
    row.card_digest.key == digest_key(row)
}

fn is_claude(row: &SessionCardRow) -> bool {
    ProviderFormat::for_provider(&row.provider) == Some(ProviderFormat::Claude)
}

/// The rows whose record may be this conversation's. A record named by its id
/// is the tip's; otherwise it is found by start time, which only fits the rows
/// that started the conversation (oldest first).
fn record_rows(rows: &[SessionCardRow], group: &Group) -> Vec<SessionCardRow> {
    let tip = &rows[group.tip];
    if !tip.agent_session_id.is_empty()
        && (is_claude(tip) || ResumeSource::of(&tip.provider).is_some())
    {
        return vec![tip.clone()];
    }
    let started: Vec<_> = group
        .members
        .iter()
        .rev()
        .map(|&i| &rows[i])
        .filter(|r| r.resumed_from.is_none())
        .cloned()
        .collect();
    if started.is_empty() {
        vec![tip.clone()]
    } else {
        started
    }
}

/// Whether only commands were typed, as far as that is known.
fn command_only(
    rows: &[SessionCardRow],
    group: &Group,
    record_absent: impl FnOnce(&SessionCardRow) -> bool,
) -> bool {
    let tip = &rows[group.tip];
    if !is_read(tip) || !tip.card_digest.first_request.is_empty() {
        return false;
    }
    let typed = || group.members.iter().map(|&i| rows[i].auto_title.trim());
    match tip.card_digest.record.as_str() {
        // A first input that is a sentence outweighs a record read as empty.
        "silent" => typed().all(|t| t.is_empty() || t.starts_with('/')),
        "talk" => false,
        _ => {
            tip.label.trim().is_empty()
                && typed().any(|t| !t.is_empty())
                && typed().all(|t| t.is_empty() || is_info_command(t))
                && record_absent(tip)
        }
    }
}

fn title(rows: &[SessionCardRow], group: &Group) -> String {
    let tip = &rows[group.tip];
    let label = tip.label.trim();
    if !label.is_empty() {
        return label.to_owned();
    }
    if !tip.card_digest.first_request.is_empty() {
        return tip.card_digest.first_request.clone();
    }
    group
        .members
        .iter()
        .rev()
        .map(|&i| rows[i].auto_title.trim())
        .find(|t| !t.is_empty() && !is_info_command(t))
        .unwrap_or(tip.auto_title.trim())
        .to_owned()
}

pub(super) fn folder_name(cwd: &str) -> String {
    cwd.split(['/', '\\'])
        .rfind(|part| !part.is_empty())
        .unwrap_or_default()
        .to_owned()
}

/// The name of the repository the folder is in; a linked worktree names its
/// main repository. Empty when there is none or the folder is not local.
fn repo_name(cwd: &str) -> String {
    let path = Path::new(cwd);
    if crate::files::scope::local_spelling(cwd).is_err() || !path.is_absolute() {
        return String::new();
    }
    for dir in path.ancestors() {
        let git = dir.join(".git");
        let Ok(meta) = std::fs::metadata(&git) else {
            continue;
        };
        if meta.is_file()
            && meta.len() < 4096
            && let Ok(text) = std::fs::read_to_string(&git)
            && let Some((main, _)) = text.replace('\\', "/").split_once("/.git/worktrees/")
        {
            return folder_name(main.trim_start_matches("gitdir:").trim());
        }
        return folder_name(&dir.to_string_lossy());
    }
    String::new()
}

/// Space separated words that must all be found, each in any of the fields;
/// `*` stands for any characters and `?` for one. Case is ignored.
struct Filter(Vec<regex::Regex>);
impl Filter {
    fn new(query: &str) -> Self {
        Self(
            query
                .split_whitespace()
                .filter_map(|word| {
                    let mut pattern = String::new();
                    for c in word.chars() {
                        match c {
                            '*' => pattern.push_str(".*"),
                            '?' => pattern.push('.'),
                            c => pattern.push_str(&regex::escape(c.encode_utf8(&mut [0; 4]))),
                        }
                    }
                    regex::RegexBuilder::new(&pattern)
                        .case_insensitive(true)
                        .build()
                        .ok()
                })
                .collect(),
        )
    }
    fn matches(&self, fields: &[&str]) -> bool {
        self.0.iter().all(|w| fields.iter().any(|f| w.is_match(f)))
    }
}

/// Released when the background reading ends, however it ends.
struct Reading(Arc<OrdinarySpawnService>);
impl Drop for Reading {
    fn drop(&mut self) {
        self.0.digesting.store(false, Ordering::Release);
    }
}

impl OrdinarySpawnService {
    fn keeps_lines(&self) -> bool {
        self.config
            .snapshot()
            .is_ok_and(|s| s.config.hub.save_conversation_lines)
    }

    fn held_digests(
        &self,
    ) -> std::sync::MutexGuard<'_, std::collections::BTreeMap<DbSessionId, SessionCardDigest>> {
        self.digests
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Reads one conversation's record and keeps the result on its tip row.
    fn read_record(
        &self,
        storage: &dyn SessionStorage,
        history: &AgentHistory,
        rows: &[SessionCardRow],
        tip: &SessionCardRow,
        candidates: &[SessionCardRow],
        cache: &mut LocateCache,
    ) -> SessionCardDigest {
        let found = candidates.iter().find_map(|row| {
            let mut identity = self.stopped_identity(row);
            // Without a conversation id the record is taken only when it can
            // be nobody else's.
            if identity.agent_session_id.is_empty() {
                match ResumeSource::of(&row.provider) {
                    Some(source) => {
                        identity.agent_session_id =
                            self.locate(rows, row, history, source, cache).only?;
                    }
                    None if !has_input(row) || rivalled(rows, row) => return None,
                    None => {}
                }
            }
            history.conversation_digest(&identity)
        });
        let mut digest = SessionCardDigest {
            key: digest_key(tip),
            ..Default::default()
        };
        if let Some(found) = found {
            digest.record = if found.silent { "silent" } else { "talk" }.into();
            digest.first_request = found.first_request;
            digest.last_line = found.last_line;
        }
        // Held in memory as well, so that a row that cannot be written is not
        // read again and again.
        self.held_digests().insert(tip.id, digest.clone());
        if self.keeps_lines() && storage.update_session_card_digest(tip.id, &digest).is_err() {
            self.hooks
                .warning("conversation summary could not be saved");
        }
        digest
    }

    /// Reads files and the database: call it off the async workers.
    pub fn conversations(
        self: &Arc<Self>,
        storage: Arc<dyn SessionStorage>,
        history: Option<Arc<AgentHistory>>,
        limit: usize,
        query: &str,
    ) -> Result<ConversationList, StorageError> {
        let mut rows = storage.session_conversation_rows()?;
        if self.keeps_lines() {
            let read = self.held_digests().clone();
            for row in rows.iter_mut().filter(|r| !is_read(r)) {
                if let Some(held) = read.get(&row.id) {
                    row.card_digest = held.clone();
                    if is_read(row) {
                        // Read before the setting was turned on, or not
                        // written then.
                        let _ = storage.update_session_card_digest(row.id, &row.card_digest);
                    }
                }
            }
        } else {
            // Lines saved before the setting was turned off by hand.
            if rows.iter().any(|r| !r.card_digest.key.is_empty())
                && storage.set_session_card_lines_kept(false).is_err()
            {
                self.hooks
                    .warning("saved conversation lines could not be removed");
            }
            let read = self.held_digests();
            for row in &mut rows {
                row.card_digest = read.get(&row.id).cloned().unwrap_or_default();
            }
        }
        let held = self.held_rows();
        let groups: Vec<Group> = group(&rows)
            .into_iter()
            .filter(|g| g.members.iter().all(|&i| !rows[i].ended_at.is_empty()))
            .collect();

        let mut pending = 0;
        if let Some(history) = &history {
            let is_pinned =
                |g: &Group, rows: &[SessionCardRow]| g.members.iter().any(|&i| rows[i].card_pinned);
            let mut unread: Vec<&Group> =
                groups.iter().filter(|g| !is_read(&rows[g.tip])).collect();
            // Pinned first, then newest: what is on the screen.
            unread.sort_by_key(|g| !is_pinned(g, &rows));
            let unread: Vec<(usize, Vec<SessionCardRow>)> = unread
                .into_iter()
                .map(|g| (g.tip, record_rows(&rows, g)))
                .collect();
            let all = Arc::new(storage.session_all_rows()?);
            let mut cache = LocateCache::default();
            let began = Instant::now();
            let mut later = Vec::new();
            for (tip, candidates) in unread {
                if began.elapsed() < INLINE_BUDGET {
                    rows[tip].card_digest = self.read_record(
                        storage.as_ref(),
                        history,
                        &all,
                        &rows[tip],
                        &candidates,
                        &mut cache,
                    );
                } else {
                    later.push((rows[tip].clone(), candidates));
                }
            }
            pending = later.len();
            if !later.is_empty() && !self.digesting.swap(true, Ordering::AcqRel) {
                let reading = Reading(self.clone());
                let storage = storage.clone();
                let history = history.clone();
                std::thread::spawn(move || {
                    for (tip, candidates) in later {
                        reading.0.read_record(
                            storage.as_ref(),
                            &history,
                            &all,
                            &tip,
                            &candidates,
                            &mut cache,
                        );
                    }
                });
            }
        }

        let filter = Filter::new(query);
        let mut repos: HashMap<String, String> = HashMap::new();
        let mut repo_of = |cwd: &str| {
            repos
                .entry(cwd.to_owned())
                .or_insert_with(|| repo_name(cwd))
                .clone()
        };
        let registry = (self.registry)().ok();
        let (mut total, mut matched) = (0, 0);
        let (mut pinned, mut cards) = (Vec::new(), Vec::new());
        for g in &groups {
            let is_pinned = g.members.iter().any(|&i| rows[i].card_pinned);
            let absent = |tip: &SessionCardRow| {
                history.as_ref().is_some_and(|h| {
                    is_claude(tip) && h.claude_records_readable(&self.stopped_identity(tip))
                })
            };
            if !is_pinned && command_only(&rows, g, absent) {
                continue;
            }
            total += 1;
            let tip = &rows[g.tip];
            let title = title(&rows, g);
            if !filter.0.is_empty()
                && !filter.matches(&[
                    &title,
                    &tip.label,
                    &tip.auto_title,
                    &folder_name(&tip.cwd),
                    &repo_of(&tip.cwd),
                ])
            {
                continue;
            }
            matched += 1;
            if !is_pinned && cards.len() >= limit {
                continue;
            }
            let mut card = self.card(tip.clone(), registry.as_ref(), &held);
            card.title = title;
            card.pinned = is_pinned;
            card.repo = repo_of(&card.cwd);
            if is_pinned {
                pinned.push(card);
            } else {
                cards.push(card);
            }
        }
        Ok(ConversationList {
            ok: true,
            view: "all",
            limit,
            total,
            matched,
            pending,
            pinned,
            cards,
        })
    }

    /// Pins or unpins the conversation this row belongs to. `false` when the
    /// row is not one of a person's own sessions.
    pub fn pin_conversation(
        &self,
        storage: &dyn SessionStorage,
        row: DbSessionId,
        pinned: bool,
    ) -> Result<bool, StorageError> {
        let rows = storage.session_conversation_rows()?;
        let Some(members) = group(&rows)
            .into_iter()
            .map(|g| g.members.iter().map(|&i| rows[i].id).collect::<Vec<_>>())
            .find(|ids| ids.contains(&row))
        else {
            return Ok(false);
        };
        storage.set_session_cards_pinned(&members, pinned)?;
        Ok(true)
    }
}
