//! Optional progress writes to an MCP board (for example Many Iris).
//!
//! Off unless `<many-ai-cli root>/board.json` exists, so people who use only
//! many-ai-cli see no change. Only sessions whose repository (or working
//! directory) is inside a listed path are written; nothing else leaves the
//! machine. The writer key is read from `key_file` for every send and is never
//! logged or stored in the many-ai-cli config.
//!
//! ```json
//! {
//!   "schema_version": 1,
//!   "url": "https://board.example.com/board/mcp",
//!   "key_file": "C:\\keys\\board-writer.key",
//!   "repos": [{ "path": "C:\\work\\my-app", "project": "my-app" }]
//! }
//! ```
//!
//! A session's work is one item (`session/<id>`, kind `task`): a
//! `session_start` event when it starts, a `note` with the DONE summary after
//! each finished turn, and `session_end` (state `done`) when it ends. The first
//! summary names the item (date, provider, first sentence).
//!
//! A summary may end with `計画: <path or URL>` and `成果: <https URL>` (the
//! rules in `wrapper::approval_injection` ask for them). The plan is matched
//! against the `source_ref` of the board's items and the work is put under the
//! match; a plan file that exists in the repository but has no item yet gets
//! one (title from its first heading). When later summaries name another plan,
//! the work continues in a new item (`session/<id>/2`, ...), so each plan shows
//! the work done for it. The outcome URL becomes the link of that note. A
//! summary without one, which names a commit by its hash, gets that commit's
//! GitHub page as its link once the commit is on `origin` (asked of Git, see
//! `commit_link`). What leaves the machine stays the same kind of thing: titles,
//! states, summaries and references, never file contents.
//!
//! Writes are best effort, in order, one at a time; a failure is logged and
//! dropped.
//!
//! The board's owner may hand a piece of planned work to an AI (`handoff` on
//! an item, state `requested`). `handed_work` lists those for the listed
//! repositories; nothing starts by itself. When the person at this machine
//! starts a session for one (`claim` ties the start request to the item), the
//! session takes the request with `board_accept_handoff` and its work is
//! written onto that item instead of a new `session/<id>`. A request someone
//! else took first leaves the session an ordinary one. Only requests this
//! machine can take are listed: one the board has not routed yet, and one for
//! `local-claude` when `local_taker` is set up (taken with that writer's key).
//!
//! A board with safe resumption (Many Iris) answers the accept with the run's
//! `handoff.generation` and refuses a plain write from the writer that took the
//! work unless it carries that run's request id and generation. When the
//! answer has one, writes onto the taken item from the same key carry it
//! (events go through `board_progress_handoff`), the run tells the board it is
//! still working every `HEARTBEAT_EVERY` (`board_heartbeat_handoff`), and it
//! ends with `board_complete_handoff`. A board without generations is written
//! to as before (it refuses fields it does not know).
use crate::{
    files::branch::GitBranchSource,
    hub::task_owner::HubTaskHandle,
    notify::mask_outbound,
    proto::{DoneSummary, core::*},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

pub const FILE_NAME: &str = "board.json";
/// The settings of board runs (`BoardRunsConfig`), apart from board.json.
pub const RUNS_FILE_NAME: &str = "board-runs.json";
const TITLE_MAX: usize = 200;
const TEXT_MAX: usize = 2000;
const PROJECT_MAX: usize = 80;
const QUEUE_MAX: usize = 256;
/// Characters of the first sentence kept in a work title.
const SENTENCE_MAX: usize = 80;
/// The board's limit for a reference (path or URL).
const REF_MAX: usize = 500;
/// Hashes in one summary that are asked of Git, in the order written.
const HASHES_MAX: usize = 3;
/// A plan file is read this far for its first heading.
const PLAN_HEAD_MAX: u64 = 64 * 1024;
/// `board_list` returns only events after `since_seq`; this asks for none, so
/// the reply holds the items alone.
const NO_EVENTS: u64 = 9_007_199_254_740_991;
/// A tools/call reply is a few KiB. A longer one is refused rather than read,
/// so a wrong or hostile board cannot exhaust the Hub's memory (U29).
const RESPONSE_MAX: usize = 1024 * 1024;
/// Handed-over work shown at once, and start requests remembered until their
/// session registers.
const HANDED_MAX: usize = 50;
const CLAIMS_MAX: usize = 32;
/// The board's limit for an item id; a request id is far shorter.
const ID_MAX: usize = 200;
/// How often a taken run tells the board it is still working. Many Iris gives
/// a run a 30-minute lease and shows the work as silent past it; a missed beat
/// or two still keeps it inside the lease.
const HEARTBEAT_EVERY: Duration = Duration::from_secs(10 * 60);

pub type Warning = dyn Fn(&str, &str) + Send + Sync;

/// Unknown fields are refused, so a Hub that predates a field cannot read a
/// board.json that has it and stops writing to the board altogether: add a
/// new field only after the Hub that reads it is running (2026-11-15).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileConfig {
    schema_version: u32,
    url: String,
    key_file: PathBuf,
    repos: Vec<RepoEntry>,
    /// The section the unattended picker of Many Iris reads. The Hub takes
    /// nothing by itself; it keeps this section readable (see `LocalTaker`).
    #[serde(default)]
    local_taker: Option<LocalTaker>,
}

/// `board-runs.json`, next to board.json: work the board's owner handed to
/// one assignee, which that assignee's picker (Many Iris) took and asks this
/// Hub to open as a conversation (many-iris #46: the picker takes the work,
/// many-ai-cli runs it). A file of its own, not a section of board.json: a Hub
/// that opens board work needs no board.json, so it writes nothing to the
/// board (the picker reports), holds no writer key of its own, and a Hub that
/// predates this file keeps reading its board.json. Absent = the routes stay
/// closed.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoardRunsConfig {
    pub schema_version: u32,
    /// The board's MCP address, under the rules of board.json's `url`.
    pub url: String,
    /// The assignee on the board whose picker takes the work.
    pub assignee: String,
    /// That picker's writer key: the credential the picker shows this Hub, and
    /// the key this Hub reads the board with (it never writes with it).
    pub picker_key_file: PathBuf,
    /// Where each card's folder (a git worktree of the project's repository)
    /// is made.
    pub work_root: PathBuf,
    /// The AI a card's conversation opens with: an ACP provider the person
    /// marked `unattended_board_runs` on the dashboard.
    pub provider: String,
    /// The revision a card's worktree starts at; the repository's HEAD when absent.
    #[serde(default)]
    pub base: Option<String>,
    /// The projects whose cards may open, each with its repository.
    pub repos: Vec<RunsRepo>,
}

/// A project of `board-runs.json` and the repository its cards are made from.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunsRepo {
    pub project: String,
    pub path: PathBuf,
}

/// The board-run settings, read fresh from `board-runs.json`, with each
/// project and its repository.
#[derive(Clone, Debug)]
pub struct BoardRunsSettings {
    pub runs: BoardRunsConfig,
    pub projects: Vec<(String, PathBuf)>,
}

/// What the board says about work a picker asks this Hub to open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Taken {
    /// The assignee took this request of this item: the request's title (the
    /// item's when the request has none) and the item's reference.
    Yes {
        title: String,
        source_ref: Option<String>,
    },
    /// Not among the assignee's taken work: another request, not taken yet,
    /// or handed to someone else.
    No,
    /// The board's owner stopped everything.
    Paused,
    /// The board could not be asked, or refused the key.
    Unreached,
}

/// `local_taker` in board.json. The Hub no longer takes work by itself (the
/// picker of Many Iris does), but a board.json that still has the section, or
/// has the picker's own items in it (`env_file`, `repo_roots`, ...), must stay
/// readable: this struct does not refuse unknown fields on purpose, and reads
/// only `key_file`, the writer key for the actor `local-claude`, which takes a
/// request for `local-claude` when the person at this machine starts it from
/// the list.
#[derive(Deserialize)]
struct LocalTaker {
    #[serde(default, deserialize_with = "lenient_path")]
    key_file: Option<PathBuf>,
}

/// An absolute path, or `None` for anything else: the picker owns the other
/// readings of this section, and a value this Hub cannot use must not stop the
/// board.
fn lenient_path<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<PathBuf>, D::Error> {
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(value
        .and_then(|value| value.as_str().map(PathBuf::from))
        .filter(|path| path.is_absolute()))
}

