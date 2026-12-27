//! The copy of a file's earlier bytes that a save keeps while it writes (U18),
//! and what happens to a copy the save never came back for (audit N16).
//!
//! A save copies the file into `<Temporary>/save-backups/<id>.bak` and writes
//! `<id>.json` beside it: the file's path, the folder the save was allowed
//! from, the time and the size. A save that finishes removes both. A Hub that
//! stops in the middle of the write leaves both, and the file half written.
//! The next Hub lists such copies for the UI, and the user puts the earlier
//! content back or deletes the copy. Nothing here is removed by age until the
//! user has been shown it.
use super::{Result, content::text_file, err, safe_fs::Dir, scope::Scope};
use crate::{
    config::paths::{Resource, RuntimePaths},
    hub::http::{Request, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub(super) const LIST: &str = "/api/files-save-leftovers";
pub(super) const RESTORE: &str = "/api/files-save-leftover-restore";
pub(super) const DISCARD: &str = "/api/files-save-leftover-discard";

/// A copy is kept this long after the user was first shown it.
const KEEP: Duration = Duration::from_secs(7 * 24 * 3600);
/// A record whose copy is missing is removed once it is this old; younger, it
/// may belong to a save that is just starting.
const ORPHAN: Duration = Duration::from_secs(3600);
const RECORD_MAX: usize = 64 * 1024;

/// The copies saves of this process are using right now. They are not
/// leftovers: never listed, never removed by anyone but their save.
static ACTIVE: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
fn active() -> MutexGuard<'static, BTreeSet<PathBuf>> {
    ACTIVE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What is written beside a copy, so that it can be matched to its file.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Record {
    /// The file the copy was taken from.
    path: String,
    /// The folder the save was allowed from. Putting the copy back is checked
    /// against the same folder again.
    cwd: String,
    saved_at: String,
    // Missing in a legacy record is not evidence of an empty file.
    size: Option<u64>,
    /// When the copy was first listed for the user, in Unix seconds; 0 until
    /// then.
    notified: u64,
}

fn folder(paths: &RuntimePaths) -> PathBuf {
    paths.resource(Resource::Temporary).join("save-backups")
}
fn copy_name(id: &str) -> String {
    format!("{id}.bak")
}
fn record_name(id: &str) -> String {
    format!("{id}.json")
}
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric())
}
fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
fn read_record(dir: &Dir, id: &str) -> Option<Record> {
    serde_json::from_slice(&dir.read(&record_name(id), RECORD_MAX).ok()?).ok()
}
fn remove(dir: &Dir, id: &str) {
    let _ = dir.remove_file(&copy_name(id));
    let _ = dir.remove_file(&record_name(id));
}

/// Removes the copies the user was shown more than `KEEP` ago, and records
/// whose copy is gone. A copy nobody was shown stays, however old.
fn expire(dir: &Dir) {
    let now = unix_now();
    let names = dir.entries().unwrap_or_default();
    for name in &names {
        let Some(id) = name.strip_suffix(".json") else {
            continue;
        };
        if !valid_id(id) || active().contains(&dir.path().join(id)) {
            continue;
        }
        let shown_long_ago = read_record(dir, id)
            .is_some_and(|r| r.notified != 0 && now.saturating_sub(r.notified) > KEEP.as_secs());
        let orphan = !names.contains(&copy_name(id))
            && dir
                .metadata(name)
                .ok()
                .and_then(|meta| meta.modified().ok())
                .and_then(|at| SystemTime::now().duration_since(at).ok())
                .is_some_and(|age| age > ORPHAN);
        if shown_long_ago || orphan {
            remove(dir, id);
        }
    }
}

