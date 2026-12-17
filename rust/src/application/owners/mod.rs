//! `many-ai-cli owners`: which AI session wrote each uncommitted hunk.
//!
//! Read-only. It reads the transcripts the providers already keep
//! ([`transcripts`]), reads the work tree's uncommitted changes through
//! observing Git commands ([`diff`]), and matches the two by line content
//! ([`label`]). It writes nothing: not the index, not the work tree, not the
//! transcripts, and it does not ask the Hub. A hunk that cannot be told is
//! listed as unknown with its reason, never given a guessed owner.
//!
//! The session the caller runs as is named with `--session <id>` (the
//! provider's own session id). Without it every hunk shows its session, and
//! none is marked as the caller's.
pub mod diff;
pub mod label;
#[cfg(test)]
mod tests;
pub mod transcripts;

use crate::{
    application::issue_cli::flags::{self, Kind},
    config::{Config, RuntimePaths},
    process::Cancellation,
};
use diff::{Area, GitRunner, Hunk, Snapshot};
use label::{FileRecords, Label, Reason};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};
use transcripts::{Format, Limits, Records, Source, Writer};

pub const USAGE: &str = "many-ai-cli owners [--session <id>] [--json] [--dir <path>]\n  Shows which AI session wrote each uncommitted hunk of the Git work tree,\n  read from the Claude Code and Codex transcripts. Reads only.\n  --session: your own session id (the provider's), to mark your hunks and your sub-agents'\n  --json: the same result as JSON, with the diff fingerprint and index blob ids\n  --dir: a folder inside the work tree (default: the current folder)";

/// A line above this many bytes marks its hunk as a generated-file suspect.
pub const LONG_LINE: usize = 16 * 1024;

#[derive(Clone, Debug)]
pub struct Options {
    pub dir: PathBuf,
    pub session: Option<String>,
    pub limits: Limits,
    /// Bytes of untracked files read in all ([`diff::UNTRACKED_TOTAL_CAP`]).
    pub untracked_total: u64,
}