impl FileConfig {
    /// The writer key for `local-claude`, when the section gives a usable one.
    fn local_claude_key(&self) -> Option<&Path> {
        self.local_taker.as_ref()?.key_file.as_deref()
    }
}

/// The destination whose requests this Hub lists when `local_taker` gives the
/// key to take them with.
const LOCAL_CLAUDE: &str = "local-claude";
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RepoEntry {
    path: PathBuf,
    #[serde(default)]
    project: Option<String>,
    /// Dedicated device credential; only these repositories publish confirmations.
    #[serde(default)]
    confirmation_key_file: Option<PathBuf>,
    /// Places a summary's `成果:` / `計画:` link may point to besides the
    /// repository's own `origin` on GitHub and the board itself, each an
    /// `https://host/owner/repo` prefix. Any other link stays in the note text.
    #[serde(default)]
    link_prefixes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
struct Target {
    url: String,
    key_file: PathBuf,
    project: String,
    /// The session's first item; later pieces of its work append `/<n>`.
    item_id: String,
    /// Set when this key took `fence.item_id` on a board with generations:
    /// writes onto that item go out as the run (see `fenced`).
    fence: Option<Fence>,
}

/// A taken request as a board with safe resumption numbers it.
#[derive(Clone, Debug, PartialEq)]
struct Fence {
    item_id: String,
    request_id: String,
    generation: u64,
}

/// The run of a taken request: the key that took it, which heartbeats and
/// completes it, and its fence.
#[derive(Clone, Debug, PartialEq)]
struct Run {
    key_file: PathBuf,
    fence: Fence,
}

/// The fence in `board_accept_handoff`'s answer, when the board has generations.
fn fence_of(accepted: &serde_json::Value, item_id: &str, request_id: &str) -> Option<Fence> {
    let handoff = accepted.get("handoff")?;
    if handoff
        .get("request_id")
        .and_then(|v| v.as_str())
        .is_some_and(|answered| answered != request_id)
    {
        return None;
    }
    let generation = handoff.get("generation")?.as_u64().filter(|g| *g >= 1)?;
    Some(Fence {
        item_id: item_id.to_owned(),
        request_id: request_id.to_owned(),
        generation,
    })
}

/// A write onto the fenced item, sent as the run: an event goes through
/// `board_progress_handoff` (which also renews the lease), an item update
/// carries the run's request id and generation. Anything else passes as is.
fn fenced(
    fence: Option<&Fence>,
    tool: &str,
    mut arguments: serde_json::Value,
) -> (String, serde_json::Value) {
    let Some(fence) = fence.filter(|fence| {
        arguments.get("item_id").and_then(|v| v.as_str()) == Some(fence.item_id.as_str())
    }) else {
        return (tool.to_owned(), arguments);
    };
    let tool = match tool {
        "board_add_event" => "board_progress_handoff",
        "board_upsert_item" => "board_upsert_item",
        _ => return (tool.to_owned(), arguments),
    };
    arguments["request_id"] = fence.request_id.clone().into();
    arguments["generation"] = fence.generation.into();
    (tool.to_owned(), arguments)
}

/// One listed session: where its writes go and what names and links its work.
#[derive(Clone)]
struct Seat {
    target: Target,
    /// Repository root (or working directory) a declared plan path is relative to.
    root: PathBuf,
    /// The repository's explicit `link_prefixes`.
    links: Vec<String>,
    provider: String,
    /// Title until the first summary names the work.
    opening: String,
    /// The request to take when the session starts: `target.item_id` is then
    /// the handed-over item.
    handoff: Option<String>,
    /// The writer key that takes the request, when it is not `target.key_file`
    /// (a request for `local-claude` is taken with the `local_taker` key_file).
    handoff_key: Option<PathBuf>,
    /// The session's own item, used when the request cannot be taken.
    own_item: String,
    /// The taken request's run, on a board with generations.
    run: Option<Run>,
}

/// A piece of work the board's owner handed over and nobody has taken yet.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct HandedWork {
    pub project: String,
    pub item_id: String,
    pub request_id: String,
    pub title: String,
    /// Milliseconds since the epoch, as the board keeps it.
    pub requested_at: Option<u64>,
    /// The listed folder of the project, where a session for it starts.
    pub folder: PathBuf,
    /// The destination on the board: `None` (the board has not chosen yet) or
    /// `local-claude` (listed only with `local_taker` set up).
    pub to: Option<String>,
}
impl HandedWork {
    /// `dir` is the project's listed folder or a folder inside it.
    pub fn covers(&self, dir: &Path) -> bool {
        dir.is_absolute() && inside(dir, &self.folder)
    }
}

#[derive(Clone)]
struct Claim {
    project: String,
    item_id: String,
    request_id: String,
    /// The `local_taker` key, for a request for `local-claude`.
    accept_key: Option<PathBuf>,
}

#[derive(Deserialize)]
struct ListedHandoff {
    #[serde(default)]
    state: String,
    #[serde(default)]
    request_id: Option<String>,
    #[serde(default)]
    requested_at: Option<u64>,
    /// The destination (`local-claude`, `devin`, ...); `None` = the board chooses.
    #[serde(default)]
    to: Option<String>,
}

/// The piece of work a session is on. Owned by the worker.
#[derive(Clone, Debug, PartialEq)]
struct Piece {
    item_id: String,
    number: u32,
    /// The plan this piece's summaries named.
    plan: Option<String>,
    /// The plan has been looked up (`false` while the board could not be read).
    settled: bool,
    /// The item sits under a plan's item on the board.
    linked: bool,
    /// The item is on the board (`false` for a new piece until its first write).
    exists: bool,
    titled: bool,
    /// The item is work the board's owner handed over: its name and its place
    /// are the owner's, so summaries neither rename it nor move it to a plan.
    handed: bool,
}
impl Piece {
    fn first(item_id: &str) -> Self {
        Self {
            item_id: item_id.to_owned(),
            number: 1,
            plan: None,
            settled: true,
            linked: false,
            exists: true,
            titled: false,
            handed: false,
        }
    }
}

/// An item as `board_list` returns it (only what linking needs).
#[derive(Deserialize)]
struct Listed {
    item_id: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    source_ref: Option<String>,
    #[serde(default)]
    parent_id: Option<String>,
    #[serde(default)]
    handoff: Option<ListedHandoff>,
}

enum Lookup {
    Found(String),
    /// Nothing to put the work under; do not ask again for this piece.
    Nothing,
    /// The board could not be read; ask again with the next summary.
    Unread,
}

/// What asking the board to withdraw a request came to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TakeBack {
    Done,
    /// Not in the list of open requests any more.
    Gone,
    /// The board answered and refused (taken meanwhile, or no such tool).
    Refused,
    /// The board could not be reached.
    Unreached,
}

enum Failed {
    /// No usable reply (key, network, size).
    Unreached,
    /// The board answered and said no.
    Refused,
}

enum Job {
    Start {
        session: LiveSessionId,
        seat: Seat,
        text: String,
    },
    Note {
        session: LiveSessionId,
        seat: Seat,
        kind: &'static str,
        summary: String,
    },
    End {
        session: LiveSessionId,
        target: Target,
        run: Option<Run>,
        text: String,
    },
}

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|error| error.into_inner())
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Compares paths as written, ignoring separators and (on Windows) case.
fn normalized(path: &Path) -> String {
    let text = path.to_string_lossy().replace('/', "\\");
    let text = text.trim_end_matches('\\').to_owned();
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}
fn inside(dir: &Path, root: &Path) -> bool {
    let (dir, root) = (normalized(dir), normalized(root));
    !root.is_empty() && (dir == root || dir.starts_with(&format!("{root}\\")))
}

fn url_allowed(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|u| {
        // Audit U6-S1: not `[::1]`. The check that the listener is this OS
        // user's sees 127.0.0.1 only; `localhost` is sent to 127.0.0.1.
        let loopback = matches!(u.host_str(), Some("127.0.0.1" | "localhost"));
        (u.scheme() == "https" || (u.scheme() == "http" && loopback))
            && u.host_str().is_some()
            && u.username().is_empty()
            && u.password().is_none()
            && u.query().is_none()
            && u.fragment().is_none()
    })
}

/// The port of a board reached over plain http, which `url_allowed` admits
/// on this machine only. `None` for https.
fn local_port(url: &str) -> Option<u16> {
    let url = reqwest::Url::parse(url).ok()?;
    (url.scheme() == "http")
        .then(|| url.port_or_known_default())
        .flatten()
}

