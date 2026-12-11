//! The folders a version of a CLI keeps inside a subscription profile (a
//! version variant's `profile`, see `VariantProfileDefinition`), and the
//! background service file the Hub writes there before that version's first
//! launch with the profile.
//!
//! Only a session that really runs with a profile of this provider gets them:
//! the session names the profile (`MANY_AI_CLI_SUBSCRIPTION_ID`) and the
//! provider's profile folder variable holds that profile's folder, exactly as
//! the Hub set it (`launch_for`). Anything else (no profile, a profile of
//! another provider inherited from a parent session, a folder variable the
//! person changed) launches as before. The sign-in status check the Hub runs
//! in a profile folder it resolved itself gets the same folders
//! ([`folder_environment`]).
//!
//! Nothing is copied from the person's own folders: the new folders start
//! empty. The only file the Hub writes is the service file, once, when it is
//! missing; an existing one (whoever wrote it) is never touched. Its secret is
//! never logged, returned or put in an error.
use super::{check_path, existing_target, invalid, profile_environment};
use crate::{
    config::{self, Config, Resource, RuntimePaths},
    files::safe_fs::Dir,
    proto::provider::{ProfileServiceDefinition, VariantProfileDefinition},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use std::{
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
};

/// The session's profile id, as `launch_for` sets it.
pub const SUBSCRIPTION_ID_ENV: &str = "MANY_AI_CLI_SUBSCRIPTION_ID";
/// The lock every profile's port choice is made under, in the runtime's `tmp`
/// folder. Never removed: replacing a held lock file would let a second
/// chooser in, and two first launches at once must not pick the same port.
pub const SERVICE_LOCK: &str = "subscription-service.lock";
const SERVICE_READ_CAP: usize = 64 * 1024;

/// `(name, value)` for the provider's environment: each declared variable set
/// to its folder inside the session's profile folder (created privately when
/// missing), after the service file is in place. Empty when the session does
/// not run with a profile of `provider`. An error means the folders or the
/// service file could not be prepared, and the launch must not go on with the
/// person's own settings and service instead.
pub fn variant_environment(
    paths: &RuntimePaths,
    home: &Path,
    cfg: &Config,
    provider: &str,
    environment: &[String],
    profile: &VariantProfileDefinition,
) -> io::Result<Vec<(String, String)>> {
    if profile.dirs.is_empty() {
        return Ok(vec![]);
    }
    let Some(folder) = session_folder(paths, home, cfg, provider, environment) else {
        return Ok(vec![]);
    };
    folder_environment(
        paths,
        &folder,
        profile,
        Some(&ProfileSet {
            home,
            cfg,
            provider,
        }),
    )
}

/// The profiles of a provider, whose service files the port of another one
/// must not repeat.
pub struct ProfileSet<'a> {
    pub home: &'a Path,
    pub cfg: &'a Config,
    pub provider: &'a str,
}

/// [`variant_environment`] for a command the Hub runs itself in a profile
/// folder it resolved (the sign-in status check), so that command reads the
/// profile's own settings and state too. The service file is written as for a
/// launch when `others` is given; without it the folders only.
pub fn folder_environment(
    paths: &RuntimePaths,
    folder: &Path,
    profile: &VariantProfileDefinition,
    others: Option<&ProfileSet<'_>>,
) -> io::Result<Vec<(String, String)>> {
    if profile.dirs.is_empty() {
        return Ok(vec![]);
    }
    check_path(paths, folder)?;
    // Checked again here (a definition is validated when it is loaded), so a
    // name that could leave the profile folder never reaches the disk.
    if !usable(profile) {
        return Err(invalid("the provider declares unusable profile folders"));
    }
    let root = Dir::open_or_create_private(&existing_target(folder))?;
    let mut out = Vec::with_capacity(profile.dirs.len());
    for d in &profile.dirs {
        let dir = root.child_dir(&d.dir, true)?;
        let mut path = folder.join(&d.dir);
        if !d.folder.is_empty() {
            dir.child_dir(&d.folder, true)?;
            path.push(&d.folder);
        }
        out.push((d.env.clone(), path.to_string_lossy().into_owned()));
    }
    if let (Some(service), Some(set)) = (&profile.service, others) {
        let ports = ServicePorts {
            paths,
            set,
            own: folder,
        };
        seed_service(paths, &root, service, &ports)?;
    }
    Ok(out)
}

/// Every folder and file name is one plain name, and the service file sits
/// under a declared folder with a port range and a secret length that work.
fn usable(profile: &VariantProfileDefinition) -> bool {
    use crate::profile::validation::profile_entry_name;
    let dirs = profile.dirs.iter().all(|d| {
        profile_entry_name(&d.dir)
            && (d.folder.is_empty() || profile_entry_name(&d.folder))
            && !d.env.is_empty()
            && !d.env.contains(['=', '\0'])
    });
    let service = profile.service.as_ref().is_none_or(|s| {
        profile.dirs.iter().any(|d| d.dir == s.dir)
            && (s.folder.is_empty() || profile_entry_name(&s.folder))
            && profile_entry_name(&s.file)
            && !s.port_field.is_empty()
            && (1..=65535).contains(&s.port_first)
            && (s.port_first..=65535).contains(&s.port_last)
            && (s.secret_field.is_empty()
                || (s.secret_field != s.port_field && (16..=64).contains(&s.secret_bytes)))
    });
    dirs && service
}

