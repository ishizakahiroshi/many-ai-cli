//! The Hub's own note, inside a subscription profile folder, of whether the
//! Hub last launched that profile withholding the person's own skills and
//! global instructions, and the restart that brings what the CLI keeps running
//! (a background service) in line with the profile's setting.
//!
//! A CLI that keeps a background service runs it with the values it was
//! started with; a session that attaches to it later gets the service's
//! values, not its own. So before a launch whose CLI version declares a
//! restart (`version_variants[].withhold.restart_args`), the setting is
//! compared with the note: when they differ, or there is no note and the
//! profile now withholds, the restart runs with the profile's folders, and
//! only after it succeeded is the note written. A profile that never withheld
//! and has no note is not touched (no file, no command). An unreadable note
//! counts as different. The comparison, the restart and the note are done
//! under the lock the profiles' service ports are chosen under, so two
//! launches at once never stop a service the other one just started.
use super::{check_path, existing_target, variant::SERVICE_LOCK};
use crate::{
    config::{Resource, RuntimePaths},
    files::safe_fs::Dir,
};
use std::{future::Future, io, path::Path};

/// The note, in the profile folder. Only the Hub reads or writes it.
pub const NOTE_FILE: &str = ".many-ai-cli-withhold.json";
const NOTE_CAP: usize = 4 * 1024;

/// What the note says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    /// No note: the Hub never launched this profile withholding.
    Missing,
    /// A note that cannot be read or understood.
    Unreadable,
    /// The setting the Hub last launched the profile with.
    Recorded(bool),
}

#[derive(serde::Serialize, serde::Deserialize)]
struct NoteFile {
    withhold_user_context: bool,
}

/// The note in the profile folder `folder`.
pub fn read_note(folder: &Path) -> Note {
    let dir = match Dir::open(&existing_target(folder)) {
        Ok(dir) => dir,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Note::Missing,
        Err(_) => return Note::Unreadable,
    };
    match dir.read(NOTE_FILE, NOTE_CAP + 1) {
        Ok(bytes) if bytes.len() <= NOTE_CAP => serde_json::from_slice::<NoteFile>(&bytes)
            .map(|note| Note::Recorded(note.withhold_user_context))
            .unwrap_or(Note::Unreadable),
        Ok(_) => Note::Unreadable,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Note::Missing,
        Err(_) => Note::Unreadable,
    }
}

/// Whether the restart must run before a launch that withholds (`withhold`)
/// or not.
pub fn restart_needed(note: Note, withhold: bool) -> bool {
    match note {
        Note::Recorded(previous) => previous != withhold,
        Note::Missing => withhold,
        Note::Unreadable => true,
    }
}

fn write_note(folder: &Path, withhold: bool) -> io::Result<()> {
    let bytes = serde_json::to_vec(&NoteFile {
        withhold_user_context: withhold,
    })
    .map_err(|_| io::Error::other("the withhold note could not be written as JSON"))?;
    Dir::open_or_create_private(&existing_target(folder))?.replace(NOTE_FILE, &bytes, 0o600)
}

/// Brings the profile folder `folder` in line with `withhold` before a launch
/// (see the module comment): runs `restart` when [`restart_needed`], then
/// records the setting. Returns whether `restart` ran. An error (the restart
/// failed, or the note could not be written) means the launch must not go on.
pub async fn settle<F, Fut>(
    paths: &RuntimePaths,
    folder: &Path,
    withhold: bool,
    restart: F,
) -> io::Result<bool>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = io::Result<()>>,
{
    check_path(paths, folder)?;
    let lock = Dir::open_or_create_private_components(&paths.resource(Resource::Temporary))?
        .open_lock(SERVICE_LOCK)?;
    lock.lock()?;
    let note = read_note(folder);
    let needed = restart_needed(note, withhold);
    if needed {
        restart().await?;
    }
    if note != Note::Recorded(withhold) && (withhold || note != Note::Missing) {
        write_note(folder, withhold)?;
    }
    drop(lock);
    Ok(needed)
}

#[cfg(test)]
mod tests;
