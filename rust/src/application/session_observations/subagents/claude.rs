//! Fixed Go Claude child state machine, with explicit trial paths and bounded reads.
use super::ReadBudget;
use crate::{
    config::RuntimePaths,
    proto::{
        SubagentNode, SubagentTree,
        time::Timestamp,
        wire::{self, Field, GoWire, Schema},
    },
};
use serde::{Deserialize, Deserializer};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::Duration,
};
const PARENT_BYTES: usize = 2 * 1024 * 1024;
const PARENT_RECORDS: usize = 500;
const FRESH_MS: i64 = 600_000;
#[derive(Default)]
pub struct ReadStats {
    pub head_bytes: usize,
    pub tail_bytes: usize,
    pub parent_bytes: usize,
    pub metadata_bytes: usize,
    pub files_read: usize,
}

use serde_json::value::RawValue;
use std::sync::OnceLock;
mod decode;
mod files;
use decode::{decode_record, decode_schema, raw_field};
use files::*;

#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Meta {
    #[serde(deserialize_with = "null_default")]
    agent_type: String,
    #[serde(deserialize_with = "null_default")]
    description: String,
    #[serde(rename = "toolUseId", deserialize_with = "null_default")]
    tool_use_id: String,
    #[serde(deserialize_with = "null_default")]
    spawn_depth: i64,
    #[serde(rename = "parentAgentId", deserialize_with = "null_default")]
    parent_agent_id: String,
    #[serde(deserialize_with = "null_default")]
    model: String,
}
#[derive(Clone, Default)]
struct Child {
    meta: Meta,
    stamp: Stamp,
    started_at: i64,
    last_tool_name: String,
    last_tool_summary: String,
    tool_calls: i64,
    ever_running: bool,
    resolved: bool,
    failed: bool,
    finished_at: i64,
    /// tool_use id of the SendMessage that resumed this child; empty until it is resumed.
    /// Once set, the completion notice carrying this id (not `meta.tool_use_id`) decides the state.
    run_id: String,
}
#[derive(Clone, Default)]
struct Signal {
    launched: bool,
    resolved: bool,
    failed: bool,
    finished_at: i64,
}
/// Reader-owned metadata and state latches; no transcript body is retained.
#[derive(Clone, Default)]
pub struct State {
    parent: PathBuf,
    children: BTreeMap<String, Child>,
    parent_stamp: Option<Stamp>,
    signals: BTreeMap<String, Signal>,
    /// agent id -> tool_use id of its newest resume (SendMessage whose result has `resumedAgentId`).
    resumes: BTreeMap<String, String>,
    /// Agent id of a child that started its own children -> what its transcript says
    /// about them. A nested child's end is recorded there, never in the parent's.
    nested: BTreeMap<String, Nested>,
}
#[derive(Clone)]
struct Nested {
    stamp: Stamp,
    signals: BTreeMap<String, Signal>,
    resumes: BTreeMap<String, String>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Record {
    #[serde(rename = "type", deserialize_with = "null_default")]
    kind: String,
    #[serde(deserialize_with = "null_default")]
    timestamp: String,
    #[serde(deserialize_with = "null_default")]
    message: Message,
    #[serde(deserialize_with = "null_default")]
    operation: String,
    // Only queue-operation's notification tags are inspected; never retained.
    content: Option<Box<RawValue>>,
    #[serde(rename = "toolUseResult", deserialize_with = "some_raw")]
    tool_use_result: Option<Box<RawValue>>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Message {
    content: Option<Box<RawValue>>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Block {
    #[serde(rename = "type", deserialize_with = "null_default")]
    kind: String,
    #[serde(deserialize_with = "null_default")]
    id: String,
    #[serde(deserialize_with = "null_default")]
    tool_use_id: String,
    #[serde(deserialize_with = "null_default")]
    name: String,
    input: Option<Box<RawValue>>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct ToolResult {
    #[serde(rename = "isAsync", deserialize_with = "null_default")]
    is_async: bool,
    #[serde(deserialize_with = "null_default")]
    status: String,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Input {
    #[serde(deserialize_with = "null_default")]
    command: String,
    #[serde(deserialize_with = "null_default")]
    pattern: String,
    #[serde(deserialize_with = "null_default")]
    path: String,
    #[serde(deserialize_with = "null_default")]
    file_path: String,
}
fn some_raw<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Box<RawValue>>, D::Error> {
    Box::<RawValue>::deserialize(d).map(Some)
}
fn blocks(record: &Record) -> Vec<Block> {
    let Some(raw) = record.message.content.as_deref() else {
        return vec![];
    };
    let Ok(rows) = wire::decode_go_json_array(raw.get().as_bytes()) else {
        return vec![];
    };
    let mut out = vec![];
    for row in rows.unwrap_or_default() {
        let Ok(mut block) = decode_schema::<Block>(&row, "Block") else {
            return vec![];
        };
        block.input = raw_field(&row, "input");
        out.push(block);
    }
    out
}
fn summary(raw: Option<&RawValue>) -> String {
    let Some(raw) = raw else {
        return String::new();
    };
    let Ok(input) = wire::decode::<Input>(raw.get().as_bytes()) else {
        return String::new();
    };
    [input.command, input.pattern, input.path, input.file_path]
        .iter()
        .find(|s| !s.is_empty())
        .map(|s| clamp_summary(s))
        .unwrap_or_default()
}
pub fn read(
    parent: &Path,
    since: Timestamp,
    prior: State,
    budget: &ReadBudget,
    paths: &RuntimePaths,
    now: Timestamp,
) -> io::Result<(Option<SubagentTree>, State)> {
    read_with_stats(
        parent,
        since,
        prior,
        budget,
        paths,
        now,
        &mut ReadStats::default(),
    )
}
pub fn read_with_stats(
    parent: &Path,
    since: Timestamp,
    prior: State,
    budget: &ReadBudget,
    paths: &RuntimePaths,
    now: Timestamp,
    stats: &mut ReadStats,
) -> io::Result<(Option<SubagentTree>, State)> {
    read_inner(
        parent,
        millis(since),
        prior,
        budget,
        paths,
        millis(now),
        stats,
    )
}
#[cfg(test)]
mod tests;
pub(super) fn clamp_summary(value: &str) -> String {
    files::clamp_summary(value)
}
pub(super) fn parse_timestamp(value: &str) -> i64 {
    crate::proto::time::parse_rfc3339(value)
        .map(files::millis)
        .unwrap_or(0)
}
pub(super) fn drop_orphans(nodes: &mut BTreeMap<String, SubagentNode>) {
    loop {
        let victims: Vec<_> = nodes
            .iter()
            .filter(|(_, n)| !n.parent_id.is_empty() && !nodes.contains_key(&n.parent_id))
            .map(|(id, _)| id.clone())
            .collect();
        if victims.is_empty() {
            break;
        }
        for id in victims {
            nodes.remove(&id);
        }
    }
}
pub(super) fn pick_drop_victim(nodes: &BTreeMap<String, SubagentNode>) -> Option<String> {
    nodes
        .values()
        .filter(|n| matches!(n.state.as_str(), "done" | "failed"))
        .min_by_key(|n| (n.finished_at, &n.id))
        .or_else(|| nodes.values().min_by_key(|n| (n.started_at, &n.id)))
        .map(|n| n.id.clone())
}
fn null_default<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(
    d: D,
) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}
fn read_inner(
    parent: &Path,
    since: i64,
    mut state: State,
    budget: &ReadBudget,
    paths: &RuntimePaths,
    now: i64,
    stats: &mut ReadStats,
) -> io::Result<(Option<SubagentTree>, State)> {
    if state.parent != parent {
        state = State {
            parent: parent.into(),
            ..Default::default()
        };
    }
    if parent.extension().is_none_or(|e| e != "jsonl") {
        return Ok((None, state));
    }
    let subdir = parent.with_extension("").join("subagents");
    let entries = match list(paths, &subdir) {
        Ok(entries) => entries,
        Err(_) => return Ok((None, state)),
    };
    let mut next = BTreeMap::new();
    let mut nodes = BTreeMap::new();
    for entry in entries {
        if entry.is_dir {
            continue;
        }
        let filename = entry.name.clone();
        let Some(id) = filename
            .strip_prefix("agent-")
            .and_then(|s| s.strip_suffix(".meta.json"))
        else {
            continue;
        };
        if id.is_empty() {
            continue;
        }
        let cached = state.children.get(id);
        let Some(mut meta) = cached
            .map(|c| c.meta.clone())
            .or_else(|| read_meta(paths, &subdir.join(&filename), stats))
        else {
            continue;
        };
        if meta.agent_type == "workflow-subagent"
            || meta.description.is_empty()
            || meta.tool_use_id.is_empty()
        {
            continue;
        }
        if meta.spawn_depth <= 0 {
            meta.spawn_depth = 1;
        }
        let path = subdir.join(format!("agent-{id}.jsonl"));
        let Ok(stamp) = Stamp::read(paths, &path) else {
            continue;
        };
        let mut child = cached.cloned().unwrap_or_default();
        child.meta = meta.clone();
        if cached.is_none() || child.stamp != stamp {
            child.stamp = stamp;
            let (started, calls) = read_head(paths, &path, head_cap(budget), stamp.size, stats);
            child.started_at = started;
            child.tool_calls = calls;
            let (name, summary) =
                read_last_tool(paths, &path, tail_cap(budget), budget.read_time, stats);
            child.last_tool_name = name;
            child.last_tool_summary = summary;
        }
        let node = SubagentNode {
            id: id.into(),
            parent_id: if meta.spawn_depth >= 2 {
                meta.parent_agent_id
            } else {
                String::new()
            },
            depth: meta.spawn_depth,
            label: meta.description,
            agent_type: meta.agent_type,
            model: meta.model,
            started_at: child.started_at,
            last_activity_at: stamp.millis(),
            tool_calls: child.tool_calls,
            last_tool_name: child.last_tool_name.clone(),
            last_tool_summary: child.last_tool_summary.clone(),
            ..Default::default()
        };
        next.insert(id.to_string(), child);
        nodes.insert(id.to_string(), node);
    }
    state.children = next;
    if !nodes.is_empty() {
        let stamp = Stamp::read(paths, parent).ok();
        if state.parent_stamp.is_none() || stamp != state.parent_stamp {
            (state.signals, state.resumes) = scan_parent(paths, parent, budget.read_time, stats);
            state.parent_stamp = stamp;
        }
        let spawners: BTreeSet<String> = nodes
            .values()
            .filter(|n| nodes.contains_key(&n.parent_id))
            .map(|n| n.parent_id.clone())
            .collect();
        state.nested.retain(|id, _| spawners.contains(id));
        for id in spawners {
            let path = subdir.join(format!("agent-{id}.jsonl"));
            let Ok(stamp) = Stamp::read(paths, &path) else {
                continue;
            };
            if state.nested.get(&id).is_none_or(|n| n.stamp != stamp) {
                let (signals, resumes) = scan_parent(paths, &path, budget.read_time, stats);
                state.nested.insert(
                    id,
                    Nested {
                        stamp,
                        signals,
                        resumes,
                    },
                );
            }
        }
        for (id, node) in &mut nodes {
            let child = state.children.get_mut(id).expect("node owns child cache");
            // A newer resume starts a new run: forget the earlier verdict and judge by the
            // resume's own completion notice. Records without `resumedAgentId` never get here.
            let nested = state.nested.get(&node.parent_id);
            if let Some(run) = state
                .resumes
                .get(id)
                .or_else(|| nested.and_then(|n| n.resumes.get(id)))
                && child.run_id != *run
            {
                child.run_id = run.clone();
                child.resolved = false;
                child.failed = false;
                child.finished_at = 0;
                child.ever_running = true;
            }
            if !child.resolved {
                let key = if child.run_id.is_empty() {
                    &child.meta.tool_use_id
                } else {
                    &child.run_id
                };
                if let Some(signal) = state
                    .signals
                    .get(key)
                    .or_else(|| nested.and_then(|n| n.signals.get(key)))
                {
                    if signal.resolved {
                        child.resolved = true;
                        child.failed = signal.failed;
                        child.finished_at = signal.finished_at;
                        child.ever_running = true;
                    } else if signal.launched {
                        child.ever_running = true;
                    }
                } else if !child.run_id.is_empty()
                    && now.saturating_sub(child.stamp.millis()) > FRESH_MS
                {
                    // The resume fell out of the bounded parent tail and its child log has been
                    // quiet for FRESH_MS: stop reporting "running"; the last write is the end.
                    child.resolved = true;
                    child.finished_at = child.stamp.millis();
                }
                if !child.resolved
                    && !child.ever_running
                    && now.saturating_sub(child.stamp.millis()) <= FRESH_MS
                {
                    child.ever_running = true;
                }
            }
            node.state = if child.resolved && child.failed {
                "failed"
            } else if child.resolved {
                "done"
            } else if child.ever_running {
                "running"
            } else {
                "unknown"
            }
            .into();
            if child.resolved {
                node.finished_at = child.finished_at;
            }
        }
        end_quiet_children_of_ended_agents(&mut state, &mut nodes, now);
    }
    Ok((finish_tree(nodes, since, budget.max_nodes, now), state))
}
/// The record that ends a nested child can fall out of the bounded tail of its spawner's
/// transcript. A child whose spawner has ended and which has written nothing for FRESH_MS
/// is over too; its last write is the end.
fn end_quiet_children_of_ended_agents(
    state: &mut State,
    nodes: &mut BTreeMap<String, SubagentNode>,
    now: i64,
) {
    let ended: BTreeSet<String> = nodes
        .iter()
        .filter(|(_, n)| matches!(n.state.as_str(), "done" | "failed"))
        .map(|(id, _)| id.clone())
        .collect();
    for (id, node) in nodes {
        if !ended.contains(&node.parent_id) {
            continue;
        }
        let Some(child) = state.children.get_mut(id) else {
            continue;
        };
        if !child.resolved && now.saturating_sub(child.stamp.millis()) > FRESH_MS {
            child.resolved = true;
            child.finished_at = child.stamp.millis();
            node.state = "done".into();
            node.finished_at = child.finished_at;
        }
    }
}
fn read_head(
    paths: &RuntimePaths,
    path: &Path,
    cap: usize,
    size: u64,
    stats: &mut ReadStats,
) -> (i64, i64) {
    let Ok(bytes) = limited(paths, path, cap) else {
        return (0, 0);
    };
    stats.head_bytes += bytes.len();
    stats.files_read += 1;
    let mut started = None;
    let mut calls = 0;
    if size > cap as u64 {
        if let Some(line) = bytes.split(|b| *b == b'\n').next()
            && let Ok(record) = decode_record(line, "Transcript")
        {
            return (parse_timestamp(&record.timestamp), 0);
        }
        return (0, 0);
    }
    for line in bytes.split(|b| *b == b'\n') {
        let Ok(record) = decode_record(line, "Transcript") else {
            continue;
        };
        started.get_or_insert_with(|| parse_timestamp(&record.timestamp));
        if record.kind == "assistant" {
            calls += blocks(&record)
                .iter()
                .filter(|b| b.kind == "tool_use")
                .count() as i64;
        }
    }
    (started.unwrap_or(0), calls)
}
fn read_last_tool(
    paths: &RuntimePaths,
    path: &Path,
    cap: usize,
    read_time: Duration,
    stats: &mut ReadStats,
) -> (String, String) {
    for line in read_tail(paths, path, cap, false, read_time, stats) {
        let Ok(record) = decode_record(&line, "Transcript") else {
            continue;
        };
        if record.kind != "assistant" {
            continue;
        }
        for block in blocks(&record) {
            if block.kind == "tool_use" {
                return (block.name, summary(block.input.as_deref()));
            }
        }
    }
    (String::new(), String::new())
}
fn classify(status: &str) -> Option<bool> {
    let s = crate::proto::unicode::simple_lower(status.trim());
    if s == "completed" {
        Some(false)
    } else if s.contains("fail")
        || matches!(
            s.as_str(),
            "killed"
                | "stopped"
                | "cancelled"
                | "canceled"
                | "aborted"
                | "interrupted"
                | "error"
                | "timeout"
                | "timed_out"
        )
    {
        Some(true)
    } else {
        None
    }
}
fn mark(signals: &mut BTreeMap<String, Signal>, id: &str, completion: Option<bool>, ts: i64) {
    if id.is_empty() {
        return;
    }
    let signal = signals.entry(id.into()).or_default();
    if signal.resolved {
        return;
    }
    signal.launched = true;
    if let Some(failed) = completion {
        signal.resolved = true;
        signal.failed = failed;
        signal.finished_at = ts;
    }
}
/// `resumedAgentId` is read on its own and leniently: a value of another type, or a changed
/// shape, only means "no resume" and never disturbs the isAsync/status signals above.
fn resumed_agent(raw: &str) -> Option<String> {
    let value = raw_field(raw.as_bytes(), "resumedAgentId")?;
    serde_json::from_str::<String>(value.get())
        .ok()
        .filter(|id| !id.is_empty())
}
fn scan_parent(
    paths: &RuntimePaths,
    path: &Path,
    read_time: Duration,
    stats: &mut ReadStats,
) -> (BTreeMap<String, Signal>, BTreeMap<String, String>) {
    static NOTICE: OnceLock<regex::Regex> = OnceLock::new();
    static ID: OnceLock<regex::Regex> = OnceLock::new();
    static STATUS: OnceLock<regex::Regex> = OnceLock::new();
    let notice = NOTICE.get_or_init(|| {
        regex::Regex::new(r"(?s)<task-notification>(.*?)</task-notification>").unwrap()
    });
    let id_re = ID.get_or_init(|| {
        regex::Regex::new(
            r"<tool-use-id>[\t\n\x0c\r ]*([^<\t\n\x0c\r ]+)[\t\n\x0c\r ]*</tool-use-id>",
        )
        .unwrap()
    });
    let status_re = STATUS.get_or_init(|| {
        regex::Regex::new(r"<status>[\t\n\x0c\r ]*([^<\t\n\x0c\r ]+)[\t\n\x0c\r ]*</status>")
            .unwrap()
    });
    let mut signals = BTreeMap::new();
    let mut resumes = BTreeMap::new();
    // Records arrive newest first, so the first resume seen per agent is the latest run.
    for line in read_tail(paths, path, PARENT_BYTES, true, read_time, stats) {
        let Ok(record) = decode_record(&line, "Parent") else {
            continue;
        };
        let ts = parse_timestamp(&record.timestamp);
        match record.kind.as_str() {
            "assistant" => {
                for b in blocks(&record) {
                    if b.kind == "tool_use" {
                        mark(&mut signals, &b.id, None, ts);
                    }
                }
            }
            "user" => {
                if let Some(raw) = &record.tool_use_result
                    && let Some(agent) = resumed_agent(raw.get())
                    && let Some(block) = blocks(&record)
                        .into_iter()
                        .find(|b| b.kind == "tool_result" && !b.tool_use_id.is_empty())
                {
                    resumes.entry(agent).or_insert(block.tool_use_id);
                }
                if let Some(raw) = &record.tool_use_result
                    && let Ok(result) = decode_default::<ToolResult>(raw.get().as_bytes())
                    && let Some(block) = blocks(&record)
                        .into_iter()
                        .find(|b| b.kind == "tool_result" && !b.tool_use_id.is_empty())
                {
                    mark(
                        &mut signals,
                        &block.tool_use_id,
                        if result.is_async {
                            None
                        } else {
                            classify(&result.status)
                        },
                        ts,
                    );
                }
            }
            "queue-operation" if record.operation == "enqueue" => {
                if let Some(raw) = record.content.as_deref()
                    && let Ok(text) = serde_json::from_str::<String>(raw.get())
                    && let Some(inner) = notice.captures(&text)
                    && let Some(id) = id_re.captures(&inner[1])
                    && let Some(status) = status_re.captures(&inner[1])
                {
                    mark(&mut signals, &id[1], classify(&status[1]), ts);
                }
            }
            _ => {}
        }
    }
    (signals, resumes)
}
