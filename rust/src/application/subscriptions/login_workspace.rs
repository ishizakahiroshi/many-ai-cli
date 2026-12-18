//! The working folder of the sign-in of an AI CLI the person added. Such a
//! CLI starts as is for its sign-in (its definition's `login.args`, or none at
//! all, so it opens its own interactive session), so whatever it does in its
//! working folder must stay away from the Hub's own files: it gets a fresh,
//! empty folder in the system's temporary folder, outside the Hub's folder,
//! and the folder goes when the sign-in ends.
use crate::proto::core::LiveSessionId;
use std::{
    io,
    path::{Path, PathBuf},
    sync::Mutex,
};

/// A fresh, empty folder that is removed with everything in it when dropped.
pub(super) struct LoginWorkspace {
    path: PathBuf,
}
impl LoginWorkspace {
    /// Creates a new folder (owner-only on Unix) with a random name in the
    /// system's temporary folder. An existing name is never reused, and a
    /// temporary folder inside `hub_root` (the Hub's own folder) is refused.
    pub(super) fn create(hub_root: &Path) -> io::Result<Self> {
        Self::create_in(&std::env::temp_dir(), hub_root)
    }
    fn create_in(base: &Path, hub_root: &Path) -> io::Result<Self> {
        if !base.is_absolute() || base.starts_with(hub_root) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the temporary folder is not an absolute folder outside the Hub's own",
            ));
        }
        for _ in 0..8 {
            let token = crate::process::random_token()?;
            let path = base.join(format!("many-ai-cli-login-{}", &token[..16]));
            #[cfg(unix)]
            let builder = {
                use std::os::unix::fs::DirBuilderExt;
                let mut builder = std::fs::DirBuilder::new();
                builder.mode(0o700);
                builder
            };
            #[cfg(not(unix))]
            let builder = std::fs::DirBuilder::new();
            match builder.create(&path) {
                Ok(()) => return Ok(Self { path }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "no fresh name for the sign-in folder",
        ))
    }
    pub(super) fn path(&self) -> &Path {
        &self.path
    }
}
impl Drop for LoginWorkspace {
    fn drop(&mut self) {
        // A file a process still holds open (Windows) keeps the folder; it is
        // in the system's temporary folder, not the Hub's.
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// The folders of the sign-ins that registered, kept until their session ends.
/// Held by session, not by wrapper connection: a wrapper that reconnects keeps
/// running the CLI in the same folder.
#[derive(Default)]
pub(super) struct LoginWorkspaces(Mutex<Vec<(LiveSessionId, LoginWorkspace)>>);
impl LoginWorkspaces {
    pub(super) fn keep(&self, session: LiveSessionId, workspace: LoginWorkspace) {
        self.0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push((session, workspace));
    }
    /// Removes the folder of the sign-in session `session`.
    pub(super) fn release(&self, session: LiveSessionId) {
        self.retain(|kept| kept != session);
    }
    /// Removes the folders of sessions that `live` no longer knows (an end
    /// that was not seen).
    pub(super) fn prune(&self, live: impl Fn(LiveSessionId) -> bool) {
        self.retain(live);
    }
    fn retain(&self, keep: impl Fn(LiveSessionId) -> bool) {
        let gone: Vec<LoginWorkspace> = {
            let mut kept = self.0.lock().unwrap_or_else(|error| error.into_inner());
            let (stay, gone): (Vec<_>, Vec<_>) = std::mem::take(&mut *kept)
                .into_iter()
                .partition(|(session, _)| keep(*session));
            *kept = stay;
            gone.into_iter().map(|(_, workspace)| workspace).collect()
        };
        // Removed outside the lock.
        drop(gone);
    }
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.0.lock().unwrap().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_in_folder_is_fresh_outside_the_hub_and_goes_with_its_session() {
        let hub = tempfile::tempdir().unwrap();
        let first = LoginWorkspace::create(hub.path()).unwrap();
        let second = LoginWorkspace::create(hub.path()).unwrap();
        for workspace in [&first, &second] {
            assert!(workspace.path().is_absolute());
            assert!(!workspace.path().starts_with(hub.path()));
            assert_eq!(std::fs::read_dir(workspace.path()).unwrap().count(), 0);
        }
        assert_ne!(first.path(), second.path());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(first.path())
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        // What the CLI left there goes with the folder.
        std::fs::write(first.path().join("synthetic-note.txt"), "left by the CLI").unwrap();
        let (one, two) = (first.path().to_path_buf(), second.path().to_path_buf());
        let kept = LoginWorkspaces::default();
        kept.keep(LiveSessionId(1), first);
        kept.keep(LiveSessionId(2), second);
        kept.release(LiveSessionId(1));
        assert!(!one.exists());
        assert!(two.is_dir());
        // A session the Hub no longer knows (its end was not seen).
        kept.prune(|session| session != LiveSessionId(2));
        assert!(!two.exists());
        assert_eq!(kept.len(), 0);
        // A temporary folder inside the Hub's own is refused.
        let inside = hub.path().join("tmp");
        std::fs::create_dir(&inside).unwrap();
        assert!(LoginWorkspace::create_in(&inside, hub.path()).is_err());
        assert!(LoginWorkspace::create_in(Path::new("relative"), hub.path()).is_err());
    }
}