pub(super) struct SaveBackup {
    dir: Dir,
    id: String,
    file: Option<(File, u64)>,
}
impl SaveBackup {
    fn claim(dir: Dir, id: String) -> Option<Self> {
        if !active().insert(dir.path().join(&id)) {
            return None;
        }
        Some(Self {
            dir,
            id,
            file: None,
        })
    }
    pub(super) fn take(original: &mut File, path: &Path, s: &Scope) -> io::Result<Self> {
        let dir = Dir::open_or_create_private_components(&folder(&s.paths))?;
        expire(&dir);
        let id = crate::process::random_token()?[..24].to_owned();
        Self::claim(dir, id)
            .ok_or(io::ErrorKind::AlreadyExists)?
            .fill(original, path, s)
    }
    fn fill(mut self, original: &mut File, path: &Path, s: &Scope) -> io::Result<Self> {
        let name = copy_name(&self.id);
        self.dir.create_new(&name, &[], 0o600)?;
        if let Err(error) = self.write_copy(original, path, s) {
            // We own only this copy. A conflicting record belongs to another save.
            let _ = self.dir.remove_file(&name);
            return Err(error);
        }
        Ok(self)
    }
    fn write_copy(&mut self, original: &mut File, path: &Path, s: &Scope) -> io::Result<()> {
        let size = original.metadata()?.len();
        let record = Record {
            path: path.to_string_lossy().into_owned(),
            cwd: s.cwd.to_string_lossy().into_owned(),
            saved_at: super::time::format_utc(SystemTime::now())
                .map_err(|_| io::Error::other("the clock cannot be written as a time"))?,
            size: Some(size),
            notified: 0,
        };
        let mut file = self.dir.open_file(&copy_name(&self.id), true)?;
        original.seek(SeekFrom::Start(0))?;
        write_over(&mut file, original, size)?;
        // Publish the restore destination only after the exact copy is synced.
        self.dir
            .create_new(&record_name(&self.id), &serde_json::to_vec(&record)?, 0o600)?;
        self.file = Some((file, size));
        Ok(())
    }
    pub(super) fn restore(&mut self, original: &mut File) -> io::Result<()> {
        let (file, size) = self
            .file
            .as_mut()
            .ok_or_else(|| io::Error::other("the copy was not written"))?;
        if file.metadata()?.len() != *size {
            return Err(io::Error::other("backup size changed"));
        }
        file.seek(SeekFrom::Start(0))?;
        write_over(original, file, *size)
    }
    pub(super) fn path(&self) -> PathBuf {
        self.dir.path().join(copy_name(&self.id))
    }
    pub(super) fn discard(mut self) {
        // Closed first: Windows does not remove an open file.
        self.file.take();
        remove(&self.dir, &self.id);
    }
}
impl Drop for SaveBackup {
    /// A save that ends without `discard` could not put the file back. Its
    /// copy stays on disk and is a leftover from here on.
    fn drop(&mut self) {
        active().remove(&self.dir.path().join(&self.id));
    }
}

fn list(paths: &RuntimePaths) -> io::Result<Vec<Value>> {
    let folder = folder(paths);
    if !folder.is_dir() {
        return Ok(Vec::new());
    }
    let dir = Dir::open_or_create_private_components(&folder)?;
    expire(&dir);
    let mut leftovers = Vec::new();
    for name in dir.entries()? {
        let Some(id) = name.strip_suffix(".bak") else {
            continue;
        };
        if !valid_id(id) || active().contains(&dir.path().join(id)) {
            continue;
        }
        let Ok(meta) = dir.metadata(&name) else {
            continue;
        };
        // An interrupted copy or an old backup may have no record.
        // Without a destination it can only be discarded.
        let mut record = read_record(&dir, id).unwrap_or_else(|| Record {
            saved_at: meta
                .modified()
                .ok()
                .and_then(|at| super::time::format_utc(at).ok())
                .unwrap_or_default(),
            size: Some(meta.len()),
            ..Default::default()
        });
        if record.notified == 0 {
            // Listed here is shown to the user: the days of `KEEP` start now.
            record.notified = unix_now();
            let _ = dir.replace(&record_name(id), &serde_json::to_vec(&record)?, 0o600);
        }
        // Like an unrecorded copy, a partial copy can only be discarded.
        if record.size != Some(meta.len()) || record.cwd.is_empty() {
            record.path.clear();
        }
        leftovers.push(json!({
            "id": id,
            "path": record.path,
            "saved_at": record.saved_at,
            "size": meta.len(),
            "backup": dir.path().join(&name),
        }));
    }
    Ok(leftovers)
}