fn project_ok(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= PROJECT_MAX
}

/// The board project of a listed repository: the one written, or the folder's name.
fn project_of(repo: &RepoEntry) -> String {
    repo.project.clone().unwrap_or_else(|| {
        repo.path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    })
}

/// An id from the board that is safe to show and to send back.
fn id_ok(id: &str) -> bool {
    !id.is_empty() && id.chars().count() <= ID_MAX && !id.chars().any(char::is_control)
}

/// Reads and checks the settings. `Ok(None)` means switched off (no file).
fn load(file: &Path) -> Result<Option<FileConfig>, &'static str> {
    let raw = match std::fs::read_to_string(file) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("board settings unreadable"),
    };
    let config: FileConfig = serde_json::from_str(&raw).map_err(|_| "board settings invalid")?;
    if config.schema_version != 1 {
        return Err("board settings: unsupported schema_version");
    }
    if !url_allowed(&config.url) {
        return Err(
            "board settings: url must be https (http only for 127.0.0.1 or localhost, taken as 127.0.0.1)",
        );
    }
    if !config.key_file.is_absolute() {
        return Err("board settings: key_file must be an absolute path");
    }
    if config.repos.is_empty()
        || config
            .repos
            .iter()
            .any(|r| !r.path.is_absolute() || r.project.as_deref().is_some_and(|p| !project_ok(p)))
    {
        return Err(
            "board settings: repos need absolute paths (and projects of 1 to 80 characters)",
        );
    }
    Ok(Some(config))
}

/// Reads and checks `board-runs.json`. `Ok(None)` means switched off (no file).
fn load_runs(file: &Path) -> Result<Option<BoardRunsConfig>, &'static str> {
    let raw = match std::fs::read_to_string(file) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("board-runs.json is unreadable; board runs stay closed"),
    };
    let config: BoardRunsConfig = serde_json::from_str(&raw)
        .map_err(|_| "board-runs.json is invalid; board runs stay closed")?;
    let valid = config.schema_version == 1
        && url_allowed(&config.url)
        && id_ok(&config.assignee)
        && config.picker_key_file.is_absolute()
        && config.work_root.is_absolute()
        && !config.provider.trim().is_empty()
        && !config.repos.is_empty()
        && config
            .repos
            .iter()
            .all(|repo| project_ok(&repo.project) && repo.path.is_absolute());
    if !valid {
        return Err(
            "board-runs.json needs schema_version 1, an allowed url, an assignee, absolute picker_key_file and work_root, a provider, and repos with a project and an absolute path; board runs stay closed",
        );
    }
    Ok(Some(config))
}

pub(crate) fn read_key(path: &Path) -> Option<String> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > 1024 {
        return None;
    }
    let key = std::fs::read_to_string(path).ok()?.trim().to_owned();
    (!key.is_empty() && key.len() <= 512 && key.chars().all(|c| c.is_ascii_graphic()))
        .then_some(key)
}

fn item_id(details: &SessionDetails) -> String {
    match details.db_id {
        Some(id) => format!("session/{}", id.0),
        None => {
            let started: String = details
                .transcript
                .started_at
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .take(20)
                .collect();
            format!("session/live-{started}-{}", details.binding.session.0)
        }
    }
}

fn title(details: &SessionDetails) -> String {
    let snapshot = &details.snapshot;
    let name = [&snapshot.label, &snapshot.display]
        .into_iter()
        .find(|s| !s.trim().is_empty())
        .cloned()
        .unwrap_or_else(|| {
            Path::new(&snapshot.cwd)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        });
    let provider = if snapshot.provider.is_empty() {
        "AI"
    } else {
        &snapshot.provider
    };
    let text = if name.is_empty() {
        format!("{provider} の作業")
    } else {
        format!("{provider}: {name}")
    };
    truncate(&mask_outbound(&text), TITLE_MAX)
}

fn kind_label(kind: &str) -> &'static str {
    match kind.trim().to_ascii_lowercase().as_str() {
        "success" => "完了",
        "failure" => "失敗",
        "aborted" => "中断",
        "needs_action" => "判断待ち",
        _ => "完了",
    }
}

/// The optional tails of a DONE summary this module reads.
struct Tails {
    /// `計画:` as the board keeps it (see `plan_ref`).
    plan: Option<String>,
    /// `成果:`, an https URL.
    outcome: Option<String>,
    /// The summary without the tails that were understood. Words that only
    /// look like a tail ("成果: 試験が通った") stay in the text.
    rest: String,
}
#[cfg(test)]
fn tails(summary: &str, root: &Path) -> Tails {
    tails_for(summary, root, None, &[TEST_REPOSITORY.to_owned()])
}
#[cfg(test)]
const TEST_REPOSITORY: &str = "https://github.com/example/repo";

fn tails_for(summary: &str, root: &Path, board_url: Option<&str>, prefixes: &[String]) -> Tails {
    static PLAN: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(?:^|\s)計画[:：]\s*(\S+)").unwrap());
    static OUTCOME: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(?:^|\s)成果[:：]\s*(\S+)").unwrap());
    let mut rest = summary.to_owned();
    let mut take = |pattern: &regex::Regex, read: &dyn Fn(&str) -> Option<String>| {
        let (range, value) = pattern.captures_iter(&rest).find_map(|found| {
            read(&found[1]).map(|value| (found.get(0).expect("whole match").range(), value))
        })?;
        rest.replace_range(range, "");
        Some(value)
    };
    let plan = take(&PLAN, &|raw| {
        // A path has a separator or an extension; plain words are not a plan.
        (raw.contains(['/', '\\', '.']))
            .then(|| plan_ref_for(raw, root, board_url, prefixes))
            .flatten()
    });
    let outcome = take(&OUTCOME, &|raw| {
        let url = unwrapped(raw);
        https_ok_for(url, board_url, prefixes).then(|| url.to_owned())
    });
    Tails {
        plan,
        outcome,
        rest: rest.trim().to_owned(),
    }
}
/// A value as written in a sentence: without quotes and closing punctuation.
fn unwrapped(value: &str) -> &str {
    value
        .trim_matches(['`', '"', '\'', '<', '>'])
        .trim_end_matches(['。', '、', '.', ',', ')', '）', '」'])
        .trim_matches(['`', '"', '\'', '<', '>'])
}

/// What may be a commit hash in a summary: 7 to 40 hexadecimal characters
/// standing alone (ASCII letters, digits and `_` on neither side; Japanese
/// text may touch them), with a letter among them (a date or a count is
/// digits only).
/// At most `HASHES_MAX`, without repeats, in the order written.
fn commit_hashes(summary: &str) -> Vec<String> {
    static HASH: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(?-u:\b)[0-9a-f]{7,40}(?-u:\b)").unwrap());
    let mut found: Vec<String> = Vec::new();
    for hash in HASH.find_iter(summary).map(|m| m.as_str()) {
        if hash.bytes().any(|b| b.is_ascii_alphabetic()) && !found.iter().any(|h| h == hash) {
            found.push(hash.to_owned());
            if found.len() == HASHES_MAX {
                break;
            }
        }
    }
    found
}

/// The one host a commit page the Hub itself derives from `origin` can be on
/// (`files::git::github_url`).
const COMMIT_PAGE_HOST: &str = "github.com";

/// Whether a link a summary wrote may be a board `ref`. A model's summary is
/// not trusted: the multi-tenant hosting sites (a gist, anyone's repository)
/// are not allowed by host name alone. A link must point at the board itself
/// (its own https host) or lie under one of `prefixes` (the repository's
/// `origin` and the `link_prefixes` its owner listed), compared on whole path
/// segments (audit N33, C24).
fn link_allowed(url: &reqwest::Url, board_url: Option<&str>, prefixes: &[String]) -> bool {
    let host = url
        .host_str()
        .map(|h| h.trim_end_matches('.').to_ascii_lowercase())
        .unwrap_or_default();
    let board_host = board_url
        .and_then(|u| reqwest::Url::parse(u).ok())
        .filter(|u| u.scheme() == "https")
        .and_then(|u| {
            u.host_str()
                .map(|h| h.trim_end_matches('.').to_ascii_lowercase())
        });
    if board_host.is_some_and(|board_host| board_host == host) {
        return true;
    }
    // The parsed spelling has `..` and `%2e%2e` folded away, so a prefix cannot
    // be stepped out of.
    let spelled = url.as_str().to_ascii_lowercase();
    prefixes.iter().any(|prefix| {
        let prefix = prefix.trim().trim_end_matches('/').to_ascii_lowercase();
        prefix.starts_with("https://")
            && (spelled == prefix || spelled.starts_with(&format!("{prefix}/")))
    })
}

