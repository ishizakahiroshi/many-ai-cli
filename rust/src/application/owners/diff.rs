//! The uncommitted changes of one work tree, as hunks.
//!
//! Every Git call goes through `process::git` as an observing command
//! (`GIT_OPTIONAL_LOCKS=0`, repository-named programs off). The work tree is
//! compared with plumbing `diff-index`, which never rewrites the index; the
//! index and the work tree are only read.
use crate::process::{
    self, Cancellation, ExitOutcome, SpawnOptions,
    git::{Access, GitCommand},
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    path::{Path, PathBuf},
    time::Duration,
};

/// Git's empty tree, compared against before the first commit.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
/// Output of one Git command above this is refused rather than cut.
const OUTPUT_CAP: usize = 256 * 1024 * 1024;
/// An untracked file above this is not read; its hunk is a generated-file
/// suspect.
pub const UNTRACKED_CAP: u64 = 8 * 1024 * 1024;
/// Untracked files are read up to this many bytes in all; the files past it
/// are not read and are generated-file suspects too.
pub const UNTRACKED_TOTAL_CAP: u64 = 256 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    /// HEAD against the work tree (everything a commit of all changes holds).
    Worktree,
    /// HEAD against the index (what is already staged).
    Index,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    /// Repository-relative path with `/` separators.
    pub path: String,
    pub area: Area,
    pub old_start: u64,
    pub old_lines: u64,
    pub new_start: u64,
    pub new_lines: u64,
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub binary: bool,
    pub untracked: bool,
    /// A line too large to read, or an untracked file too large to read.
    pub oversized: bool,
    pub fingerprint: String,
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub root: PathBuf,
    pub head: Option<String>,
    pub hunks: Vec<Hunk>,
    /// Repository-relative path to the blob id the index holds for it.
    pub index_blobs: BTreeMap<String, String>,
    pub untracked: Vec<String>,
    /// Changes when the work tree diff, the index diff or an untracked
    /// file's content changes.
    pub fingerprint: String,
}

/// Runs observing Git commands for one snapshot.
#[derive(Clone)]
pub struct GitRunner {
    pub executable: PathBuf,
    /// Overlay on this process's environment (`None` removes a variable).
    pub env: BTreeMap<OsString, Option<OsString>>,
    pub timeout: Duration,
}

