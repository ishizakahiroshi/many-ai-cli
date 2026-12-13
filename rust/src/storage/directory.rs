//! All filesystem mutations below the SQLite directory use a held capability.
use super::*;
pub(super) const DATABASE: &str = "any-ai-cli.db";
pub(super) const WAL: &str = "any-ai-cli.db-wal";
pub(super) const SHM: &str = "any-ai-cli.db-shm";
pub(super) const RESET_MARKER: &str = "any-ai-cli.db.reset-pending";

pub(super) fn open(path: &Path) -> StorageResult<Dir> {
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|_| {
                error(
                    StorageErrorKind::Open,
                    "database working directory is unavailable",
                )
            })?
            .join(path)
    };
    Dir::open_or_create_private_components(&path).map_err(|_| {
        error(
            StorageErrorKind::Open,
            "database directory could not be held privately",
        )
    })
}

/// Keeps the database and SQLite's sidecars the user's own wherever the log
/// folder is, before SQLite opens them. On Unix SQLite gives the sidecars the
/// database's mode, so the database alone is set to 0600; a file of another
/// user fails there. On Windows SQLite creates the sidecars with the folder's
/// inherited ACL, so they are created first with the private ACL and an
/// existing one, like the database, must belong to the user and is given that
/// ACL (U54). SQLite removes the sidecars when its last connection closes, so
/// this runs on every open.
pub(super) fn secure_database_files(directory: &Dir) -> StorageResult<()> {
    let insecure = || {
        error(
            StorageErrorKind::Open,
            "database permissions could not be secured",
        )
    };
    #[cfg(unix)]
    {
        // The database must exist (SQLite creates it later otherwise only when
        // it is new). The sidecars are checked when present: SQLite gives a
        // new one the database's mode, but one that is already there keeps its
        // own mode and owner, so it is held to the same rule (audit C31).
        secure_unix_file(directory, DATABASE, true).map_err(|_| {
            error(
                StorageErrorKind::Open,
                "database file could not be held safely",
            )
        })?;
        for name in [WAL, SHM] {
            secure_unix_file(directory, name, false).map_err(|_| insecure())?;
        }
    }
    #[cfg(windows)]
    for (name, create) in [(DATABASE, false), (WAL, true), (SHM, true)] {
        directory
            .claim_private_file(name, create)
            .map_err(|_| insecure())?;
    }
    #[cfg(not(any(unix, windows)))]
    let _ = (directory, insecure);
    Ok(())
}

/// Opens `name` beneath the held directory without following a symlink, and
/// refuses anything but a regular file owned by this user. Then gives it 0600.
/// The handle is released before SQLite takes its POSIX locks. A missing
/// optional file is fine.
#[cfg(unix)]
fn secure_unix_file(directory: &Dir, name: &str, required: bool) -> std::io::Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let file = match directory.open_file(name, true) {
        Ok(file) => file,
        Err(error) if !required && error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    // SAFETY: geteuid has no preconditions and cannot fail.
    if file.metadata()?.uid() != unsafe { libc::geteuid() } {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "the file belongs to another user",
        ));
    }
    file.set_permissions(std::fs::Permissions::from_mode(0o600))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    #[test]
    fn reset_recovery_uses_held_directory_after_path_replacement() {
        let top = tempfile::tempdir().unwrap();
        let original = top.path().join("original");
        let moved = top.path().join("moved");
        let outside = top.path().join("outside");
        std::fs::create_dir(&original).unwrap();
        std::fs::create_dir(&outside).unwrap();
        let held = open(&original).unwrap();
        for name in [DATABASE, WAL, SHM, RESET_MARKER] {
            held.create_new(name, b"owned synthetic", 0o600).unwrap();
            std::fs::write(outside.join(name), b"outside synthetic").unwrap();
        }
        std::fs::rename(&original, &moved).unwrap();
        symlink(&outside, &original).unwrap();
        schema::apply_pending_reset(&held).unwrap();
        for name in [DATABASE, WAL, SHM, RESET_MARKER] {
            assert!(!moved.join(name).exists());
            assert_eq!(
                std::fs::read(outside.join(name)).unwrap(),
                b"outside synthetic"
            );
        }
        // File creation is also anchored if replacement occurs between holding
        // the directory and the actual openat/create operation.
        held.create_new(DATABASE, b"new owned synthetic", 0o600)
            .unwrap();
        assert_eq!(
            std::fs::read(moved.join(DATABASE)).unwrap(),
            b"new owned synthetic"
        );
        assert_eq!(
            std::fs::read(outside.join(DATABASE)).unwrap(),
            b"outside synthetic"
        );
    }
}

#[cfg(all(test, unix))]
mod permission_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn audit_c31_existing_sidecars_are_repaired_to_private() {
        let root = tempfile::tempdir().unwrap();
        let held = open(root.path()).unwrap();
        for name in [DATABASE, WAL, SHM] {
            let path = root.path().join(name);
            std::fs::write(&path, b"synthetic").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o666)).unwrap();
        }
        secure_database_files(&held).unwrap();
        for name in [DATABASE, WAL, SHM] {
            assert_eq!(mode(&root.path().join(name)), 0o600, "{name}");
        }
    }

    #[test]
    fn audit_c31_missing_sidecars_are_fine_but_a_missing_database_is_not() {
        let root = tempfile::tempdir().unwrap();
        let held = open(root.path()).unwrap();
        std::fs::write(root.path().join(DATABASE), b"synthetic").unwrap();
        secure_database_files(&held).unwrap();
        std::fs::remove_file(root.path().join(DATABASE)).unwrap();
        assert!(secure_database_files(&held).is_err());
    }

    #[test]
    fn audit_c31_a_symlinked_sidecar_is_refused_and_its_target_untouched() {
        let root = tempfile::tempdir().unwrap();
        let outside = root.path().join("outside");
        std::fs::write(&outside, b"synthetic").unwrap();
        std::fs::set_permissions(&outside, std::fs::Permissions::from_mode(0o644)).unwrap();
        let dir = root.path().join("db");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join(DATABASE), b"synthetic").unwrap();
        std::os::unix::fs::symlink(&outside, dir.join(WAL)).unwrap();
        let held = open(&dir).unwrap();
        assert!(secure_database_files(&held).is_err());
        assert_eq!(mode(&outside), 0o644);
    }

    #[test]
    fn audit_c31_production_open_refuses_a_symlinked_database() {
        let root = tempfile::tempdir().unwrap();
        let real = root.path().join("real.db");
        std::fs::write(&real, b"").unwrap();
        let link = root.path().join(DATABASE);
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(schema::open_connection(&link, Duration::from_secs(1), false).is_err());
    }

    #[test]
    fn database_parent_preserves_existing_working_directory_permissions() {
        let root = tempfile::tempdir().unwrap();
        let cwd = root.path().join("synthetic-cwd");
        std::fs::create_dir(&cwd).unwrap();
        std::fs::set_permissions(&cwd, std::fs::Permissions::from_mode(0o751)).unwrap();
        let held = open(&cwd).unwrap();
        assert_eq!(
            held.own_metadata().unwrap().permissions().mode() & 0o777,
            0o751
        );
    }
}