/// Whether the outbound mask leaves the URL as it is. A full commit hash in
/// the path (40 or 64 hex digits) right after `commit`, `commits`, `tree` or
/// `blob` is a public page id, not a key, so it is set aside for the check.
/// The same digits anywhere else are still checked as a possible key.
fn outbound_clean(url: &str) -> bool {
    let parts: Vec<&str> = url.split('/').collect();
    let probe = parts
        .iter()
        .enumerate()
        .map(|(i, part)| {
            let after_commit_word = i > 0
                && matches!(
                    parts[i - 1].to_ascii_lowercase().as_str(),
                    "commit" | "commits" | "tree" | "blob"
                );
            if after_commit_word
                && matches!(part.len(), 40 | 64)
                && part.bytes().all(|b| b.is_ascii_hexdigit())
            {
                "x"
            } else {
                part
            }
        })
        .collect::<Vec<_>>()
        .join("/");
    mask_outbound(&probe) == probe
}

/// The shape the board accepts as a link: `https://host/...`, without user
/// info, query or fragment, and without anything `mask_outbound` would hide.
/// The link is cut out of the summary text before that text is masked, so it
/// has to be checked here; a URL refused here stays in the (masked) note text
/// instead.
fn https_shape(url: &str) -> Option<reqwest::Url> {
    (url.starts_with("https://")
        && url.chars().count() <= REF_MAX
        && !url
            .chars()
            // `…` is what a cut-short text ends with; a link ending in it is
            // not a page that exists.
            .any(|c| c.is_whitespace() || c.is_control() || c == '\\' || c == '…')
        && outbound_clean(url))
    .then(|| reqwest::Url::parse(url).ok())
    .flatten()
    .filter(|u| {
        u.host_str().is_some()
            && u.username().is_empty()
            && u.password().is_none()
            && u.query().is_none()
            && u.fragment().is_none()
    })
}

/// A commit page the Hub built from the repository's own `origin`.
fn https_ok(url: &str) -> bool {
    https_shape(url).is_some_and(|u| {
        u.host_str().is_some_and(|host| {
            host.trim_end_matches('.')
                .eq_ignore_ascii_case(COMMIT_PAGE_HOST)
        })
    })
}

fn https_ok_for(url: &str, board_url: Option<&str>, prefixes: &[String]) -> bool {
    https_shape(url).is_some_and(|u| link_allowed(&u, board_url, prefixes))
}

/// A declared plan in the form the board keeps as `source_ref`: an https URL,
/// or a path relative to the repository with `/` separators. A path written in
/// full is accepted when it lies inside `root`.
#[cfg(test)]
fn plan_ref(raw: &str, root: &Path) -> Option<String> {
    plan_ref_for(raw, root, None, &[TEST_REPOSITORY.to_owned()])
}

fn plan_ref_for(
    raw: &str,
    root: &Path,
    board_url: Option<&str>,
    prefixes: &[String],
) -> Option<String> {
    let raw = unwrapped(raw.trim());
    if raw.starts_with("https://") {
        return https_ok_for(raw, board_url, prefixes).then(|| raw.to_owned());
    }
    let mut path = raw.replace('\\', "/");
    let base = root.to_string_lossy().replace('\\', "/");
    let base = base.trim_end_matches('/');
    let under = if cfg!(windows) {
        path.to_lowercase()
            .starts_with(&format!("{}/", base.to_lowercase()))
    } else {
        path.starts_with(&format!("{base}/"))
    };
    if !base.is_empty() && under && path.is_char_boundary(base.len() + 1) {
        path = path[base.len() + 1..].to_owned();
    }
    while let Some(rest) = path.strip_prefix("./") {
        path = rest.to_owned();
    }
    let ok = !path.is_empty()
        && path.chars().count() <= REF_MAX
        && !path.starts_with(['/', '~'])
        && !path.contains(':')
        && !path.chars().any(|c| c.is_whitespace() || c.is_control())
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..");
    ok.then_some(path)
}

/// One clean line: no control or invisible characters, single spaces.
fn clean_line(text: &str) -> String {
    let visible: String = text
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| {
            !c.is_control()
                && !matches!(*c as u32, 0x200b..=0x200f | 0x2028..=0x202e | 0x2060..=0x2064 | 0x2066..=0x2069 | 0xfeff)
        })
        .collect();
    visible
        .split(' ')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The first sentence of a summary's first line.
#[cfg(test)]
fn first_sentence(summary: &str) -> String {
    truncate(&first_sentence_full(summary), SENTENCE_MAX)
}

/// The same sentence before it is cut short, so a secret is hidden whole
/// before any of it is dropped.
fn first_sentence_full(summary: &str) -> String {
    let line = summary
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    let mut end = line.len();
    let mut chars = line.char_indices().peekable();
    while let Some((index, c)) = chars.next() {
        let closes = match c {
            '。' => true,
            '.' | '!' | '?' => chars.peek().is_none_or(|(_, next)| next.is_whitespace()),
            _ => false,
        };
        if closes && index > 0 {
            end = index;
            break;
        }
    }
    clean_line(&line[..end])
}

/// `MM-DD provider: first sentence`, or `None` when the summary says nothing.
fn work_title(day: &str, provider: &str, summary: &str) -> Option<String> {
    let sentence = clean_line(&mask_outbound(&first_sentence_full(summary)));
    if sentence.is_empty() {
        return None;
    }
    let sentence = truncate(&sentence, SENTENCE_MAX);
    let provider = if provider.is_empty() { "AI" } else { provider };
    let text = clean_line(&mask_outbound(&format!("{day} {provider}: {sentence}")));
    (!text.is_empty()).then(|| truncate(&text, TITLE_MAX))
}

fn today() -> String {
    jiff::ZonedDateTime::now().strftime("%m-%d").to_string()
}

/// Title for a plan that has no item yet: the first heading of its Markdown
/// file, without `#` and a leading `[status]`. `None` unless `plan` is a
/// Markdown file in the repository, so a mistyped path never creates an item
/// (items cannot be removed from the board).
fn plan_title(root: &Path, plan: &str) -> Option<String> {
    use std::io::Read;
    let named = root.join(plan);
    let markdown = |file: &Path| {
        file.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"))
    };
    if !markdown(&named) {
        return None;
    }
    // The summary names the path, and a repository can hold links: what is
    // read is the file the name resolves to, which must itself be a Markdown
    // file inside the repository. Otherwise a link named `plan.md` would send
    // the first `#` line of any file on the machine to the board (audit N31).
    let file = std::fs::canonicalize(&named).ok()?;
    let root = std::fs::canonicalize(root).ok()?;
    if !file.starts_with(&root) || !markdown(&file) || !file.is_file() {
        return None;
    }
    let mut head = Vec::new();
    std::fs::File::open(&file)
        .ok()?
        .take(PLAN_HEAD_MAX)
        .read_to_end(&mut head)
        .ok()?;
    let text = String::from_utf8_lossy(&head);
    let mut lines = text.lines().peekable();
    if lines.peek().is_some_and(|line| line.trim() == "---") {
        lines.next();
        for line in lines.by_ref() {
            if line.trim() == "---" {
                break;
            }
        }
    }
    let heading = lines
        .map(str::trim)
        .find(|line| line.starts_with('#'))
        .map(|line| line.trim_start_matches('#').trim())
        .map(
            |line| match line.strip_prefix('[').and_then(|rest| rest.split_once(']')) {
                Some((_, after)) if !after.trim().is_empty() => after.trim(),
                _ => line,
            },
        )
        .map(|line| clean_line(&mask_outbound(line)))
        .filter(|line| !line.is_empty());
    let name = heading.or_else(|| {
        named
            .file_stem()
            .map(|stem| clean_line(&stem.to_string_lossy()))
            .filter(|stem| !stem.is_empty())
    })?;
    Some(truncate(&name, TITLE_MAX))
}