/// The profile folder of the session, when it really runs with a profile of
/// `provider` (see the module comment).
fn session_folder(
    paths: &RuntimePaths,
    home: &Path,
    cfg: &Config,
    provider: &str,
    environment: &[String],
) -> Option<PathBuf> {
    session_profile(paths, home, cfg, provider, environment).map(|(_, folder)| folder)
}

/// The profile and its folder, when the session really runs with a profile of
/// `provider`: it names the profile and the provider's profile folder variable
/// holds that profile's folder, exactly as the Hub set it (see the module
/// comment). `None` for any other session.
pub fn session_profile(
    paths: &RuntimePaths,
    home: &Path,
    cfg: &Config,
    provider: &str,
    environment: &[String],
) -> Option<(config::SubscriptionProfile, PathBuf)> {
    let id = env(environment, SUBSCRIPTION_ID_ENV)?.trim();
    if id.is_empty() {
        return None;
    }
    let (key, folder) = profile_environment(paths, home, cfg, provider, id)?;
    if env(environment, &key).map(Path::new) != Some(folder.as_path()) {
        return None;
    }
    let profile = config::find_subscription(&cfg.subscriptions, provider, id)?;
    Some((profile, folder))
}

/// The last value of `name` (Windows names compare case-insensitively).
fn env<'a>(environment: &'a [String], name: &str) -> Option<&'a str> {
    environment.iter().rev().find_map(|entry| {
        let (key, value) = entry.split_once('=')?;
        let same = if cfg!(windows) {
            key.eq_ignore_ascii_case(name)
        } else {
            key == name
        };
        same.then_some(value)
    })
}

/// Where the other profiles of the provider keep their service files.
struct ServicePorts<'a> {
    paths: &'a RuntimePaths,
    set: &'a ProfileSet<'a>,
    own: &'a Path,
}
impl ServicePorts<'_> {
    /// The ports the other profiles' service files name. A file that is
    /// missing or cannot be read names none.
    fn in_use(&self, service: &ProfileServiceDefinition) -> BTreeSet<i64> {
        self.set
            .cfg
            .subscriptions
            .get(self.set.provider)
            .into_iter()
            .flatten()
            .filter_map(|profile| {
                let folder = config::resolve_subscription_profile_dir(
                    self.paths,
                    self.set.provider,
                    profile,
                    Some(self.set.home),
                )
                .ok()?;
                if folder == self.own {
                    return None;
                }
                check_path(self.paths, &folder).ok()?;
                service_port(&existing_target(&folder), service)
            })
            .collect()
    }
}

/// The port in one profile folder's service file.
fn service_port(folder: &Path, service: &ProfileServiceDefinition) -> Option<i64> {
    let mut dir = Dir::open(folder)
        .ok()?
        .child_dir(&service.dir, false)
        .ok()?;
    if !service.folder.is_empty() {
        dir = dir.child_dir(&service.folder, false).ok()?;
    }
    let bytes = dir.read(&service.file, SERVICE_READ_CAP + 1).ok()?;
    if bytes.len() > SERVICE_READ_CAP {
        return None;
    }
    // Only the port is taken out; the rest of the file (a secret) is dropped.
    let value = serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()?
        .get(&service.port_field)
        .cloned()?;
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|s| s.trim().parse().ok()))
}

/// Something is at `name` already (any kind of entry, or one that cannot be
/// looked at): it is not touched.
fn present(dir: &Dir, name: &str) -> bool {
    !matches!(
        std::fs::symlink_metadata(dir.path().join(name)),
        Err(error) if error.kind() == io::ErrorKind::NotFound
    )
}

fn seed_service(
    paths: &RuntimePaths,
    root: &Dir,
    service: &ProfileServiceDefinition,
    ports: &ServicePorts<'_>,
) -> io::Result<()> {
    let mut dir = root.child_dir(&service.dir, true)?;
    if !service.folder.is_empty() {
        dir = dir.child_dir(&service.folder, true)?;
    }
    if present(&dir, &service.file) {
        return Ok(());
    }
    let lock = Dir::open_or_create_private_components(&paths.resource(Resource::Temporary))?
        .open_lock(SERVICE_LOCK)?;
    lock.lock()?;
    if present(&dir, &service.file) {
        return Ok(());
    }
    let used = ports.in_use(service);
    let port = (service.port_first..=service.port_last)
        .find(|port| !used.contains(port))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::AddrInUse,
                "every background service port this provider declares is used by another subscription profile",
            )
        })?;
    let mut body = serde_json::Map::new();
    body.insert(service.port_field.clone(), port.into());
    if !service.secret_field.is_empty() {
        body.insert(
            service.secret_field.clone(),
            secret(service.secret_bytes)?.into(),
        );
    }
    let bytes = serde_json::to_vec_pretty(&serde_json::Value::Object(body))
        .map_err(|_| invalid("the service file could not be written as JSON"))?;
    match dir.create_new(&service.file, &bytes, 0o600) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        other => other,
    }
}

/// `bytes` random bytes, base64url without padding.
fn secret(bytes: i64) -> io::Result<String> {
    let len = usize::try_from(bytes)
        .ok()
        .filter(|len| (16..=64).contains(len))
        .ok_or_else(|| invalid("the provider declares an unusable service secret length"))?;
    let mut raw = vec![0u8; len];
    getrandom::fill(&mut raw)
        .map_err(|_| io::Error::other("operating-system random source failed"))?;
    Ok(URL_SAFE_NO_PAD.encode(&raw))
}

#[cfg(test)]
mod tests;