impl GitRunner {
    pub async fn run(
        &self,
        cwd: &Path,
        args: &[&str],
        cancel: &Cancellation,
    ) -> Result<Vec<u8>, String> {
        let mut all: Vec<OsString> = vec![
            "-C".into(),
            cwd.as_os_str().into(),
            "-c".into(),
            "core.quotePath=false".into(),
        ];
        all.extend(args.iter().map(OsString::from));
        let command = GitCommand {
            executable: self.executable.clone(),
            args: all,
            cwd: cwd.into(),
            env: self.env.clone(),
            stdin: Vec::new(),
            timeout: self.timeout,
            output_cap: OUTPUT_CAP,
            pipe_drain_timeout: Duration::from_millis(250),
            user_action: false,
        };
        if command.access() != Access::Observe {
            return Err(format!("git {}: not a reading command", args.join(" ")));
        }
        let plan = command
            .plan()
            .map_err(|e| format!("git {}: {e}", args.join(" ")))?;
        let out = process::run_capped_with_options(
            &plan,
            cancel,
            SpawnOptions {
                stdin_null: true,
                no_window: true,
                ..Default::default()
            },
        )
        .await
        .map_err(|e| format!("git {}: {e}", args.join(" ")))?;
        if out.stdout_truncated || out.pipes_forced_closed {
            return Err(format!("git {}: output too large", args.join(" ")));
        }
        match out.outcome {
            ExitOutcome::Exited { code: Some(0), .. } => Ok(out.stdout),
            _ => Err(format!(
                "git {}: {}",
                args.join(" "),
                String::from_utf8_lossy(&out.stderr).trim()
            )),
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Read the uncommitted changes of the work tree that holds `cwd`. Untracked
/// files are read up to `untracked_total` bytes in all.
pub async fn snapshot(
    git: &GitRunner,
    cwd: &Path,
    long_line: usize,
    untracked_total: u64,
    cancel: &Cancellation,
) -> Result<Snapshot, String> {
    let root = git
        .run(cwd, &["rev-parse", "--show-toplevel"], cancel)
        .await?;
    let root = PathBuf::from(String::from_utf8_lossy(&root).trim());
    if root.as_os_str().is_empty() {
        return Err("not inside a Git work tree".into());
    }
    let head = git
        .run(
            &root,
            &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"],
            cancel,
        )
        .await
        .ok()
        .map(|out| String::from_utf8_lossy(&out).trim().to_owned())
        .filter(|head| !head.is_empty());
    let base = head.clone().unwrap_or_else(|| EMPTY_TREE.to_owned());
    let common = [
        "-p",
        "-U0",
        "--no-color",
        "--no-renames",
        "--full-index",
        base.as_str(),
        "--",
    ];
    let mut args = vec!["diff-index"];
    args.extend(common);
    let worktree = git.run(&root, &args, cancel).await?;
    let mut args = vec!["diff-index", "--cached"];
    args.extend(common);
    let index = git.run(&root, &args, cancel).await?;
    let others = git
        .run(
            &root,
            &["ls-files", "--others", "--exclude-standard", "-z"],
            cancel,
        )
        .await?;
    let stage = git
        .run(&root, &["ls-files", "--stage", "-z"], cancel)
        .await?;

    let mut fingerprint = Sha256::new();
    fingerprint.update(&worktree);
    fingerprint.update([0]);
    fingerprint.update(&index);
    fingerprint.update([0]);
    let mut hunks = parse(&worktree, Area::Worktree, long_line);
    hunks.extend(parse(&index, Area::Index, long_line));
    let mut untracked = Vec::new();
    let mut budget = untracked_total;
    for path in others.split(|b| *b == 0).filter(|p| !p.is_empty()) {
        let path = String::from_utf8_lossy(path).into_owned();
        let hunk = untracked_hunk(&root, &path, long_line, &mut budget);
        fingerprint.update(path.as_bytes());
        fingerprint.update([0]);
        fingerprint.update(hunk.fingerprint.as_bytes());
        fingerprint.update([0]);
        hunks.push(hunk);
        untracked.push(path);
    }
    let mut index_blobs = BTreeMap::new();
    for entry in stage.split(|b| *b == 0).filter(|e| !e.is_empty()) {
        // <mode> SP <object> SP <stage> TAB <path>
        let entry = String::from_utf8_lossy(entry);
        if let Some((meta, path)) = entry.split_once('\t') {
            let mut fields = meta.split(' ');
            let (_, Some(blob), Some(stage)) = (fields.next(), fields.next(), fields.next()) else {
                continue;
            };
            if stage == "0" {
                index_blobs.insert(path.to_owned(), blob.to_owned());
            }
        }
    }
    Ok(Snapshot {
        root,
        head,
        hunks,
        index_blobs,
        untracked,
        fingerprint: hex(&fingerprint.finalize()),
    })
}

fn hunk_fingerprint(hunk: &Hunk) -> String {
    let mut hash = Sha256::new();
    hash.update(hunk.path.as_bytes());
    hash.update(
        format!(
            "\0{}\0{},{} {},{}\0",
            hunk.binary, hunk.old_start, hunk.old_lines, hunk.new_start, hunk.new_lines
        )
        .as_bytes(),
    );
    for line in &hunk.removed {
        hash.update(b"-");
        hash.update(line.as_bytes());
        hash.update(b"\n");
    }
    for line in &hunk.added {
        hash.update(b"+");
        hash.update(line.as_bytes());
        hash.update(b"\n");
    }
    hex(&hash.finalize()[..8])
}

/// At most `cap` bytes of `file`; `Ok(None)` when it holds more.
fn read_capped(file: &Path, cap: u64) -> std::io::Result<Option<Vec<u8>>> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(file)?
        .take(cap.saturating_add(1))
        .read_to_end(&mut bytes)?;
    Ok((bytes.len() as u64 <= cap).then_some(bytes))
}

/// Stands for the content of a file that is not read.
fn unread_digest(digest: &mut Sha256, meta: &std::fs::Metadata) {
    let modified = meta
        .modified()
        .ok()
        .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    digest.update(format!("size:{} modified:{modified}", meta.len()).as_bytes());
}

/// One untracked file as a hunk. A symbolic link is not followed: like Git,
/// its content is the text of its target. A regular file is read within
/// `UNTRACKED_CAP` and what is left of `budget`; past either it is not read.
/// Anything else (a folder, a device) is not read and counts as binary.
fn untracked_hunk(root: &Path, path: &str, long_line: usize, budget: &mut u64) -> Hunk {
    let mut hunk = Hunk {
        path: path.to_owned(),
        area: Area::Worktree,
        old_start: 0,
        old_lines: 0,
        new_start: 1,
        new_lines: 0,
        added: Vec::new(),
        removed: Vec::new(),
        binary: false,
        untracked: true,
        oversized: false,
        fingerprint: String::new(),
    };
    let file = root.join(path);
    let mut digest = Sha256::new();
    match std::fs::symlink_metadata(&file) {
        Ok(meta) if meta.file_type().is_symlink() => match std::fs::read_link(&file) {
            Ok(target) => {
                let target = target.to_string_lossy().into_owned();
                digest.update(b"link:");
                digest.update(target.as_bytes());
                if target.len() > long_line {
                    hunk.oversized = true;
                }
                hunk.added.push(target);
            }
            Err(_) => hunk.binary = true,
        },
        Ok(meta) if meta.is_file() => {
            let cap = UNTRACKED_CAP.min(*budget);
            let bytes = if meta.len() > cap {
                Ok(None)
            } else {
                read_capped(&file, cap)
            };
            match bytes {
                Ok(None) => {
                    hunk.oversized = true;
                    unread_digest(&mut digest, &meta);
                }
                Ok(Some(bytes)) => {
                    *budget = budget.saturating_sub(bytes.len() as u64);
                    digest.update(&bytes);
                    if bytes.contains(&0) {
                        hunk.binary = true;
                    } else {
                        let text = String::from_utf8_lossy(&bytes);
                        for line in text.lines() {
                            if line.len() > long_line {
                                hunk.oversized = true;
                            }
                            hunk.added.push(line.trim_end_matches('\r').to_owned());
                        }
                    }
                }
                Err(_) => hunk.binary = true,
            }
        }
        _ => hunk.binary = true,
    }
    hunk.new_lines = hunk.added.len() as u64;
    hunk.fingerprint = format!(
        "{}{}",
        hunk_fingerprint(&hunk),
        &hex(&digest.finalize())[..8]
    );
    hunk
}

/// Undo Git's C-style quoting of a path (`"a\tb"`), as `diff` prints a path
/// with special characters even with `core.quotePath=false`.
fn unquote(path: &str) -> String {
    let Some(inner) = path.strip_prefix('"').and_then(|p| p.strip_suffix('"')) else {
        return path.to_owned();
    };
    let mut bytes = Vec::new();
    let mut chars = inner.bytes().peekable();
    while let Some(b) = chars.next() {
        if b != b'\\' {
            bytes.push(b);
            continue;
        }
        match chars.next() {
            Some(b'n') => bytes.push(b'\n'),
            Some(b't') => bytes.push(b'\t'),
            Some(b'"') => bytes.push(b'"'),
            Some(b'\\') => bytes.push(b'\\'),
            Some(d @ b'0'..=b'7') => {
                let mut value = u32::from(d - b'0');
                for _ in 0..2 {
                    if let Some(&n @ b'0'..=b'7') = chars.peek() {
                        value = value * 8 + u32::from(n - b'0');
                        chars.next();
                    }
                }
                bytes.push(value as u8);
            }
            Some(other) => bytes.push(other),
            None => {}
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn range(text: &str) -> Option<(u64, u64)> {
    let (start, count) = text.split_once(',').unwrap_or((text, "1"));
    Some((start.parse().ok()?, count.parse().ok()?))
}

/// Parse `git diff -p -U0` output into hunks.
pub fn parse(bytes: &[u8], area: Area, long_line: usize) -> Vec<Hunk> {
    let mut hunks: Vec<Hunk> = Vec::new();
    let mut path: Option<String> = None;
    let mut old_path: Option<String> = None;
    let mut in_hunk = false;
    let mut file_has_hunk = false;
    let finish = |hunks: &mut Vec<Hunk>| {
        if let Some(last) = hunks.last_mut()
            && last.fingerprint.is_empty()
        {
            last.fingerprint = hunk_fingerprint(last);
        }
    };
    for raw in bytes.split(|b| *b == b'\n') {
        let line = String::from_utf8_lossy(raw);
        let line = line.as_ref();
        if line.starts_with("diff --git ") {
            finish(&mut hunks);
            path = None;
            old_path = None;
            in_hunk = false;
            file_has_hunk = false;
            continue;
        }
        if !in_hunk {
            if let Some(p) = line.strip_prefix("--- ") {
                old_path = (p != "/dev/null").then(|| {
                    let p = unquote(p);
                    p.strip_prefix("a/").map(str::to_owned).unwrap_or(p)
                });
                continue;
            }
            if let Some(p) = line.strip_prefix("+++ ") {
                path = if p == "/dev/null" {
                    old_path.clone()
                } else {
                    let p = unquote(p);
                    Some(p.strip_prefix("b/").map(str::to_owned).unwrap_or(p))
                };
                continue;
            }
            if line.starts_with("Binary files ") && !file_has_hunk {
                let name = path.clone().or_else(|| {
                    // "Binary files a/x and b/y differ"
                    let rest = line
                        .strip_prefix("Binary files ")?
                        .strip_suffix(" differ")?;
                    let (left, right) = rest.split_once(" and ")?;
                    let pick = if right == "/dev/null" { left } else { right };
                    let pick = unquote(pick);
                    Some(
                        pick.strip_prefix("a/")
                            .or_else(|| pick.strip_prefix("b/"))
                            .map(str::to_owned)
                            .unwrap_or(pick),
                    )
                });
                if let Some(name) = name {
                    hunks.push(Hunk {
                        path: name,
                        area,
                        old_start: 0,
                        old_lines: 0,
                        new_start: 0,
                        new_lines: 0,
                        added: Vec::new(),
                        removed: Vec::new(),
                        binary: true,
                        untracked: false,
                        oversized: false,
                        fingerprint: String::new(),
                    });
                    file_has_hunk = true;
                }
                continue;
            }
        }
        if let Some(header) = line.strip_prefix("@@ -") {
            let Some(ranges) = header.split(" @@").next() else {
                continue;
            };
            let Some((old, new)) = ranges.split_once(" +") else {
                continue;
            };
            let (Some((old_start, old_lines)), Some((new_start, new_lines)), Some(name)) = (
                range(old),
                range(new),
                path.clone().or_else(|| old_path.clone()),
            ) else {
                continue;
            };
            finish(&mut hunks);
            hunks.push(Hunk {
                path: name,
                area,
                old_start,
                old_lines,
                new_start,
                new_lines,
                added: Vec::new(),
                removed: Vec::new(),
                binary: false,
                untracked: false,
                oversized: false,
                fingerprint: String::new(),
            });
            in_hunk = true;
            file_has_hunk = true;
            continue;
        }
        if !in_hunk {
            continue;
        }
        let Some(hunk) = hunks.last_mut() else {
            continue;
        };
        let (target, rest) = if let Some(rest) = line.strip_prefix('+') {
            (&mut hunk.added, rest)
        } else if let Some(rest) = line.strip_prefix('-') {
            (&mut hunk.removed, rest)
        } else {
            continue;
        };
        if rest.len() > long_line {
            hunk.oversized = true;
        }
        target.push(rest.trim_end_matches('\r').to_owned());
    }
    finish(&mut hunks);
    hunks
}