/// How a writer relates to the session named with `--session`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Relation {
    Mine,
    MyChild,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct OwnerView {
    pub provider: String,
    pub session: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    pub home: String,
    /// Written by a sub-agent or by a session another session started.
    pub child: bool,
    /// The session itself and one of its sub-agents both wrote lines.
    pub with_sub_agent: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relation: Option<Relation>,
    pub last_edit: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LabelView {
    Owned {
        owner: OwnerView,
    },
    Mixed {
        sessions: Vec<OwnerView>,
    },
    Unknown {
        reason: Reason,
        description: &'static str,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct HunkView {
    pub path: String,
    pub area: Area,
    pub old_start: u64,
    pub old_lines: u64,
    pub new_start: u64,
    pub new_lines: u64,
    pub untracked: bool,
    pub fingerprint: String,
    pub label: LabelView,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LiveView {
    pub provider: String,
    pub session: String,
    pub home: String,
    pub cwd: String,
    pub last_write: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Summary {
    pub hunks: usize,
    pub owned: usize,
    pub owned_by_child: usize,
    pub mixed: usize,
    pub unknown: usize,
    pub unknown_by_reason: BTreeMap<Reason, usize>,
    pub mine: usize,
    pub my_children: usize,
    pub others: usize,
    /// Hunks already in the index.
    pub staged: usize,
    /// Staged hunks that are not the caller's (or its children's) own; all
    /// staged hunks without `--session`.
    pub staged_not_mine: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FileView {
    pub path: String,
    pub index_blob: Option<String>,
    pub untracked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReadView {
    #[serde(flatten)]
    pub stats: transcripts::ReadStats,
    pub elapsed_ms: u128,
    pub sources: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Report {
    pub root: String,
    pub head: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    pub diff_fingerprint: String,
    pub summary: Summary,
    pub records: ReadView,
    /// Sessions whose transcript was written recently and whose folder is in
    /// this work tree, as far as the transcripts tell (the Hub is not asked).
    pub live: Vec<LiveView>,
    pub files: Vec<FileView>,
    pub hunks: Vec<HunkView>,
}

/// Comparable spelling of a path: no verbatim prefix, `/` separators, and
/// case-folded where the file system ignores case.
fn normal(path: &str) -> String {
    let path = path
        .strip_prefix(r"\\?\")
        .or_else(|| path.strip_prefix("//?/"))
        .unwrap_or(path);
    let path = path.replace('\\', "/");
    let path = path.trim_end_matches('/').to_owned();
    if cfg!(windows) {
        path.to_lowercase()
    } else {
        path
    }
}

/// Tells which recorded paths are inside one work tree, and as which
/// repository-relative path.
struct PathMatcher {
    roots: Vec<String>,
    canonical_root: Option<String>,
    parents: HashMap<String, Option<String>>,
}
impl PathMatcher {
    fn new(root: &Path, cwd: &Path) -> Self {
        let mut roots = vec![normal(&root.to_string_lossy())];
        let canonical_root = std::fs::canonicalize(root)
            .ok()
            .map(|p| normal(&p.to_string_lossy()));
        if let Some(canonical) = &canonical_root {
            roots.push(canonical.clone());
        }
        // The folder the caller stands in may reach the work tree through a
        // link; its own spelling of the root is then another one to accept.
        if let (Some(canonical), Ok(real_cwd)) = (&canonical_root, std::fs::canonicalize(cwd)) {
            let real_cwd = normal(&real_cwd.to_string_lossy());
            if let Some(rest) = inside(&real_cwd, canonical) {
                let given = normal(&cwd.to_string_lossy());
                let depth = rest.split('/').filter(|p| !p.is_empty()).count();
                let mut spelled = given.as_str();
                for _ in 0..depth {
                    spelled = spelled.rsplit_once('/').map_or(spelled, |(head, _)| head);
                }
                roots.push(spelled.to_owned());
            }
        }
        roots.retain(|r| !r.is_empty());
        roots.sort();
        roots.dedup();
        Self {
            roots,
            canonical_root,
            parents: HashMap::new(),
        }
    }

    /// The comparable repository-relative path of `recorded`, if it is in
    /// the work tree.
    fn relative(&mut self, recorded: &str) -> Option<String> {
        let path = normal(recorded);
        for root in &self.roots {
            if let Some(rest) = inside(&path, root) {
                return (!rest.is_empty()).then(|| rest.to_owned());
            }
        }
        // Another spelling (a link, a short name): resolve the parent folder.
        let canonical = self.canonical_root.clone()?;
        let (parent, name) = recorded
            .replace('\\', "/")
            .rsplit_once('/')
            .map(|(p, n)| (p.to_owned(), n.to_owned()))?;
        let resolved = self
            .parents
            .entry(parent.clone())
            .or_insert_with(|| {
                std::fs::canonicalize(&parent)
                    .ok()
                    .map(|p| normal(&p.to_string_lossy()))
            })
            .clone()?;
        let rest = inside(&resolved, &canonical)?;
        let name = normal(&name);
        Some(if rest.is_empty() {
            name
        } else {
            format!("{rest}/{name}")
        })
    }
}

fn inside<'a>(path: &'a str, root: &str) -> Option<&'a str> {
    if path == root {
        return Some("");
    }
    path.strip_prefix(root)?.strip_prefix('/')
}

fn rfc3339(time: SystemTime) -> String {
    crate::proto::time::Timestamp::from_system_time(time)
        .and_then(|time| crate::proto::time::format_with_offset(time, 0, false))
        .unwrap_or_default()
}

/// The transcript folders to read: each subscription profile's home of the
/// providers whose transcripts are understood, and each provider's own
/// default home (moved by its config-directory variable when set).
pub fn sources(
    paths: &RuntimePaths,
    config: &Config,
    home: &Path,
    environment: &[String],
) -> Vec<Source> {
    let mut out: Vec<Source> = Vec::new();
    let mut push = |format: Format, base: PathBuf, label: String| {
        let root = base.join(match format {
            Format::Claude => "projects",
            Format::Codex => "sessions",
        });
        let key = std::fs::canonicalize(&root).unwrap_or_else(|_| root.clone());
        if out.iter().any(|s| {
            s.format == format
                && std::fs::canonicalize(&s.root).unwrap_or_else(|_| s.root.clone()) == key
        }) {
            return;
        }
        out.push(Source {
            format,
            root,
            home: label,
        });
    };
    for format in [Format::Claude, Format::Codex] {
        let provider = format.provider();
        for profile in config.subscriptions.get(provider).into_iter().flatten() {
            if let Ok(dir) = crate::config::resolve_subscription_profile_dir(
                paths,
                provider,
                profile,
                Some(home),
            ) {
                push(
                    format,
                    dir,
                    crate::config::normalize_subscription_id(&profile.id),
                );
            }
        }
        let variable = crate::profile::declared::builtin_config_dir_env(provider);
        let configured = variable.and_then(|name| {
            environment.iter().rev().find_map(|entry| {
                entry
                    .split_once('=')
                    .filter(|(key, value)| *key == name && !value.is_empty())
                    .map(|(_, value)| PathBuf::from(value))
            })
        });
        let default = configured
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(format!(".{provider}")));
        push(format, default, "default".into());
    }
    out
}

/// Read the transcripts and the work tree, and label every hunk.
pub async fn collect(
    paths: &RuntimePaths,
    sources: &[Source],
    git: &GitRunner,
    options: &Options,
    cancel: &Cancellation,
) -> Result<Report, String> {
    let snapshot = diff::snapshot(
        git,
        &options.dir,
        LONG_LINE,
        options.untracked_total,
        cancel,
    )
    .await?;
    let started = Instant::now();
    let now = SystemTime::now();
    let records = transcripts::read_all(paths, sources, &options.limits, now);
    let elapsed = started.elapsed();
    build_report(snapshot, records, sources.len(), elapsed, options, now)
}

fn build_report(
    snapshot: Snapshot,
    records: Records,
    source_count: usize,
    elapsed: Duration,
    options: &Options,
    now: SystemTime,
) -> Result<Report, String> {
    let mut matcher = PathMatcher::new(&snapshot.root, &options.dir);
    let me = match &options.session {
        Some(id) => Some(resolve_session(id, &records)?),
        None => None,
    };
    let mut by_file: HashMap<String, FileRecords> = HashMap::new();
    for record in &records.edits {
        if let Some(key) = matcher.relative(&record.path) {
            by_file.entry(key).or_default().add(record);
        }
    }
    let unreadable: BTreeSet<String> = records
        .unreadable_paths
        .iter()
        .filter_map(|p| matcher.relative(p))
        .collect();
    let info = |writer: &Writer| {
        records
            .sessions
            .get(&(writer.provider.clone(), writer.session.clone()))
    };
    let view = |writer: &Writer, with_sub_agent: bool, last_edit: String| {
        let session = info(writer);
        let parent = session.and_then(|s| s.parent.clone());
        let relation = me.as_ref().map(|me| {
            if writer.session == *me {
                if writer.agent.is_some() && !with_sub_agent {
                    Relation::MyChild
                } else {
                    Relation::Mine
                }
            } else if parent.as_deref() == Some(me.as_str()) {
                Relation::MyChild
            } else {
                Relation::Other
            }
        });
        OwnerView {
            provider: writer.provider.clone(),
            session: writer.session.clone(),
            agent: writer.agent.clone(),
            home: session.map(|s| s.home.clone()).unwrap_or_default(),
            child: writer.agent.is_some() || parent.is_some(),
            with_sub_agent,
            relation,
            last_edit,
        }
    };
    let mut summary = Summary::default();
    let mut hunks = Vec::new();
    let mut files: BTreeMap<String, FileView> = BTreeMap::new();
    for hunk in &snapshot.hunks {
        let key = normal(&hunk.path);
        let stale = stale(
            &snapshot.root.join(&hunk.path),
            now,
            options.limits.retention,
        );
        let label = label::label(hunk, by_file.get(&key), unreadable.contains(&key), stale);
        let label = match label {
            Label::Owned {
                writer,
                with_sub_agent,
                last_edit,
            } => LabelView::Owned {
                owner: view(&writer, with_sub_agent, last_edit),
            },
            Label::Mixed { writers } => LabelView::Mixed {
                sessions: writers
                    .iter()
                    .map(|w| view(w, false, String::new()))
                    .collect(),
            },
            Label::Unknown { reason } => LabelView::Unknown {
                reason,
                description: reason.describe(),
            },
        };
        count(&mut summary, hunk, &label, me.is_some());
        files.entry(hunk.path.clone()).or_insert_with(|| FileView {
            path: hunk.path.clone(),
            index_blob: snapshot.index_blobs.get(&hunk.path).cloned(),
            untracked: hunk.untracked,
        });
        hunks.push(view_hunk(hunk, label));
    }
    // Unknown first, then mixed, then owned; by path and place within each.
    hunks.sort_by(|a, b| {
        let rank = |h: &HunkView| match h.label {
            LabelView::Unknown { .. } => 0,
            LabelView::Mixed { .. } => 1,
            LabelView::Owned { .. } => 2,
        };
        (rank(a), a.area == Area::Index, &a.path, a.new_start).cmp(&(
            rank(b),
            b.area == Area::Index,
            &b.path,
            b.new_start,
        ))
    });
    let live = live(&records, &mut matcher, now, options.limits.recent);
    Ok(Report {
        root: snapshot.root.to_string_lossy().into_owned(),
        head: snapshot.head,
        session: me,
        diff_fingerprint: snapshot.fingerprint,
        summary,
        records: ReadView {
            stats: records.stats.clone(),
            elapsed_ms: elapsed.as_millis(),
            sources: source_count,
        },
        live,
        files: files.into_values().collect(),
        hunks,
    })
}

fn view_hunk(hunk: &Hunk, label: LabelView) -> HunkView {
    HunkView {
        path: hunk.path.clone(),
        area: hunk.area,
        old_start: hunk.old_start,
        old_lines: hunk.old_lines,
        new_start: hunk.new_start,
        new_lines: hunk.new_lines,
        untracked: hunk.untracked,
        fingerprint: hunk.fingerprint.clone(),
        label,
    }
}

fn count(summary: &mut Summary, hunk: &Hunk, label: &LabelView, has_self: bool) {
    let mine = matches!(
        label,
        LabelView::Owned { owner } if matches!(owner.relation, Some(Relation::Mine | Relation::MyChild))
    );
    if hunk.area == Area::Index {
        summary.staged += 1;
        if !has_self || !mine {
            summary.staged_not_mine += 1;
        }
        return;
    }
    summary.hunks += 1;
    match label {
        LabelView::Owned { owner } => {
            summary.owned += 1;
            if owner.child {
                summary.owned_by_child += 1;
            }
            match owner.relation {
                Some(Relation::Mine) => summary.mine += 1,
                Some(Relation::MyChild) => summary.my_children += 1,
                Some(Relation::Other) => summary.others += 1,
                None => {}
            }
        }
        LabelView::Mixed { .. } => summary.mixed += 1,
        LabelView::Unknown { reason, .. } => {
            summary.unknown += 1;
            *summary.unknown_by_reason.entry(*reason).or_default() += 1;
        }
    }
}

/// Whether the work-tree file last changed longer ago than `retention`.
fn stale(path: &Path, now: SystemTime, retention: Duration) -> bool {
    std::fs::symlink_metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|m| now.duration_since(m).ok())
        .is_some_and(|age| age > retention)
}

/// The full session id `id` names: itself, or the one session it is a
/// prefix of (at least 8 characters).
fn resolve_session(id: &str, records: &Records) -> Result<String, String> {
    let id = id.trim();
    let ids: BTreeSet<&String> = records.sessions.keys().map(|(_, s)| s).collect();
    if ids.contains(&id.to_owned()) {
        return Ok(id.to_owned());
    }
    let matches: Vec<_> = if id.chars().count() >= 8 {
        ids.iter().filter(|s| s.starts_with(id)).collect()
    } else {
        Vec::new()
    };
    match matches.as_slice() {
        [one] => Ok((**one).clone()),
        [] => Err(format!(
            "--session {id}: no transcript of that session was found"
        )),
        _ => Err(format!(
            "--session {id}: more than one session starts with this; give the full id"
        )),
    }
}

fn live(
    records: &Records,
    matcher: &mut PathMatcher,
    now: SystemTime,
    recent: Duration,
) -> Vec<LiveView> {
    let mut out = Vec::new();
    for ((provider, session), info) in &records.sessions {
        let (Some(cwd), Some(written)) = (&info.cwd, info.last_write) else {
            continue;
        };
        if now.duration_since(written).unwrap_or_default() > recent {
            continue;
        }
        let normalized = normal(cwd);
        let in_tree = matcher
            .roots
            .iter()
            .any(|root| inside(&normalized, root).is_some())
            || matcher.relative(&format!("{cwd}/.")).is_some();
        if !in_tree {
            continue;
        }
        out.push(LiveView {
            provider: provider.clone(),
            session: session.clone(),
            home: info.home.clone(),
            cwd: cwd.clone(),
            last_write: rfc3339(written),
        });
    }
    out.sort_by(|a, b| b.last_write.cmp(&a.last_write));
    out
}

fn short(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

/// A value for the text table with control characters (C0, DEL, C1) escaped,
/// so a path, id or folder name cannot move the cursor, recolour the terminal
/// or start a new table line. The JSON output keeps the values as they are.
fn safe(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        if c.is_control() {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

fn owner_text(owner: &OwnerView) -> String {
    let mut text = format!("{}:{}", safe(&owner.provider), safe(short(&owner.session)));
    if let Some(agent) = &owner.agent {
        text.push_str(&format!("/agent:{}", safe(short(agent))));
    }
    if !owner.home.is_empty() {
        text.push_str(&format!(" home={}", safe(&owner.home)));
    }
    if owner.child {
        text.push_str(" [child]");
    }
    if owner.with_sub_agent {
        text.push_str(" [+sub-agent]");
    }
    match owner.relation {
        Some(Relation::Mine) => text.push_str(" (mine)"),
        Some(Relation::MyChild) => text.push_str(" (my child)"),
        Some(Relation::Other) => text.push_str(" (other)"),
        None => {}
    }
    if !owner.last_edit.is_empty() {
        text.push_str(&format!(" last {}", safe(&owner.last_edit)));
    }
    text
}

fn range_text(hunk: &HunkView) -> String {
    if hunk.untracked {
        return format!("new file, {} lines", hunk.new_lines);
    }
    format!(
        "-{},{} +{},{}",
        hunk.old_start, hunk.old_lines, hunk.new_start, hunk.new_lines
    )
}

/// The table: counts first, then one line per hunk.
pub fn render(report: &Report) -> String {
    let s = &report.summary;
    let mut out = String::new();
    out.push_str(&format!("owners: {}\n", safe(&report.root)));
    // Without --session no hunk is the caller's, so every staged one counts.
    let staged = if report.session.is_some() {
        "staged by others"
    } else {
        "staged"
    };
    out.push_str(&format!(
        "unknown {} | mixed {} | {staged} {} | hunks {} (owned {}, by child {})\n",
        s.unknown, s.mixed, s.staged_not_mine, s.hunks, s.owned, s.owned_by_child
    ));
    if let Some(me) = &report.session {
        out.push_str(&format!(
            "session {}: mine {} | my children {} | others {}\n",
            safe(short(me)),
            s.mine,
            s.my_children,
            s.others
        ));
    }
    if !s.unknown_by_reason.is_empty() {
        let reasons: Vec<String> = s
            .unknown_by_reason
            .iter()
            .map(|(reason, n)| {
                format!(
                    "{}={n}",
                    serde_json::to_value(reason)
                        .ok()
                        .and_then(|v| v.as_str().map(str::to_owned))
                        .unwrap_or_default()
                )
            })
            .collect();
        out.push_str(&format!("unknown by reason: {}\n", reasons.join(" ")));
    }
    let r = &report.records;
    if r.stats.skipped_budget + r.stats.unopened + r.stats.skipped_deep > 0 {
        // Another session's records may be among them, so an owner below
        // may be missing a session that also wrote its lines.
        out.push_str(&format!(
            "warning: transcripts left unread: {} over the reading budget, {} could not be opened, {} folders deeper than known layouts; an owner below may miss a session\n",
            r.stats.skipped_budget, r.stats.unopened, r.stats.skipped_deep
        ));
    }
    if r.stats.unreadable > 0 {
        out.push_str(&format!(
            "warning: {} transcript records could not be read; the transcript format may have changed\n",
            r.stats.unreadable
        ));
    }
    out.push_str(&format!(
        "transcripts: {} read ({} MB, {} ms), {} partly read, {} skipped as older than retention, {} edit records\n",
        r.stats.transcripts,
        r.stats.bytes / (1024 * 1024),
        r.elapsed_ms,
        r.stats.partly_read,
        r.stats.skipped_old,
        r.stats.edit_records
    ));
    if report.live.is_empty() {
        out.push_str("recently active here: none seen in the transcripts\n");
    } else {
        out.push_str(
            "recently active here (transcript written recently, folder in this work tree):\n",
        );
        for live in &report.live {
            out.push_str(&format!(
                "  {}:{} home={} last write {}\n",
                safe(&live.provider),
                safe(short(&live.session)),
                safe(&live.home),
                safe(&live.last_write)
            ));
        }
    }
    if report.hunks.is_empty() {
        out.push_str("no uncommitted changes\n");
        return out;
    }
    out.push_str("hunks:\n");
    for hunk in &report.hunks {
        let area = if hunk.area == Area::Index {
            " [staged]"
        } else {
            ""
        };
        let who = match &hunk.label {
            LabelView::Owned { owner } => owner_text(owner),
            LabelView::Mixed { sessions } => format!(
                "mixed: {}",
                sessions
                    .iter()
                    .map(|o| format!("{}:{}", safe(&o.provider), safe(short(&o.session))))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            LabelView::Unknown { description, .. } => format!("unknown: {}", safe(description)),
        };
        out.push_str(&format!(
            "  {} ({}){area}  {who}\n",
            safe(&hunk.path),
            range_text(hunk)
        ));
    }
    out
}

/// Parsed `owners` arguments: `None` when help was asked for.
pub struct Invocation {
    pub json: bool,
    pub session: Option<String>,
    pub dir: Option<PathBuf>,
}
pub fn parse(args: &[String]) -> Result<Option<Invocation>, String> {
    let flags = flags::parse(
        args,
        &[
            ("json", Kind::Bool),
            ("session", Kind::String),
            ("dir", Kind::String),
        ],
    )?;
    if flags.help {
        return Ok(None);
    }
    if !flags.positional.is_empty() {
        return Err(format!(
            "owners: unexpected argument {}",
            flags.positional[0]
        ));
    }
    let session = flags.values.get("session").cloned();
    if session.as_deref().is_some_and(|s| s.trim().is_empty()) {
        return Err("owners: --session needs a session id".into());
    }
    Ok(Some(Invocation {
        json: flags.boolean("json"),
        session,
        dir: flags.values.get("dir").map(PathBuf::from),
    }))
}

/// Run `owners` for the binary: returns what to print.
pub async fn run(
    args: &[String],
    paths: &RuntimePaths,
    config: &Config,
    home: &Path,
    cwd: &Path,
    environment: &[String],
    cancel: &Cancellation,
) -> Result<String, String> {
    let Some(invocation) = parse(args)? else {
        return Ok(format!("{USAGE}\n"));
    };
    let dir = match invocation.dir {
        Some(dir) if dir.is_absolute() => dir,
        Some(dir) => cwd.join(dir),
        None => cwd.to_path_buf(),
    };
    let env = environment
        .iter()
        .filter_map(|entry| entry.split_once('='))
        .map(|(key, value)| (key.into(), Some(value.into())))
        .collect();
    let git = GitRunner {
        executable: crate::files::resolve_git(),
        env,
        timeout: Duration::from_secs(60),
    };
    let sources = sources(paths, config, home, environment);
    let options = Options {
        dir,
        session: invocation.session,
        limits: Limits::default(),
        untracked_total: diff::UNTRACKED_TOTAL_CAP,
    };
    let report = collect(paths, &sources, &git, &options, cancel).await?;
    if invocation.json {
        serde_json::to_string_pretty(&report)
            .map(|text| text + "\n")
            .map_err(|e| e.to_string())
    } else {
        Ok(render(&report))
    }
}