/// Item id for a plan made from its path: `plan/<project>/<path>`, in the
/// board's id alphabet, with a digest when the name had to be changed or cut.
fn plan_item_id(project: &str, plan: &str) -> String {
    use sha2::{Digest, Sha256};
    let safe = |text: &str, slash: bool| -> String {
        text.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') || (slash && c == '/')
                {
                    c
                } else {
                    '-'
                }
            })
            .collect()
    };
    let mut id = format!("plan/{}/{}", safe(project, false), safe(plan, true));
    if id.len() > 110 || !project.is_ascii() || !plan.is_ascii() {
        let digest: String = Sha256::digest(format!("{project}\n{plan}").as_bytes())
            .iter()
            .take(4)
            .map(|byte| format!("{byte:02x}"))
            .collect();
        id.truncate(110);
        id = format!("{id}-{digest}");
    }
    id
}

/// Where a session's work stood on the board (after a Hub restart): its
/// latest piece, the plan that piece is under, and whether it has been named.
fn resume(items: &[Listed], base: &str, opening: &str) -> Option<Piece> {
    let number = |id: &str| -> Option<u32> {
        if id == base {
            return Some(1);
        }
        id.strip_prefix(base)?
            .strip_prefix('/')?
            .parse()
            .ok()
            .filter(|n| *n >= 2)
    };
    let (item, number) = items
        .iter()
        .filter_map(|item| number(&item.item_id).map(|n| (item, n)))
        .max_by_key(|(_, n)| *n)?;
    let plan = item
        .parent_id
        .as_deref()
        .and_then(|parent| items.iter().find(|other| other.item_id == parent))
        .and_then(|parent| parent.source_ref.clone());
    Some(Piece {
        item_id: item.item_id.clone(),
        number,
        linked: plan.is_some(),
        plan,
        settled: true,
        exists: true,
        titled: item.title != opening,
        handed: false,
    })
}

pub struct BoardSync {
    file: PathBuf,
    enabled: bool,
    client: reqwest::Client,
    /// For a board on this machine (`http://127.0.0.1`, or `http://localhost`
    /// taken as 127.0.0.1): never through a proxy, which would receive the key
    /// instead (audit N29), and never over IPv6 (audit U6-S1).
    local_client: reqwest::Client,
    /// Whether every listener on a loopback port belongs to this OS user.
    own_listener: fn(u16) -> std::io::Result<bool>,
    tasks: HubTaskHandle,
    warning: Arc<Warning>,
    /// Answers where a commit named in a summary can be opened; `None` = no
    /// commit links.
    git: Option<Arc<dyn GitBranchSource>>,
    /// `None` = this session is not in a listed repository.
    sessions: Mutex<HashMap<LiveSessionId, Option<Seat>>>,
    /// Written by the worker only, in job order.
    pieces: Mutex<HashMap<LiveSessionId, Piece>>,
    queue: Mutex<VecDeque<Job>>,
    running: AtomicBool,
    warned: Mutex<Option<&'static str>>,
    /// The last problem said about `board-runs.json`, said once until it changes.
    runs_warned: Mutex<Option<&'static str>>,
    /// Start requests for handed-over work, by the request id of the start.
    claims: Mutex<HashMap<String, Claim>>,
    /// `HEARTBEAT_EVERY` (tests shorten it).
    heartbeat_every: Mutex<Duration>,
}

impl BoardSync {
    pub fn new(
        root: &Path,
        trial: bool,
        tasks: HubTaskHandle,
        warning: Arc<Warning>,
    ) -> Result<Arc<Self>, reqwest::Error> {
        Self::with_git(root, trial, tasks, warning, None)
    }