fn write_over(file: &mut File, from: &mut impl Read, size: u64) -> io::Result<()> {
    file.seek(SeekFrom::Start(0))?;
    // A short read can end successfully. Detect growth as well as early EOF.
    if io::copy(&mut from.take(size.saturating_add(1)), file)? != size {
        return Err(io::Error::other("source size changed during copy"));
    }
    file.set_len(size)?;
    file.sync_all()
}

/// Writes the copy over its file, under the rules of a save: the path is
/// checked against the folder the save was allowed from, the file is locked,
/// and the content being replaced is itself copied until the write is done.
fn put_back(dir: &Dir, id: &str, paths: &RuntimePaths) -> Result<()> {
    let kept_at = dir.path().join(copy_name(id));
    let record = read_record(dir, id)
        .filter(|r| !r.path.is_empty() && !r.cwd.is_empty())
        .ok_or_else(|| {
            err(
                409,
                "no_record",
                &format!(
                    "this copy has no record of its file; it is kept at {}",
                    kept_at.display()
                ),
            )
        })?;
    let path = PathBuf::from(&record.path);
    let scope = Scope::new(PathBuf::from(&record.cwd), paths.clone());
    let (parent, name) = scope.write_parent(&path)?;
    if !text_file(&path) {
        return Err(err(403, "forbidden", "not a previewable text file"));
    }
    let file = parent.open_file(&name, true).map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            err(
                404,
                "file_gone",
                &format!(
                    "the file is no longer there; its earlier content is kept at {}",
                    kept_at.display()
                ),
            )
        } else {
            super::io_error(e, "open_failed")
        }
    })?;
    super::mutation::lock_for_save(&file)?;
    let earlier = dir
        .open_file(&copy_name(id), false)
        .map_err(|e| super::io_error(e, "open_failed"))?;
    super::mutation::lock_for_save(&earlier)?;
    let size = earlier
        .metadata()
        .map_err(|e| super::io_error(e, "stat_failed"))?
        .len();
    if record.size != Some(size) {
        return Err(err(409, "incomplete_backup", "backup size does not match"));
    }
    restore_from(file, &path, &scope, earlier, size)
}

fn restore_from(
    mut file: File,
    path: &Path,
    scope: &Scope,
    mut earlier: impl Read,
    size: u64,
) -> Result<()> {
    let mut replaced = SaveBackup::take(&mut file, path, scope)
        .map_err(|e| super::io_error(e, "backup_failed"))?;
    match write_over(&mut file, &mut earlier, size) {
        Ok(()) => {
            replaced.discard();
            Ok(())
        }
        Err(error) => {
            if replaced.restore(&mut file).is_ok() {
                replaced.discard();
                return Err(super::io_error(error, "write_failed"));
            }
            Err(err(
                500,
                "write_failed",
                &format!(
                    "write_failed: {error}; the file could not be put back, and its content from before this attempt is kept at {}",
                    replaced.path().display()
                ),
            ))
        }
    }
}

