use super::{Result, WorkspaceReads, err, safe_fs::Dir};
use crate::{
    config::paths::{Resource, RuntimePaths},
    hub::http::Request,
    proto::core::{LiveSessionId, SessionStorage},
};
use std::{
    io,
    path::{Component, Path, PathBuf},
};
#[derive(Clone)]
pub struct Scope {
    pub cwd: PathBuf,
    pub git_root: PathBuf,
    pub paths: RuntimePaths,
    /// ローカル要求だけ true。プロジェクト内のジャンクション / シンボリックリンク越しの保存を許す。
    pub follow_links: bool,
}
pub struct ReadGrant {
    pub path: PathBuf,
    pub read_only: bool,
    pub via_mention: bool,
}
impl Scope {
    pub fn new(cwd: PathBuf, paths: RuntimePaths) -> Self {
        let home = home_of(&paths);
        let git_root = find_git_root_with_home(&cwd, home);
        Self {
            cwd,
            git_root,
            paths,
            follow_links: false,
        }
    }
    pub fn with_follow_links(mut self, follow: bool) -> Self {
        self.follow_links = follow;
        self
    }
    pub fn write_roots(&self) -> Vec<PathBuf> {
        vec![self.cwd.clone(), self.git_root.clone()]
    }
    pub fn read_roots(&self) -> Vec<PathBuf> {
        let mut roots = self.write_roots();
        roots.push(self.paths.resource(Resource::Attachments));
        roots.push(self.paths.resource(Resource::Orchestration));
        roots
    }
    pub fn allowed_write(&self, path: &Path) -> bool {
        under_roots(path, &self.write_roots())
    }
    pub fn root_itself(&self, path: &Path) -> bool {
        self.write_roots()
            .iter()
            .filter(|r| !r.as_os_str().is_empty())
            .any(|r| canonical(path).ok() == canonical(r).ok())
    }
    pub fn write_parent(&self, path: &Path) -> Result<(Dir, String)> {
        if !path.is_absolute() {
            return Err(err(400, "bad_request", "path must be an absolute path"));
        }
        let canonical = canonical(path).map_err(|e| super::io_error(e, "open_failed"))?;
        if !under_roots(&canonical, &self.write_roots()) {
            // プロジェクト内に置いたリンク（例: docs/local）越しの保存は、ローカル要求に限り許す。
            // 元のパスがプロジェクト内で、リンク先が秘密らしいファイルでないときだけ。
            // A link that leads into this program's own folder or a dot folder
            // of the home directory (`.ssh`, `.claude`, `.bashrc`, ...) is
            // never followed: the link may come from a cloned repository.
            let via_link = self.follow_links
                && lexically_under_roots(path, &self.write_roots())
                && !secret_denied(path, &self.paths)
                && !secret_denied(&canonical, &self.paths)
                && !self.link_target_reserved(&canonical);
            if !via_link {
                return Err(err(403, "forbidden", "path is outside allowed roots"));
            }
        }
        if vcs_path(path) || vcs_path(&canonical) {
            return Err(err(
                403,
                "forbidden",
                "cannot modify files in version control directories",
            ));
        }
        let parent = canonical
            .parent()
            .ok_or_else(|| err(400, "bad_request", "path has no parent"))?;
        let name = canonical
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| err(400, "bad_request", "invalid name"))?
            .to_owned();
        Ok((
            Dir::open(parent).map_err(|e| super::io_error(e, "open_failed"))?,
            name,
        ))
    }
    /// Where a link inside the project must not lead a write: anywhere in the
    /// home directory (shell and PowerShell start-up files, Startup folders,
    /// CLI settings and credentials, this program's own folder) unless it is
    /// inside a write root, which the caller has already ruled out. A list of
    /// names to avoid would always miss one. A folder outside the home
    /// directory (another drive, a shared notes folder) is what an owner links
    /// on purpose, and stays reachable.
    fn link_target_reserved(&self, canonical: &Path) -> bool {
        if under_roots(canonical, &[self.paths.root().to_path_buf()]) {
            return true;
        }
        home_of(&self.paths)
            .and_then(canonical_of)
            .is_some_and(|home| canonical.starts_with(&home))
    }
    pub fn write_entry_parent(&self, path: &Path) -> Result<(Dir, String)> {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| err(400, "bad_request", "invalid name"))?
            .to_owned();
        let parent = canonical(
            path.parent()
                .ok_or_else(|| err(400, "bad_request", "path has no parent"))?,
        )
        .map_err(|e| super::io_error(e, "open_failed"))?;
        if !under_roots(&parent, &self.write_roots()) {
            return Err(err(403, "forbidden", "path is outside allowed roots"));
        }
        if vcs_path(&parent) || vcs_path(Path::new(&name)) {
            return Err(err(403, "forbidden", "cannot modify version control paths"));
        }
        Ok((
            Dir::open(&parent).map_err(|e| super::io_error(e, "open_failed"))?,
            name,
        ))
    }
    pub fn read_grant(
        &self,
        r: &Request,
        storage: Option<&dyn SessionStorage>,
        remote: bool,
        workspace: &dyn WorkspaceReads,
    ) -> Result<ReadGrant> {
        let queried = r.query("path");
        if queried.is_empty() {
            return Err(err(400, "bad_request", "path parameter is required"));
        }
        let raw = slash_disk(&queried);
        local_spelling(raw)?;
        let input = Path::new(raw);
        if !input.is_absolute() {
            return Err(err(400, "bad_request", "path must be an absolute path"));
        }
        let path = clean(input);
        let read = canonical(&path).unwrap_or_else(|_| path.clone());
        // Checked before every grant (handoff notes and memo mentions included):
        // these files name how a key is fetched and are never shown.
        if billing_private_path(&path) || billing_private_path(&read) {
            return Err(err(
                403,
                "forbidden",
                "private billing configuration is not exposed",
            ));
        }
        if r.path == "/api/files-content" && workspace.recorded_handoff_note(&path, &read) {
            return Ok(ReadGrant {
                path: read,
                read_only: true,
                via_mention: false,
            });
        }
        if under_roots(&read, &self.read_roots()) {
            return Ok(ReadGrant {
                path: read,
                read_only: false,
                via_mention: false,
            });
        }
        if secret_denied(&path, &self.paths) || secret_denied(&read, &self.paths) {
            return Err(err(
                403,
                "forbidden",
                "forbidden: path is denied as a secret-like file",
            ));
        }
        if !remote {
            return Ok(ReadGrant {
                path: read,
                read_only: true,
                via_mention: false,
            });
        }
        let mentioned = [&path, &read].iter().any(|p| {
            let session = r.query("session").parse::<i64>().ok().filter(|id| *id > 0);
            let chat = match (storage, session) {
                (Some(store), Some(id)) => store
                    .messages_mention_text(LiveSessionId(id), &mention_variants(p, &self.cwd))
                    .unwrap_or(false),
                _ => false,
            };
            chat || workspace.memo_mentions().iter().any(|(project, text)| {
                mention_variants(p, Path::new(project))
                    .iter()
                    .any(|v| text.contains(v))
            })
        });
        if mentioned {
            Ok(ReadGrant {
                path: read,
                read_only: true,
                via_mention: true,
            })
        } else {
            Err(err(
                403,
                "forbidden",
                "forbidden: path is outside allowed roots",
            ))
        }
    }
}
/// Two leading separators name a UNC share or a Win32 device namespace
/// (`\\host\share`, `//host/share`, `\\?\UNC\...`, `\\.\pipe\...`). Even
/// canonicalizing one makes Windows contact that host over SMB and can hand it
/// the user's NTLM credentials, and a page or a previewed Markdown image can
/// send a GET here, so such a path is refused before any file system call
/// (U14). The verbatim spelling of a local disk path (`\\?\C:\...`) is that
/// disk path and stays accepted.
pub fn local_spelling(raw: &str) -> Result<()> {
    let mut chars = raw.chars();
    let network_or_device = matches!(
        (chars.next(), chars.next()),
        (Some('\\' | '/'), Some('\\' | '/'))
    );
    let verbatim_disk = raw.strip_prefix(r"\\?\").is_some_and(|rest| {
        let rest = rest.as_bytes();
        rest.len() >= 3 && rest[0].is_ascii_alphabetic() && rest[1] == b':' && rest[2] == b'\\'
    });
    if network_or_device && !verbatim_disk {
        return Err(err(
            400,
            "bad_request",
            "network share and device paths are not opened",
        ));
    }
    Ok(())
}
/// A Windows disk path printed with a leading slash (`/C:/...`), as AI CLIs
/// emit when they cut the scheme off a `file:///C:/...` URI, names the disk
/// path. Folded before spelling and absoluteness are judged so the name
/// judged is the name the OS opens. Two leading separators still name
/// another machine and stay refused by `local_spelling`.
pub fn slash_disk(raw: &str) -> &str {
    if cfg!(windows) {
        let bytes = raw.as_bytes();
        if bytes.len() >= 4
            && bytes[0] == b'/'
            && bytes[1].is_ascii_alphabetic()
            && bytes[2] == b':'
            && matches!(bytes[3], b'/' | b'\\')
        {
            return &raw[1..];
        }
    }
    raw
}
pub fn clean(path: &Path) -> PathBuf {
    let mut p = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                p.pop();
            }
            _ => p.push(c),
        }
    }
    p
}
/// The home directory this program's state folder lives in (a trial run keeps
/// everything inside its own root).
fn home_of(paths: &RuntimePaths) -> Option<&Path> {
    if paths.is_trial() {
        Some(paths.root())
    } else {
        paths.root().parent()
    }
}
fn canonical_of(path: &Path) -> Option<PathBuf> {
    canonical(path).ok()
}
pub fn canonical(path: &Path) -> io::Result<PathBuf> {
    let path = clean(path);
    match std::fs::canonicalize(&path) {
        Ok(p) => Ok(p),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            // An existing dangling symlink is never treated as a missing plain leaf.
            if std::fs::symlink_metadata(&path).is_ok() {
                return Err(e);
            }
            let parent = path.parent().ok_or_else(|| io::Error::other("no parent"))?;
            let name = path
                .file_name()
                .ok_or_else(|| io::Error::other("no basename"))?;
            Ok(canonical(parent)?.join(name))
        }
        Err(e) => Err(e),
    }
}
/// リンクを解決せず、パスの文字列だけでルートの下にあるかを見る（`docs/local` のようなリンクの入口判定用）。
fn lexically_under_roots(path: &Path, roots: &[PathBuf]) -> bool {
    let p = clean(path);
    roots
        .iter()
        .filter(|r| !r.as_os_str().is_empty())
        .any(|r| p.starts_with(clean(r)))
}
pub fn under_roots(path: &Path, roots: &[PathBuf]) -> bool {
    let Ok(p) = canonical(path) else {
        return false;
    };
    roots
        .iter()
        .filter(|r| !r.as_os_str().is_empty())
        .filter_map(|r| canonical(r).ok())
        .any(|r| p.starts_with(r))
}
pub fn parent_capability(path: &Path) -> io::Result<(Dir, String)> {
    let p = clean(path);
    let parent = p.parent().ok_or_else(|| io::Error::other("no parent"))?;
    let name = p
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| io::Error::other("invalid filename"))?
        .to_owned();
    Ok((Dir::open(parent)?, name))
}
pub fn find_git_root(cwd: &Path) -> PathBuf {
    find_git_root_with_home(cwd, None)
}
pub fn find_git_root_with_home(cwd: &Path, home: Option<&Path>) -> PathBuf {
    let mut p = clean(cwd);
    let ceiling = home.filter(|h| p != *h && p.starts_with(h));
    loop {
        if ceiling == Some(p.as_path()) {
            break;
        }
        if p.join(".git").is_dir() {
            return p;
        }
        if !p.pop() {
            break;
        }
    }
    cwd.to_path_buf()
}
pub fn vcs_path(path: &Path) -> bool {
    fn has(p: &Path) -> bool {
        p.components().any(|c|matches!(c,Component::Normal(n)if matches!(n.to_string_lossy().to_ascii_lowercase().as_str(),".git"|".hg"|".svn")))
    }
    has(path) || canonical(path).is_ok_and(|p| has(&p))
}
/// The headless billing recipes and the session-owned Claude settings that
/// carry a recipe (`apiKeyHelper`). Matched by name wherever they are.
fn billing_private_path(path: &Path) -> bool {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    name == "headless-billing.json"
        || (name.starts_with("aac-claude-settings-") && name.ends_with(".json"))
}
/// The Claude CLI's account and sign-in state file (spelled in two parts only
/// so that this source does not carry a literal home-folder name).
const CLI_STATE_FILE: &str = concat!(".cla", "ude.json");
/// The Claude CLI's folder in the home directory (same spelling reason).
const CLI_DIR: &str = concat!(".cla", "ude");
/// Whether `path`'s folder sits directly in the home directory. A project's own
/// folder of the same name is not the user's settings and stays readable.
fn home_dot_dir(path: &Path, paths: &RuntimePaths) -> bool {
    let (Some(dir), Some(home)) = (path.parent().and_then(Path::parent), home_of(paths)) else {
        return false;
    };
    let key = |p: &Path| clean(p).to_string_lossy().to_lowercase();
    key(dir) == key(home)
}
pub fn secret_denied(path: &Path, paths: &RuntimePaths) -> bool {
    let base = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    // Go filepath.Ext includes a leading dot: .pem and .key are extensions
    // too. Path::extension deliberately treats those names as extensionless.
    let ext = base.rsplit_once('.').map_or("", |(_, extension)| extension);
    let parent = path
        .parent()
        .and_then(|p| p.file_name())
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    billing_private_path(path)
        || matches!(ext, "pem" | "key")
        || matches!(
            base.as_str(),
            "any-ai-cli.db"
                | "any-ai-cli.db-wal"
                | "any-ai-cli.db-shm"
                | "authorized_keys"
                | "known_hosts"
                | ".netrc"
                | "_netrc"
                | ".npmrc"
                | ".pypirc"
                | ".git-credentials"
                | ".htpasswd"
                | "kubeconfig"
                | ".pgpass"
                | ".my.cnf"
                | ".s3cfg"
                | ".boto"
                | ".dockercfg"
                | "secrets.yaml"
                | "secrets.yml"
                | "secrets.json"
                // The Web Push private key, and the sign-in files the AI CLIs
                // keep in their own folders. Those that share a generic name
                // are matched by their folder below or by living under this
                // program's own folder (the folders of each subscription).
                | "push_store.json"
                | "oauth_creds.json"
        )
        || matches!(
            (parent.as_str(), base.as_str()),
            (".codex", "auth.json")
                | (".cursor", "cli-config.json")
                | (".gemini", "oauth_creds.json")
                // OpenCode keeps its (legacy) credentials file in its data
                // folder (`~/.local/share/opencode`); the GitHub CLI its token
                // in `~/.config/gh/hosts.yml`; Codex may hold keys in its config.
                | ("opencode", "auth.json")
                | ("gh", "hosts.yml")
                | (".codex", "config.toml")
        )
        || (matches!(base.as_str(), "settings.json" | "settings.local.json")
            && parent == CLI_DIR
            && home_dot_dir(path, paths))
        || base == CLI_STATE_FILE
        || (matches!(base.as_str(), "auth.json" | "cli-config.json")
            && under_roots(path, &[paths.root().into()]))
        || matches!(
            (parent.as_str(), base.as_str()),
            (".kube", "config") | (".docker", "config.json") | (".aws", "config")
        )
        || path.components().any(|p| {
            p.as_os_str()
                .to_string_lossy()
                .eq_ignore_ascii_case(".gnupg")
        })
        || ["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"]
            .iter()
            .any(|p| base.starts_with(p))
        || base.contains("credentials")
        || base == ".env"
        || base.starts_with(".env.")
        || (base.starts_with("config.yaml") && under_roots(path, &[paths.root().into()]))
}
pub fn relative(path: &Path, base: &Path) -> PathBuf {
    let p = clean(path);
    let b = clean(base);
    let pc: Vec<_> = p.components().collect();
    let bc: Vec<_> = b.components().collect();
    let n = pc.iter().zip(&bc).take_while(|(a, b)| a == b).count();
    if n == 0 {
        return p;
    }
    let mut out = PathBuf::new();
    for _ in n..bc.len() {
        out.push("..");
    }
    for c in &pc[n..] {
        out.push(c);
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    out
}
pub fn mention_variants(path: &Path, cwd: &Path) -> Vec<String> {
    let mut values = vec![path.to_string_lossy().into_owned()];
    if !cwd.as_os_str().is_empty() {
        let r = relative(path, cwd);
        if r != Path::new(".") {
            values.push(r.to_string_lossy().into_owned());
        }
    }
    let originals = values.clone();
    for s in originals {
        let v = if s.contains('\\') {
            s.replace('\\', "/")
        } else {
            s.replace('/', "\\")
        };
        if v != s {
            values.push(v);
        }
    }
    values
}

#[cfg(test)]
mod billing_tests {
    use super::*;
    struct AllMentions;
    impl WorkspaceReads for AllMentions {
        fn memo_mentions(&self) -> Vec<(String, String)> {
            Vec::new()
        }
        fn recorded_handoff_note(&self, _: &Path, _: &Path) -> bool {
            true
        }
    }
    #[test]
    fn billing_files_are_denied_before_workspace_and_handoff_grants() {
        let root = tempfile::tempdir().unwrap();
        let paths = RuntimePaths::production(root.path()).unwrap();
        let scope = Scope::new(root.path().into(), paths.clone());
        for name in [
            "headless-billing.json",
            "aac-claude-settings-usynthetic-s1-p123.json",
        ] {
            let path = root.path().join(name);
            std::fs::write(&path, b"synthetic-private").unwrap();
            assert!(secret_denied(&path, &paths));
            let query = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("path", &path.to_string_lossy())
                .finish();
            let request = Request {
                path: "/api/files-content".into(),
                query,
                ..Default::default()
            };
            for remote in [false, true] {
                assert!(
                    scope
                        .read_grant(&request, None, remote, &AllMentions)
                        .is_err()
                );
            }
        }
    }
}
