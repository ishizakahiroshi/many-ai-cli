use super::*;
use std::{
    cell::Cell,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

/// A trial runtime and one synthetic profile folder inside it.
fn fixture() -> (tempfile::TempDir, tempfile::TempDir, RuntimePaths, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let installed = tempfile::tempdir().unwrap();
    let paths = RuntimePaths::trial(root.path(), 49451, installed.path()).unwrap();
    let folder = paths
        .resource(Resource::Subscriptions)
        .join("synthetic-tool")
        .join("p1");
    std::fs::create_dir_all(&folder).unwrap();
    (root, installed, paths, folder)
}

#[test]
fn a_restart_is_needed_only_when_the_setting_changed_or_is_new_and_withholds() {
    assert!(!restart_needed(Note::Missing, false));
    assert!(restart_needed(Note::Missing, true));
    assert!(!restart_needed(Note::Recorded(true), true));
    assert!(!restart_needed(Note::Recorded(false), false));
    assert!(restart_needed(Note::Recorded(true), false));
    assert!(restart_needed(Note::Recorded(false), true));
    assert!(restart_needed(Note::Unreadable, true));
    assert!(restart_needed(Note::Unreadable, false));
}

/// The restart runs when the setting is switched (and on the first launch
/// that withholds), never on a launch whose setting is unchanged, and a
/// profile that never withheld gets no note and no restart.
#[tokio::test]
async fn the_restart_runs_only_when_the_setting_changed() {
    let (_root, _installed, paths, folder) = fixture();
    let runs = AtomicUsize::new(0);
    let launch = |withhold: bool| {
        let runs = &runs;
        let paths = &paths;
        let folder = &folder;
        async move {
            settle(paths, folder, withhold, || async {
                runs.fetch_add(1, Ordering::SeqCst);
                Ok(())
            })
            .await
            .unwrap()
        }
    };
    let note = folder.join(NOTE_FILE);

    // A profile left as it was (passes them): nothing runs, nothing is written.
    assert!(!launch(false).await);
    assert!(!launch(false).await);
    assert_eq!(runs.load(Ordering::SeqCst), 0);
    assert!(!note.exists());

    // Switched to withhold: one restart, then none while it stays so.
    assert!(launch(true).await);
    assert_eq!(read_note(&folder), Note::Recorded(true));
    assert!(!launch(true).await);
    assert!(!launch(true).await);
    assert_eq!(runs.load(Ordering::SeqCst), 1);

    // Switched back: one restart, and the note says so.
    assert!(launch(false).await);
    assert_eq!(read_note(&folder), Note::Recorded(false));
    assert!(!launch(false).await);
    assert_eq!(runs.load(Ordering::SeqCst), 2);

    // A note that cannot be read counts as a change.
    std::fs::write(&note, b"synthetic-not-json").unwrap();
    assert_eq!(read_note(&folder), Note::Unreadable);
    assert!(launch(false).await);
    assert_eq!(read_note(&folder), Note::Recorded(false));
    assert_eq!(runs.load(Ordering::SeqCst), 3);
}

/// A restart that fails stops the launch and leaves the note as it was, so the
/// next launch tries again.
#[tokio::test]
async fn a_failed_restart_stops_the_launch_and_keeps_the_old_note() {
    let (_root, _installed, paths, folder) = fixture();
    settle(&paths, &folder, true, || async { Ok(()) })
        .await
        .unwrap();
    let tried = Cell::new(0);
    let error = settle(&paths, &folder, false, || async {
        tried.set(tried.get() + 1);
        Err(io::Error::other("synthetic restart failure"))
    })
    .await
    .unwrap_err();
    assert_eq!(error.to_string(), "synthetic restart failure");
    assert_eq!(tried.get(), 1);
    assert_eq!(read_note(&folder), Note::Recorded(true));
    // The next launch with the same setting tries again.
    assert!(
        settle(&paths, &folder, false, || async { Ok(()) })
            .await
            .unwrap()
    );
    assert_eq!(read_note(&folder), Note::Recorded(false));
}

/// A first launch of a profile whose folder does not exist yet, set to
/// withhold: the restart runs (it does nothing when nothing is running) and
/// the folder gets the note.
#[tokio::test]
async fn a_new_profile_that_withholds_restarts_once_and_gets_its_note() {
    let (_root, _installed, paths, folder) = fixture();
    let fresh = folder.with_file_name("p2");
    assert_eq!(read_note(&fresh), Note::Missing);
    let ran = Cell::new(false);
    assert!(
        settle(&paths, &fresh, true, || async {
            ran.set(true);
            Ok(())
        })
        .await
        .unwrap()
    );
    assert!(ran.get());
    assert_eq!(read_note(&fresh), Note::Recorded(true));
}

/// Nothing outside the trial root is touched.
#[tokio::test]
async fn a_folder_outside_the_trial_root_is_refused() {
    let (_root, _installed, paths, _folder) = fixture();
    let outside = tempfile::tempdir().unwrap();
    let ran = Cell::new(false);
    assert!(
        settle(&paths, outside.path(), true, || async {
            ran.set(true);
            Ok(())
        })
        .await
        .is_err()
    );
    assert!(!ran.get());
    assert!(!outside.path().join(NOTE_FILE).exists());
}