pub(super) fn handle(r: &Request, paths: &RuntimePaths) -> Result<Response> {
    if r.path == LIST {
        let leftovers = list(paths).map_err(|e| super::io_error(e, "list_failed"))?;
        return Ok(Response::json(200, &json!({"leftovers": leftovers})));
    }
    #[derive(Deserialize)]
    struct Body {
        id: String,
    }
    let body: Body = serde_json::from_slice(&r.body[..r.body.len().min(4096)])
        .map_err(|_| err(400, "bad_request", "id is required"))?;
    if !valid_id(&body.id) {
        return Err(err(400, "bad_request", "invalid id"));
    }
    let gone = || err(404, "leftover_gone", "the copy is no longer there");
    let folder = folder(paths);
    if !folder.is_dir() {
        return Err(gone());
    }
    let dir = Dir::open_or_create_private_components(&folder)
        .map_err(|e| super::io_error(e, "open_failed"))?;
    let leftover = SaveBackup::claim(dir, body.id)
        .ok_or_else(|| err(409, "save_running", "a save is using this copy"))?;
    if leftover.dir.metadata(&copy_name(&leftover.id)).is_err() {
        return Err(gone());
    }
    if r.path == RESTORE {
        put_back(&leftover.dir, &leftover.id, paths)?;
    }
    leftover.discard();
    Ok(Response::json(200, &json!({"ok": true})))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    struct Fixture {
        scope: Scope,
        project: PathBuf,
        backups: PathBuf,
        _temp: tempfile::TempDir,
    }
    fn fixture() -> Fixture {
        let temp = tempfile::tempdir().unwrap();
        let project = temp.path().join("project");
        let runtime = temp.path().join("runtime");
        std::fs::create_dir(&project).unwrap();
        std::fs::create_dir(&runtime).unwrap();
        let paths = RuntimePaths::trial(&runtime, 49123, &temp.path().join("installed")).unwrap();
        let backups = folder(&paths);
        Fixture {
            scope: Scope::new(project.clone(), paths),
            project,
            backups,
            _temp: temp,
        }
    }
    /// What a Hub that stopped in the middle of a save leaves: the file half
    /// written, and the copy and its record on disk.
    fn stopped_mid_save(f: &Fixture, name: &str, earlier: &[u8], half: &[u8]) -> PathBuf {
        let path = f.project.join(name);
        std::fs::write(&path, earlier).unwrap();
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        let backup = SaveBackup::take(&mut file, &path, &f.scope).unwrap();
        assert_eq!(
            leftovers(f),
            Vec::<Value>::new(),
            "a running save is not a leftover"
        );
        file.seek(SeekFrom::Start(0)).unwrap();
        file.write_all(half).unwrap();
        // The process is gone: nothing discards the copy.
        drop(backup);
        path
    }
    fn call(f: &Fixture, route: &str, body: Value) -> Response {
        handle(
            &Request {
                method: if route == LIST { "GET" } else { "POST" }.into(),
                path: route.into(),
                body: serde_json::to_vec(&body).unwrap(),
                ..Default::default()
            },
            &f.scope.paths,
        )
        .unwrap_or_else(|e| e)
    }
    fn leftovers(f: &Fixture) -> Vec<Value> {
        let response = call(f, LIST, json!({}));
        assert_eq!(response.status, 200);
        serde_json::from_slice::<Value>(&response.body).unwrap()["leftovers"]
            .as_array()
            .unwrap()
            .clone()
    }
    fn kept(f: &Fixture) -> usize {
        std::fs::read_dir(&f.backups).map_or(0, |d| d.count())
    }
    fn age(path: &Path, days: u64) {
        let at = SystemTime::now() - Duration::from_secs(days * 24 * 3600);
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(at)
            .unwrap();
    }
    fn save(f: &Fixture, name: &str) {
        let path = f.project.join(name);
        std::fs::write(&path, b"another synthetic file").unwrap();
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        SaveBackup::take(&mut file, &path, &f.scope)
            .unwrap()
            .discard();
    }

    #[test]
    fn preservation_failed_copy_never_publishes_a_record() {
        let f = fixture();
        let path = f.project.join("draft.txt");
        std::fs::write(&path, b"original").unwrap();
        let mut unreadable = File::options().write(true).open(&path).unwrap();
        let backup = SaveBackup {
            dir: Dir::open_or_create_private_components(&f.backups).unwrap(),
            id: "partial".into(),
            file: None,
        };
        assert!(backup.fill(&mut unreadable, &path, &f.scope).is_err());
        assert!(!f.backups.join(copy_name("partial")).exists());
        assert!(!f.backups.join(record_name("partial")).exists());
        assert_eq!(std::fs::read(path).unwrap(), b"original");
    }

    #[test]
    fn preservation_failed_save_only_removes_its_own_copy() {
        for (has_copy, has_record) in [(true, true), (true, false), (false, true)] {
            let f = fixture();
            let path = f.project.join("draft.txt");
            std::fs::write(&path, b"original").unwrap();
            let mut file = File::open(&path).unwrap();
            let dir = Dir::open_or_create_private_components(&f.backups).unwrap();
            let id = "collision";
            let copy = f.backups.join(copy_name(id));
            let record = f.backups.join(record_name(id));
            if has_copy {
                std::fs::write(&copy, b"prior copy").unwrap();
            }
            if has_record {
                std::fs::write(&record, b"prior record").unwrap();
            }
            let backup = SaveBackup::claim(dir, id.into()).unwrap();
            assert!(backup.fill(&mut file, &path, &f.scope).is_err());
            assert!(!active().contains(&f.backups.join(id)));
            assert_eq!(copy.exists(), has_copy);
            assert_eq!(record.exists(), has_record);
            if has_copy {
                assert_eq!(std::fs::read(copy).unwrap(), b"prior copy");
            }
            if has_record {
                assert_eq!(std::fs::read(record).unwrap(), b"prior record");
            }
            assert_eq!(std::fs::read(path).unwrap(), b"original");
        }
    }

    #[test]
    fn preservation_restore_rechecks_the_copy_after_listing() {
        for bytes in [b"".as_slice(), b"old", b"longer than recorded"] {
            let f = fixture();
            let path = stopped_mid_save(&f, "draft.txt", b"old text", b"current!");
            let item = &leftovers(&f)[0];
            let copy = item["backup"].as_str().unwrap();
            std::fs::write(copy, bytes).unwrap();
            let response = call(&f, RESTORE, json!({"id": item["id"]}));
            assert_eq!(std::fs::read(path).unwrap(), b"current!");
            assert_eq!(response.status, 409);
            assert_eq!(std::fs::read(copy).unwrap(), bytes);
            assert_eq!(leftovers(&f)[0]["path"], "");
        }
    }

    #[test]
    fn preservation_empty_copy_requires_an_explicit_zero() {
        let f = fixture();
        let path = stopped_mid_save(&f, "draft.txt", b"", b"current");
        let id = leftovers(&f)[0]["id"].clone();
        let record = f.backups.join(record_name(id.as_str().unwrap()));
        let valid = std::fs::read(&record).unwrap();
        let mut missing: Value = serde_json::from_slice(&valid).unwrap();
        missing.as_object_mut().unwrap().remove("size");
        std::fs::write(&record, missing.to_string()).unwrap();
        assert_eq!(call(&f, RESTORE, json!({"id": id})).status, 409);
        assert_eq!(std::fs::read(&path).unwrap(), b"current");

        std::fs::write(record, valid).unwrap();
        assert_eq!(call(&f, RESTORE, json!({"id": id})).status, 200);
        assert!(std::fs::read(path).unwrap().is_empty());
    }

    #[test]
    fn preservation_restore_respects_both_file_locks() {
        let f = fixture();
        let path = stopped_mid_save(&f, "draft.txt", b"earlier", b"current");
        let item = &leftovers(&f)[0];
        let copy = PathBuf::from(item["backup"].as_str().unwrap());
        for busy in [&path, &copy] {
            let lock = File::open(busy).unwrap();
            lock.lock().unwrap();
            let response = call(&f, RESTORE, json!({"id": item["id"]}));
            drop(lock);
            assert_eq!(response.status, 409);
            assert_eq!(std::fs::read(&path).unwrap(), b"current");
            assert_eq!(std::fs::read(&copy).unwrap(), b"earlier");
        }
    }

    #[test]
    fn preservation_rollback_rejects_a_short_live_copy() {
        let f = fixture();
        let path = f.project.join("draft.txt");
        std::fs::write(&path, b"earlier").unwrap();
        let mut file = File::options().read(true).write(true).open(&path).unwrap();
        let mut backup = SaveBackup::take(&mut file, &path, &f.scope).unwrap();
        for route in [RESTORE, DISCARD] {
            assert_eq!(call(&f, route, json!({"id": backup.id})).status, 409);
        }
        std::fs::write(backup.path(), b"part").unwrap();
        let result = backup.restore(&mut file);
        assert_eq!(std::fs::read(&path).unwrap(), b"earlier");
        assert!(result.is_err());
    }

    #[test]
    fn preservation_restore_rolls_back_a_short_or_failed_read() {
        let f = fixture();
        let path = f.project.join("draft.txt");
        std::fs::write(&path, b"current").unwrap();
        let empty = f.project.join("tail");
        std::fs::write(&empty, b"").unwrap();
        // After a partial write, the next read returns EOF or a read error.
        for tail in [File::open(&empty).unwrap(), File::create(&empty).unwrap()] {
            let source = b"bad".as_slice().chain(tail);
            let file = File::options().read(true).write(true).open(&path).unwrap();
            let error = restore_from(file, &path, &f.scope, source, 8).unwrap_err();
            assert_eq!(
                serde_json::from_slice::<Value>(&error.body).unwrap()["error"],
                "write_failed"
            );
            assert_eq!(std::fs::read(&path).unwrap(), b"current");
            assert_eq!(kept(&f), 0);
        }
    }

    #[test]
    fn audit_n16_a_save_a_stopped_hub_left_half_done_is_listed_with_its_file_and_put_back() {
        let f = fixture();
        let earlier = b"earlier synthetic content, longer than the half that was written";
        let path = stopped_mid_save(&f, "fixture.md", earlier, b"half of the new");
        assert_ne!(std::fs::read(&path).unwrap(), earlier);

        let listed = leftovers(&f);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0]["path"], json!(path));
        assert_eq!(listed[0]["size"], json!(earlier.len()));
        assert!(!listed[0]["saved_at"].as_str().unwrap().is_empty());
        let copy = PathBuf::from(listed[0]["backup"].as_str().unwrap());
        assert_eq!(std::fs::read(&copy).unwrap(), earlier);

        let id = listed[0]["id"].clone();
        assert_eq!(call(&f, RESTORE, json!({"id": id})).status, 200);
        assert_eq!(std::fs::read(&path).unwrap(), earlier);
        assert_eq!(kept(&f), 0);
        assert_eq!(leftovers(&f), Vec::<Value>::new());
        assert_eq!(call(&f, RESTORE, json!({"id": id})).status, 404);
    }

    #[test]
    fn audit_n16_a_copy_is_removed_by_age_only_after_the_user_was_shown_it() {
        let f = fixture();
        stopped_mid_save(&f, "fixture.md", b"earlier synthetic content", b"half");
        for entry in std::fs::read_dir(&f.backups).unwrap() {
            age(&entry.unwrap().path(), 30);
        }
        // Nobody has been shown the copy: a later save leaves it, however old.
        save(&f, "other.md");
        assert_eq!(kept(&f), 2);

        let listed = leftovers(&f);
        assert_eq!(listed.len(), 1);
        let id = listed[0]["id"].as_str().unwrap().to_owned();
        // Shown a moment ago: still kept.
        save(&f, "other.md");
        assert_eq!(kept(&f), 2);

        // Shown eight days ago.
        let record_path = f.backups.join(record_name(&id));
        let mut record: Record =
            serde_json::from_slice(&std::fs::read(&record_path).unwrap()).unwrap();
        assert_ne!(record.notified, 0);
        record.notified = unix_now() - 8 * 24 * 3600;
        std::fs::write(&record_path, serde_json::to_vec(&record).unwrap()).unwrap();
        save(&f, "other.md");
        assert_eq!(kept(&f), 0);
    }

    #[test]
    fn audit_n16_a_copy_can_be_deleted_and_one_without_a_record_is_not_written_anywhere() {
        let f = fixture();
        let path = stopped_mid_save(&f, "fixture.md", b"earlier synthetic content", b"half");
        let id = leftovers(&f)[0]["id"].clone();
        assert_eq!(call(&f, DISCARD, json!({"id": "../outside"})).status, 400);
        assert_eq!(call(&f, DISCARD, json!({"id": "unknown0"})).status, 404);
        assert_eq!(call(&f, DISCARD, json!({"id": id})).status, 200);
        assert_eq!(kept(&f), 0);
        assert_eq!(std::fs::read(&path).unwrap()[..4], *b"half");

        // A copy an earlier version left: no record says which file it was.
        std::fs::write(f.backups.join("0123456789abcdef01234567.bak"), b"old copy").unwrap();
        let listed = leftovers(&f);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0]["path"], "");
        assert_eq!(listed[0]["size"], 8);
        let id = listed[0]["id"].clone();
        let refused = call(&f, RESTORE, json!({"id": id}));
        assert_eq!(refused.status, 409);
        assert_eq!(
            serde_json::from_slice::<Value>(&refused.body).unwrap()["error"],
            "no_record"
        );
        assert_eq!(kept(&f), 2, "the copy and the record of its listing");
        assert_eq!(call(&f, DISCARD, json!({"id": id})).status, 200);
        assert_eq!(kept(&f), 0);
    }
}