    /// `new`, with the reader that turns a commit named in a summary into its
    /// GitHub page.
    pub fn with_git(
        root: &Path,
        trial: bool,
        tasks: HubTaskHandle,
        warning: Arc<Warning>,
        git: Option<Arc<dyn GitBranchSource>>,
    ) -> Result<Arc<Self>, reqwest::Error> {
        Ok(Arc::new(Self {
            file: root.join(FILE_NAME),
            enabled: !trial,
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(15))
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
            local_client: reqwest::Client::builder()
                .timeout(Duration::from_secs(15))
                .redirect(reqwest::redirect::Policy::none())
                .no_proxy()
                // Audit U6-S1: the owner check sees listeners that reach
                // 127.0.0.1, not one on ::1. `localhost` is 127.0.0.1 here,
                // and a socket bound to 127.0.0.1 cannot reach an IPv6 address.
                .resolve(
                    "localhost",
                    std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 0)),
                )
                .local_address(std::net::IpAddr::from(std::net::Ipv4Addr::LOCALHOST))
                .build()?,
            own_listener: crate::process::listener::loopback_listener_is_own,
            tasks,
            warning,
            git,
            sessions: Mutex::default(),
            pieces: Mutex::default(),
            queue: Mutex::default(),
            running: AtomicBool::new(false),
            warned: Mutex::new(None),
            runs_warned: Mutex::new(None),
            claims: Mutex::default(),
            heartbeat_every: Mutex::new(HEARTBEAT_EVERY),
        }))
    }

    /// The board-run settings, read fresh from `board-runs.json`. `None` when
    /// board sync is off (a trial runtime), or the file is absent or unusable
    /// (said once in the log). board.json is not read.
    pub fn board_runs(&self) -> Option<BoardRunsSettings> {
        if !self.enabled {
            return None;
        }
        match load_runs(&self.root().join(RUNS_FILE_NAME)) {
            Ok(Some(runs)) => {
                *lock(&self.runs_warned) = None;
                let projects = runs
                    .repos
                    .iter()
                    .map(|repo| (repo.project.clone(), repo.path.clone()))
                    .collect();
                Some(BoardRunsSettings { runs, projects })
            }
            Ok(None) => None,
            Err(message) => {
                let mut last = lock(&self.runs_warned);
                if *last != Some(message) {
                    *last = Some(message);
                    (self.warning)("board runs", message);
                }
                None
            }
        }
    }

    /// Asks the board, with the picker's key, whether the assignee took
    /// `request_id` of `item_id` in `project` (`board_my_work` lists only the
    /// key's own work). Read only: nothing is written to the board.
    pub async fn taken_by_picker(
        &self,
        settings: &BoardRunsSettings,
        project: &str,
        item_id: &str,
        request_id: &str,
    ) -> Taken {
        if !project_ok(project) || !id_ok(item_id) || !id_ok(request_id) {
            return Taken::No;
        }
        let target = Target {
            url: settings.runs.url.clone(),
            key_file: settings.runs.picker_key_file.clone(),
            project: project.to_owned(),
            item_id: String::new(),
            fence: None,
        };
        let args = serde_json::json!({"project": project});
        let Ok(reply) = self.request(&target, "board_my_work", args).await else {
            return Taken::Unreached;
        };
        if reply.get("paused").and_then(|v| v.as_bool()) == Some(true) {
            return Taken::Paused;
        }
        let Some(items) = reply.get("items").and_then(|v| v.as_array()) else {
            return Taken::Unreached;
        };
        let text = |value: &serde_json::Value| value.as_str().unwrap_or_default().to_owned();
        for item in items {
            let handoff = &item["handoff"];
            if item["item_id"] == item_id
                && item["project"] == project
                && handoff["state"] == "accepted"
                && handoff["request_id"] == request_id
                && handoff["accepted_by"] == settings.runs.assignee.as_str()
            {
                let request_title = text(&handoff["title"]);
                let title = if request_title.trim().is_empty() {
                    text(&item["title"])
                } else {
                    request_title
                };
                // One line: it goes into the first prompt of the conversation.
                let source_ref = item["source_ref"]
                    .as_str()
                    .map(clean_line)
                    .filter(|reference| !reference.is_empty() && reference.len() <= REF_MAX);
                return Taken::Yes {
                    title: truncate(&clean_line(&title), TITLE_MAX),
                    source_ref,
                };
            }
        }
        Taken::No
    }

    /// The folder board.json is in (`~/.many-ai-cli`).
    fn root(&self) -> &Path {
        self.file.parent().unwrap_or_else(|| Path::new("."))
    }

    /// Says once, at Hub start, that a `local_taker` section in board.json is
    /// not acted on: the Hub takes no work by itself, and only `key_file` is
    /// read (for a request the person at this machine starts from the list).
    pub fn note_unused_local_taker(&self) {
        if !self.enabled {
            return;
        }
        if matches!(load(&self.file), Ok(Some(config)) if config.local_taker.is_some()) {
            (self.warning)(
                "board sync",
                "board.json has local_taker: the Hub does not take work from the board by itself. \
                 The unattended picker of Many Iris does that on this PC; the Hub reads only key_file, \
                 for work you start from the handed-over list",
            );
        }
    }

    fn warn_once(&self, message: &'static str) {
        let mut last = lock(&self.warned);
        if *last != Some(message) {
            *last = Some(message);
            (self.warning)("board sync", message);
        }
    }

    fn resolve(&self, details: &SessionDetails) -> Option<Seat> {
        if !self.enabled {
            return None;
        }
        let config = match load(&self.file) {
            Ok(Some(config)) => config,
            Ok(None) => return None,
            Err(message) => {
                self.warn_once(message);
                return None;
            }
        };
        let dir = details
            .git_root
            .clone()
            .unwrap_or_else(|| PathBuf::from(&details.snapshot.cwd));
        let cwd = PathBuf::from(&details.snapshot.cwd);
        let repo = config
            .repos
            .iter()
            .find(|r| inside(&dir, &r.path) || inside(&cwd, &r.path))?;
        let project = project_of(repo);
        if !project_ok(&project) {
            self.warn_once("board settings: project name unusable");
            return None;
        }
        let own_item = item_id(details);
        // A session started for handed-over work (same project only).
        let request = &details.snapshot.client_request_id;
        let claim = if request.is_empty() {
            None
        } else {
            lock(&self.claims)
                .remove(request)
                .filter(|claim| claim.project == project)
        };
        let (item_id, handoff, handoff_key) = match claim {
            Some(claim) => (claim.item_id, Some(claim.request_id), claim.accept_key),
            None => (own_item.clone(), None, None),
        };
        Some(Seat {
            target: Target {
                url: config.url,
                key_file: config.key_file,
                project,
                item_id,
                fence: None,
            },
            root: dir,
            links: repo.link_prefixes.clone(),
            provider: details.snapshot.provider.clone(),
            opening: title(details),
            handoff,
            handoff_key,
            own_item,
            run: None,
        })
    }

    /// The work the board's owner handed over that nobody has taken, for the
    /// listed repositories. Empty when the board is off or cannot be read.
    pub async fn handed_work(&self) -> Vec<HandedWork> {
        let mut found = Vec::new();
        if !self.enabled {
            return found;
        }
        let config = match load(&self.file) {
            Ok(Some(config)) => config,
            Ok(None) => return found,
            Err(message) => {
                self.warn_once(message);
                return found;
            }
        };
        // This machine takes a request the board has not routed yet, and one
        // for `local-claude` when `local_taker` holds that writer's key. A
        // request for anyone else (devin, muse, owner, hold, ...) cannot be
        // taken here and is not listed.
        let local = config.local_claude_key().is_some();
        let mut asked: Vec<String> = Vec::new();
        for repo in &config.repos {
            let project = project_of(repo);
            if !project_ok(&project) || asked.contains(&project) {
                continue;
            }
            asked.push(project.clone());
            let target = Target {
                url: config.url.clone(),
                key_file: config.key_file.clone(),
                project: project.clone(),
                item_id: String::new(),
                fence: None,
            };
            let Some(items) = self.items(&target).await else {
                continue;
            };
            for item in items {
                let Some(handoff) = item.handoff else {
                    continue;
                };
                let Some(request_id) = handoff.request_id.filter(|id| id_ok(id)) else {
                    continue;
                };
                if item.kind != "task" || handoff.state != "requested" || !id_ok(&item.item_id) {
                    continue;
                }
                let to = handoff.to.clone();
                if to
                    .as_deref()
                    .is_some_and(|to| !(local && to == LOCAL_CLAUDE))
                {
                    continue;
                }
                found.push(HandedWork {
                    project: project.clone(),
                    item_id: item.item_id,
                    request_id,
                    title: truncate(&clean_line(&item.title), TITLE_MAX),
                    requested_at: handoff.requested_at,
                    folder: repo.path.clone(),
                    to,
                });
                if found.len() >= HANDED_MAX {
                    return found;
                }
            }
        }
        found
    }

    /// Withdraws a request nobody has taken yet (the board's `take back`), so
    /// the work goes back on the pile. Only a request this Hub lists as open
    /// can be named; the board has the last word and refuses a taken one.
    pub async fn take_back(&self, item_id: &str, request_id: &str) -> TakeBack {
        let open = self.handed_work().await;
        let Some(work) = open
            .iter()
            .find(|work| work.item_id == item_id && work.request_id == request_id)
        else {
            return TakeBack::Gone;
        };
        let config = match load(&self.file) {
            Ok(Some(config)) => config,
            _ => return TakeBack::Unreached,
        };
        let target = Target {
            url: config.url,
            key_file: config.key_file,
            project: work.project.clone(),
            item_id: work.item_id.clone(),
            fence: None,
        };
        let args = serde_json::json!({"item_id": item_id, "request_id": request_id});
        match self.request(&target, "board_take_back_handoff", args).await {
            Ok(_) => TakeBack::Done,
            // Taken meanwhile, or a board without the tool: nothing was withdrawn.
            Err(Failed::Refused) => TakeBack::Refused,
            Err(Failed::Unreached) => TakeBack::Unreached,
        }
    }

    /// Remembers that the session about to register with `start_request` (its
    /// `client_request_id`) is started for `work`.
    pub fn claim(&self, start_request: &str, work: &HandedWork) {
        // A request for `local-claude` is taken with that writer's key.
        let accept_key = (work.to.as_deref() == Some(LOCAL_CLAUDE))
            .then(|| load(&self.file).ok().flatten())
            .flatten()
            .and_then(|config| config.local_claude_key().map(Path::to_path_buf));
        let mut claims = lock(&self.claims);
        if claims.len() >= CLAIMS_MAX {
            // Starts that never registered; none of them is waited for.
            claims.clear();
        }
        claims.insert(
            start_request.to_owned(),
            Claim {
                project: work.project.clone(),
                item_id: work.item_id.clone(),
                request_id: work.request_id.clone(),
                accept_key,
            },
        );
    }

    /// Forgets a start that did not happen.
    pub fn unclaim(&self, start_request: &str) {
        lock(&self.claims).remove(start_request);
    }

    /// Session registered (also called again on reattach; the board item is
    /// only re-announced when the board reports a change).
    pub fn session_started(self: &Arc<Self>, details: &SessionDetails) {
        let session = details.binding.session;
        if lock(&self.sessions).contains_key(&session) {
            return;
        }
        let seat = self.resolve(details);
        lock(&self.sessions).insert(session, seat.clone());
        if let Some(seat) = seat {
            let cwd = Path::new(&details.snapshot.cwd)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            self.enqueue(Job::Start {
                session,
                seat,
                text: truncate(
                    &format!("開始（{}、{cwd}）", details.snapshot.provider),
                    TEXT_MAX,
                ),
            });
        }
    }

    /// One confirmed DONE summary (not the fallback).
    pub fn turn_done(self: &Arc<Self>, details: Option<&SessionDetails>, summary: &DoneSummary) {
        let session = LiveSessionId(summary.session_id);
        let known = lock(&self.sessions).get(&session).cloned();
        let seat = match (known, details) {
            (Some(seat), _) => seat,
            (None, Some(details)) => {
                // Hub restarted after the session began: announce it first.
                self.session_started(details);
                lock(&self.sessions).get(&session).cloned().flatten()
            }
            (None, None) => None,
        };
        let Some(seat) = seat else { return };
        self.enqueue(Job::Note {
            session,
            seat,
            kind: kind_label(&summary.kind),
            summary: summary.text.trim().to_owned(),
        });
    }

    pub fn session_ended(self: &Arc<Self>, session: LiveSessionId, state: &str) {
        let Some(Some(seat)) = lock(&self.sessions).remove(&session) else {
            return;
        };
        let state = if state.trim().is_empty() {
            "ended"
        } else {
            state.trim()
        };
        self.enqueue(Job::End {
            session,
            target: seat.target,
            run: seat.run,
            text: truncate(&format!("終了（{state}）"), TEXT_MAX),
        });
    }

    fn enqueue(self: &Arc<Self>, job: Job) {
        {
            let mut queue = lock(&self.queue);
            if queue.len() >= QUEUE_MAX {
                self.warn_once("board sync queue full; dropped a write");
                return;
            }
            queue.push_back(job);
            if self.running.swap(true, Ordering::SeqCst) {
                return;
            }
        }
        let permit = match self.tasks.effect_permit() {
            Ok(permit) => permit,
            Err(_) => {
                let mut queue = lock(&self.queue);
                queue.clear();
                self.running.store(false, Ordering::SeqCst);
                return;
            }
        };
        let owner = self.clone();
        let cancellation = permit.cancellation();
        let _receipt = permit.start(async move {
            loop {
                let job = {
                    let mut queue = lock(&owner.queue);
                    match queue.pop_front() {
                        Some(job) => job,
                        None => {
                            owner.running.store(false, Ordering::SeqCst);
                            break;
                        }
                    }
                };
                tokio::select! {
                    _ = cancellation.token().cancelled() => break,
                    _ = owner.run(job) => {}
                }
            }
        });
    }

    async fn run(self: &Arc<Self>, job: Job) {
        match job {
            Job::Start {
                session,
                seat,
                text,
            } => self.start(session, &seat, text).await,
            Job::Note {
                session,
                seat,
                kind,
                summary,
            } => {
                // The seat may have changed since this was queued (a handed-over
                // request that could not be taken).
                let seat = lock(&self.sessions)
                    .get(&session)
                    .cloned()
                    .flatten()
                    .unwrap_or(seat);
                self.note(session, &seat, kind, &summary).await
            }
            Job::End {
                session,
                target,
                run,
                text,
            } => {
                let item_id = lock(&self.pieces)
                    .remove(&session)
                    .map(|piece| piece.item_id)
                    .unwrap_or_else(|| target.item_id.clone());
                if let Some(run) = run.filter(|run| run.fence.item_id == item_id) {
                    // The end is written while the run is still open (as the
                    // run, when this key took it); completing the run closes
                    // the item as done.
                    self.event(&target, &item_id, "session_end", text, None)
                        .await;
                    if !self.complete(&target, &run, "done").await {
                        let args = serde_json::json!({"item_id": item_id, "state": "done"});
                        self.call(&target, "board_upsert_item", args).await;
                    }
                    return;
                }
                let args = serde_json::json!({"item_id": item_id, "state": "done"});
                if self
                    .call(&target, "board_upsert_item", args)
                    .await
                    .is_some()
                {
                    self.event(&target, &item_id, "session_end", text, None)
                        .await;
                }
            }
        }
    }

    async fn start(self: &Arc<Self>, session: LiveSessionId, seat: &Seat, mut text: String) {
        let mut seat = seat.clone();
        let mut taken = false;
        if let Some(request) = seat.handoff.take() {
            let args = serde_json::json!({"item_id": seat.target.item_id, "request_id": request});
            let taker = Target {
                key_file: seat
                    .handoff_key
                    .clone()
                    .unwrap_or_else(|| seat.target.key_file.clone()),
                ..seat.target.clone()
            };
            if let Some(accepted) = self.call(&taker, "board_accept_handoff", args).await {
                taken = true;
                if let Some(fence) = fence_of(&accepted, &seat.target.item_id, &request) {
                    // The session writes with the Hub's key; only when that is
                    // also the key that took the work are its writes the run's.
                    if taker.key_file == seat.target.key_file {
                        seat.target.fence = Some(fence.clone());
                    }
                    seat.run = Some(Run {
                        key_file: taker.key_file.clone(),
                        fence,
                    });
                }
                text = truncate(
                    &format!("{text}（任された仕事 {request} を受けた）"),
                    TEXT_MAX,
                );
            } else {
                // Taken by someone else, taken back, or the board is away: the
                // session goes on as an ordinary one.
                seat.target.item_id = seat.own_item.clone();
            }
            let still_live = match lock(&self.sessions).get_mut(&session) {
                Some(slot) => {
                    *slot = Some(seat.clone());
                    true
                }
                None => false,
            };
            if !still_live && let Some(run) = seat.run.clone() {
                // The session ended while the work was being taken. Its end was
                // queued before the run existed and cannot close it, so the run
                // is completed here as stopped, and nothing is written as it.
                self.complete(&seat.target, &run, "stopped").await;
                return;
            }
            if let Some(run) = seat.run.clone() {
                self.keep_alive(session, seat.target.clone(), run);
            }
        }
        let seat = &seat;
        let target = &seat.target;
        // After a Hub restart the work may already be on the board, named and
        // in a later piece: continue there instead of resetting it.
        let known = self
            .items(target)
            .await
            .and_then(|items| resume(&items, &target.item_id, &seat.opening));
        let mut piece = known
            .clone()
            .unwrap_or_else(|| Piece::first(&target.item_id));
        if taken {
            piece.titled = true;
            piece.handed = true;
        }
        let args = if known.is_some() || taken {
            serde_json::json!({"item_id": piece.item_id, "state": "in_progress"})
        } else {
            serde_json::json!({
                "item_id": piece.item_id, "project": target.project, "kind": "task",
                "title": seat.opening, "state": "in_progress",
            })
        };
        if let Some(result) = self.call(target, "board_upsert_item", args).await
            && (taken || result.get("changed").and_then(|v| v.as_bool()) != Some(false))
        {
            self.event(target, &piece.item_id, "session_start", text, None)
                .await;
        }
        lock(&self.pieces).entry(session).or_insert(piece);
    }

    async fn note(&self, session: LiveSessionId, seat: &Seat, kind: &str, summary: &str) {
        let target = &seat.target;
        let mut prefixes = seat.links.clone();
        if summary.contains("https://")
            && let Some(git) = self.git.as_ref()
            && let Some(page) = git.origin_page(&seat.root.to_string_lossy()).await
        {
            prefixes.push(page);
        }
        let tails = tails_for(summary, &seat.root, Some(&target.url), &prefixes);
        let mut piece = lock(&self.pieces)
            .get(&session)
            .cloned()
            .unwrap_or_else(|| Piece::first(&target.item_id));
        let declared = tails.plan.clone().filter(|_| !piece.handed);
        if let Some(plan) = declared
            && piece.plan.as_ref() != Some(&plan)
        {
            if piece.linked {
                // The work moved on from the plan it is under: close this
                // piece, open the next. (Work that is under no plan yet takes
                // the plan named now, so a mistyped path costs no extra item.)
                let args = serde_json::json!({"item_id": piece.item_id, "state": "done"});
                self.call(target, "board_upsert_item", args).await;
                piece = Piece {
                    item_id: format!("{}/{}", target.item_id, piece.number + 1),
                    number: piece.number + 1,
                    plan: None,
                    settled: true,
                    linked: false,
                    exists: false,
                    titled: false,
                    handed: false,
                };
            }
            piece.plan = Some(plan);
            piece.settled = false;
        }
        let mut parent = None;
        if !piece.settled
            && let Some(plan) = piece.plan.clone()
        {
            match self.parent_for(target, &plan, &seat.root).await {
                Lookup::Found(item_id) => {
                    parent = Some(item_id);
                    piece.settled = true;
                }
                Lookup::Nothing => piece.settled = true,
                Lookup::Unread => {}
            }
        }
        let name = if piece.titled {
            None
        } else {
            work_title(&today(), &seat.provider, &tails.rest)
        };
        if !piece.exists || parent.is_some() || name.is_some() {
            let mut args = serde_json::json!({"item_id": piece.item_id});
            if !piece.exists {
                args["project"] = target.project.clone().into();
                args["kind"] = "task".into();
                args["state"] = "in_progress".into();
                args["title"] = name.clone().unwrap_or_else(|| seat.opening.clone()).into();
            } else if let Some(name) = &name {
                args["title"] = name.clone().into();
            }
            if let Some(parent) = &parent {
                args["parent_id"] = parent.clone().into();
            }
            let mut written = self
                .request(target, "board_upsert_item", args.clone())
                .await;
            let mut under = parent.is_some();
            if matches!(written, Err(Failed::Refused))
                && under
                && let Some(fields) = args.as_object_mut()
            {
                // A parent the board will not take (depth, another project)
                // must not cost the work its item or its name.
                fields.remove("parent_id");
                under = false;
                written = self.request(target, "board_upsert_item", args).await;
            }
            if written.is_ok() {
                piece.exists = true;
                piece.linked = piece.linked || under;
                piece.titled = piece.titled || name.is_some();
            }
        }
        let link = match tails.outcome {
            Some(outcome) => Some(outcome),
            None => self.commit_link(&tails.rest, &seat.root).await,
        };
        let text = truncate(
            &mask_outbound(&format!("[{kind}] {}", tails.rest)),
            TEXT_MAX,
        );
        self.event(target, &piece.item_id, "note", text, link).await;
        lock(&self.pieces).insert(session, piece);
    }

    /// The GitHub page of the first commit the summary names by hash that is on
    /// `origin`. Only what the summary itself names is linked: the repository's
    /// newest commit may be another session's work, and a commit that is not
    /// pushed has no page to open.
    async fn commit_link(&self, summary: &str, root: &Path) -> Option<String> {
        let git = self.git.as_ref()?;
        let root = root.to_string_lossy();
        for hash in commit_hashes(summary) {
            if let Some(url) = git.commit_page(&root, &hash).await
                && https_ok(&url)
            {
                return Some(url);
            }
        }
        None
    }

    /// The items of the target's project (no events).
    async fn items(&self, target: &Target) -> Option<Vec<Listed>> {
        let args = serde_json::json!({"project": target.project, "since_seq": NO_EVENTS});
        let result = self.call(target, "board_list", args).await?;
        serde_json::from_value(result.get("items")?.clone()).ok()
    }

    /// The item a piece of work for `plan` belongs under.
    async fn parent_for(&self, target: &Target, plan: &str, root: &Path) -> Lookup {
        let Some(items) = self.items(target).await else {
            return Lookup::Unread;
        };
        // A plan, issue or PR that points at the same place; a plan first when
        // several do (its steps often share the plan's file).
        let found = items
            .iter()
            .filter(|item| item.source_ref.as_deref() == Some(plan) && item.kind != "task")
            .min_by_key(|item| u8::from(item.kind != "plan"));
        if let Some(item) = found {
            return Lookup::Found(item.item_id.clone());
        }
        if plan.starts_with("https://") {
            return Lookup::Nothing;
        }
        let Some(title) = plan_title(root, plan) else {
            return Lookup::Nothing;
        };
        let item_id = plan_item_id(&target.project, plan);
        if items.iter().any(|item| item.item_id == item_id) {
            return Lookup::Nothing;
        }
        let mut args = serde_json::json!({
            "item_id": item_id, "project": target.project, "kind": "plan",
            "title": title, "state": "in_progress", "source_ref": plan,
        });
        let mut projects = items.iter().filter(|item| item.kind == "project");
        if let (Some(project), None) = (projects.next(), projects.next()) {
            args["parent_id"] = project.item_id.clone().into();
        }
        match self.call(target, "board_upsert_item", args).await {
            Some(_) => Lookup::Found(item_id),
            None => Lookup::Nothing,
        }
    }

    /// The target that speaks for `run`: the key that took it.
    fn run_target(target: &Target, run: &Run) -> Target {
        Target {
            key_file: run.key_file.clone(),
            item_id: run.fence.item_id.clone(),
            fence: None,
            ..target.clone()
        }
    }

    /// Tells the board the run is still working (renews its lease).
    async fn heartbeat(&self, target: &Target, run: &Run) -> Result<(), Failed> {
        let fence = &run.fence;
        let args = serde_json::json!({
            "item_id": fence.item_id, "request_id": fence.request_id, "generation": fence.generation,
        });
        self.request(
            &Self::run_target(target, run),
            "board_heartbeat_handoff",
            args,
        )
        .await
        .map(|_| ())
    }

    /// Completes the run (`done` or `stopped`); the board closes the item so.
    async fn complete(&self, target: &Target, run: &Run, outcome: &str) -> bool {
        let fence = &run.fence;
        let args = serde_json::json!({
            "item_id": fence.item_id, "request_id": fence.request_id,
            "generation": fence.generation, "outcome": outcome,
        });
        self.call(
            &Self::run_target(target, run),
            "board_complete_handoff",
            args,
        )
        .await
        .is_some()
    }

    /// Heartbeats a session's run until the session ends. A board that
    /// refuses the beat (the run was replaced, marked unknown or completed)
    /// ends it too; an unreachable board is tried again at the next beat.
    fn keep_alive(self: &Arc<Self>, session: LiveSessionId, target: Target, run: Run) {
        let Ok(permit) = self.tasks.effect_permit() else {
            return;
        };
        let owner = self.clone();
        let cancellation = permit.cancellation();
        let _receipt = permit.start(async move {
            loop {
                let every = *lock(&owner.heartbeat_every);
                tokio::select! {
                    _ = cancellation.token().cancelled() => break,
                    _ = tokio::time::sleep(every) => {}
                }
                let current = lock(&owner.sessions)
                    .get(&session)
                    .cloned()
                    .flatten()
                    .and_then(|seat| seat.run);
                if current.as_ref() != Some(&run) {
                    break;
                }
                if matches!(owner.heartbeat(&target, &run).await, Err(Failed::Refused)) {
                    break;
                }
            }
        });
    }

    async fn event(
        &self,
        target: &Target,
        item_id: &str,
        kind: &str,
        text: String,
        link: Option<String>,
    ) {
        let args = serde_json::json!({"item_id": item_id, "kind": kind, "text": text});
        if let Some(link) = link {
            let mut linked = args.clone();
            linked["ref"] = link.into();
            match self.request(target, "board_add_event", linked).await {
                // A link the board will not take must not cost the note.
                Err(Failed::Refused) => {}
                _ => return,
            }
        }
        self.call(target, "board_add_event", args).await;
    }

    async fn call(
        &self,
        target: &Target,
        tool: &str,
        arguments: serde_json::Value,
    ) -> Option<serde_json::Value> {
        self.request(target, tool, arguments).await.ok()
    }

    async fn request(
        &self,
        target: &Target,
        tool: &str,
        arguments: serde_json::Value,
    ) -> Result<serde_json::Value, Failed> {
        let result = self.structured_reply(target, tool, arguments).await?;
        if result.get("ok").and_then(|v| v.as_bool()) == Some(false) {
            self.warn_once("board refused the write");
            return Err(Failed::Refused);
        }
        Ok(result)
    }

    async fn structured_reply(
        &self,
        target: &Target,
        tool: &str,
        arguments: serde_json::Value,
    ) -> Result<serde_json::Value, Failed> {
        // A board on this machine is reached over plain http, and a loopback
        // port answers to whoever listens on it: while the board server is
        // down, another OS user can take the port and would be handed the
        // key. Like the Hub token, the key goes only to a listener of this
        // OS user, and is not even read otherwise (audit N29).
        let local = match local_port(&target.url) {
            Some(port) => {
                if !(self.own_listener)(port).unwrap_or(false) {
                    self.warn_once("board listener on this machine is not this user's");
                    return Err(Failed::Unreached);
                }
                true
            }
            None => false,
        };
        let Some(key) = read_key(&target.key_file) else {
            self.warn_once("board key file unreadable");
            return Err(Failed::Unreached);
        };
        let (tool, arguments) = fenced(target.fence.as_ref(), tool, arguments);
        let body = serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": tool, "arguments": arguments},
        });
        let client = if local {
            &self.local_client
        } else {
            &self.client
        };
        let mut response = match client
            .post(&target.url)
            .bearer_auth(key)
            .header("accept", "application/json")
            .json(&body)
            .send()
            .await
        {
            Ok(response) => response,
            Err(_) => {
                self.warn_once("board request failed");
                return Err(Failed::Unreached);
            }
        };
        if !response.status().is_success() {
            self.warn_once("board refused the write (HTTP status)");
            return Err(Failed::Unreached);
        }
        if response
            .content_length()
            .is_some_and(|length| length > RESPONSE_MAX as u64)
        {
            self.warn_once("board reply too large");
            return Err(Failed::Unreached);
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| Failed::Unreached)? {
            if bytes.len() + chunk.len() > RESPONSE_MAX {
                self.warn_once("board reply too large");
                return Err(Failed::Unreached);
            }
            bytes.extend_from_slice(&chunk);
        }
        let value: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|_| Failed::Unreached)?;
        let result = value
            .get("result")
            .and_then(|result| result.get("structuredContent"))
            .cloned()
            .ok_or(Failed::Unreached)?;
        Ok(result)
    }
}

mod confirmations;

#[cfg(test)]
mod tests;
