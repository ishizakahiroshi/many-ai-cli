//! Matching hunks to the sessions whose edit records hold their lines.
//!
//! A line is matched by its content within the same file. Short lines (blank,
//! a brace, a list marker) say nothing about who wrote them and are not used
//! as evidence. A hunk gets an owner only when every evidence line is in the
//! records and one session (with or without its own sub-agents) is common to
//! all of them. Anything else is mixed or unknown, always with a reason.
use super::diff::Hunk;
use super::transcripts::{EditRecord, Writer};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// A line shorter than this (after trimming) is not evidence.
pub const MIN_EVIDENCE: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// No transcript records an edit of these lines.
    NoRecord,
    /// No record, and the file was last changed longer ago than transcripts
    /// are kept.
    OlderThanRetention,
    /// Some lines are recorded, others are not (an edit made outside the
    /// recorded tools, such as a script or a person).
    PartlyUnrecorded,
    /// A line, or an untracked file, too large to read: likely a generated
    /// file.
    GeneratedSuspected,
    /// A record that names this file could not be read.
    UnreadableRecord,
    /// Only blank or very short lines changed.
    ShortLinesOnly,
    Binary,
}
impl Reason {
    pub fn describe(self) -> &'static str {
        match self {
            Reason::NoRecord => "no session's transcript records these lines",
            Reason::OlderThanRetention => {
                "no record, and the file changed before the transcripts' retention period"
            }
            Reason::PartlyUnrecorded => {
                "some lines are recorded and others are not (a script or a person may have edited)"
            }
            Reason::GeneratedSuspected => {
                "a line or an untracked file is too large to read: possibly a generated file"
            }
            Reason::UnreadableRecord => "a transcript record naming this file could not be read",
            Reason::ShortLinesOnly => "only blank or very short lines changed",
            Reason::Binary => "binary content",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Label {
    Owned {
        /// The session; `agent` is set when only one of its sub-agents wrote
        /// the lines.
        writer: Writer,
        /// The session and at least one of its sub-agents both wrote lines.
        with_sub_agent: bool,
        last_edit: String,
    },
    /// More than one session wrote these lines (or identical lines).
    Mixed {
        writers: Vec<Writer>,
    },
    Unknown {
        reason: Reason,
    },
}

/// The lines each writer added and removed in one file, with the latest
/// record time per line.
#[derive(Debug, Default)]
pub struct FileRecords {
    added: BTreeMap<String, BTreeMap<Writer, String>>,
    removed: BTreeMap<String, BTreeMap<Writer, String>>,
}
impl FileRecords {
    pub fn add(&mut self, record: &EditRecord) {
        for (lines, side) in [
            (&record.added, &mut self.added),
            (&record.removed, &mut self.removed),
        ] {
            for line in lines {
                let Some(key) = evidence(line) else {
                    continue;
                };
                let at = side
                    .entry(key.to_owned())
                    .or_default()
                    .entry(record.writer.clone())
                    .or_default();
                if record.at > *at {
                    *at = record.at.clone();
                }
            }
        }
    }
}

/// The comparable form of a line, or `None` when it is too short to tell.
fn evidence(line: &str) -> Option<&str> {
    let trimmed = line.trim();
    (trimmed.chars().count() >= MIN_EVIDENCE).then_some(trimmed)
}

fn root(writer: &Writer) -> Writer {
    Writer {
        agent: None,
        ..writer.clone()
    }
}

/// Label one hunk. `records` holds this file's records, `unreadable` tells
/// that a record naming the file could not be read, and `stale` that the file
/// last changed before the transcripts' retention period.
pub fn label(hunk: &Hunk, records: Option<&FileRecords>, unreadable: bool, stale: bool) -> Label {
    let unknown = |reason| Label::Unknown { reason };
    if hunk.binary {
        return unknown(Reason::Binary);
    }
    if hunk.oversized {
        return unknown(Reason::GeneratedSuspected);
    }
    if unreadable {
        return unknown(Reason::UnreadableRecord);
    }
    let no_record = if stale {
        Reason::OlderThanRetention
    } else {
        Reason::NoRecord
    };
    let empty = FileRecords::default();
    let file = records.unwrap_or(&empty);
    let lines: Vec<_> = hunk
        .added
        .iter()
        .filter_map(|l| evidence(l).map(|l| (l, &file.added)))
        .chain(
            hunk.removed
                .iter()
                .filter_map(|l| evidence(l).map(|l| (l, &file.removed))),
        )
        .collect();
    if lines.is_empty() {
        return unknown(Reason::ShortLinesOnly);
    }
    let mut candidates: Vec<&BTreeMap<Writer, String>> = Vec::new();
    let mut missing = 0;
    for (line, side) in &lines {
        match side.get(*line) {
            Some(writers) if !writers.is_empty() => candidates.push(writers),
            _ => missing += 1,
        }
    }
    if candidates.is_empty() {
        return unknown(no_record);
    }
    if missing > 0 {
        return unknown(Reason::PartlyUnrecorded);
    }
    // The owner is the writer common to every evidence line (the intersection
    // of each line's writers), not the union. Identical lines are recorded by
    // many sessions over the retention period, mostly in edits long since
    // committed; a union would call nearly every hunk with a common line mixed.
    // The cost: when a line one session wrote is identical to a line the
    // owner recorded elsewhere in the same file, and the owner's own lines
    // sit in the same hunk, the whole hunk is the owner's. Whether the lines
    // of one hunk can be told apart by position is left to a later version.
    let common = |key: fn(&Writer) -> Writer| -> BTreeSet<Writer> {
        let mut sets = candidates
            .iter()
            .map(|writers| writers.keys().map(key).collect::<BTreeSet<_>>());
        let first = sets.next().unwrap_or_default();
        sets.fold(first, |acc, set| acc.intersection(&set).cloned().collect())
    };
    let last_edit = |writer: &Writer, by_root: bool| {
        candidates
            .iter()
            .flat_map(|writers| writers.iter())
            .filter(|(w, _)| {
                if by_root {
                    root(w) == *writer
                } else {
                    *w == writer
                }
            })
            .map(|(_, at)| at.clone())
            .max()
            .unwrap_or_default()
    };
    let exact = common(Writer::clone);
    if exact.len() == 1 {
        let writer = exact.into_iter().next().unwrap_or_else(|| unreachable!());
        return Label::Owned {
            last_edit: last_edit(&writer, false),
            writer,
            with_sub_agent: false,
        };
    }
    let rooted = common(root);
    if exact.is_empty() && rooted.len() == 1 {
        let writer = rooted.into_iter().next().unwrap_or_else(|| unreachable!());
        return Label::Owned {
            last_edit: last_edit(&writer, true),
            writer,
            with_sub_agent: true,
        };
    }
    let writers: BTreeSet<Writer> = if exact.is_empty() {
        candidates
            .iter()
            .flat_map(|writers| writers.keys().cloned())
            .collect()
    } else {
        exact
    };
    Label::Mixed {
        writers: writers.into_iter().collect(),
    }
}
