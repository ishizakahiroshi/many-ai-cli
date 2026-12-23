//! Compare the Chrome registration with a profile. Never execute the host or
//! return a registration path to the dashboard.
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const HOST: &str = "com.anthropic.claude_code_browser_extension";

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Registration {
    Matches,
    Different,
    Missing,
    Unknown,
}

#[cfg(windows)]
fn manifest(_: &Path) -> std::io::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    let key: Vec<u16> = format!(r"Software\Google\Chrome\NativeMessagingHosts\{HOST}")
        .encode_utf16()
        .chain([0])
        .collect();
    let mut buf = vec![0u16; 32768];
    let mut size = (buf.len() * 2) as u32;
    // SAFETY: both buffers outlive the call and size describes buf in bytes.
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            std::ptr::null(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if rc != 0 {
        return Err(std::io::Error::from_raw_os_error(rc as i32));
    }
    let len = (size as usize / 2).saturating_sub(1);
    Ok(std::ffi::OsString::from_wide(&buf[..len]).into())
}

#[cfg(not(windows))]
fn manifest(home: &Path) -> std::io::Result<PathBuf> {
    let root = if cfg!(target_os = "macos") {
        home.join("Library/Application Support/Google/Chrome")
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(".config"))
            .join("google-chrome")
    };
    Ok(root
        .join("NativeMessagingHosts")
        .join(format!("{HOST}.json")))
}

pub(crate) fn inspect(home: &Path, profile: &Path) -> Registration {
    compare(manifest(home), profile)
}

fn compare(registration: std::io::Result<PathBuf>, profile: &Path) -> Registration {
    use Registration::*;
    match registration.and_then(|path| read_host(&path)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Missing,
        Err(_) => Unknown,
        Ok(host) => {
            let Some(dir) = host.parent().filter(|p| p.ends_with("chrome")) else {
                return Unknown;
            };
            let Some(root) = dir.parent() else {
                return Unknown;
            };
            match (root.canonicalize(), profile.canonicalize()) {
                (Ok(a), Ok(b)) if a == b => Matches,
                (Ok(_), Ok(_)) => Different,
                _ => Unknown,
            }
        }
    }
}

fn read_host(path: &Path) -> std::io::Result<PathBuf> {
    use std::io::ErrorKind::InvalidData;
    #[derive(serde::Deserialize)]
    struct Manifest {
        name: String,
        path: PathBuf,
    }
    if !path.is_absolute() || !fs::metadata(path)?.is_file() {
        return Err(InvalidData.into());
    }
    let mut data = Vec::new();
    fs::File::open(path)?.take(65537).read_to_end(&mut data)?;
    if data.len() > 65536 {
        return Err(InvalidData.into());
    }
    let manifest: Manifest = serde_json::from_slice(&data)?;
    if manifest.name != HOST || !manifest.path.is_absolute() {
        return Err(InvalidData.into());
    }
    if !fs::metadata(&manifest.path)?.is_file() {
        return Err(InvalidData.into());
    }
    Ok(manifest.path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_registration_without_running_or_rewriting_host() {
        let temp = tempfile::tempdir().unwrap();
        let profile = temp.path().join("profile");
        let host = profile.join("chrome").join("host");
        fs::create_dir_all(host.parent().unwrap()).unwrap();
        let file = temp.path().join("manifest.json");
        let check = |dir: &Path| compare(Ok(file.clone()), dir);
        assert!(matches!(check(&profile), Registration::Missing));
        fs::write(&file, b"invalid").unwrap();
        assert!(matches!(check(&profile), Registration::Unknown));
        let data = serde_json::json!({"name":HOST,"path":host}).to_string();
        fs::write(&file, &data).unwrap();
        assert!(matches!(check(&profile), Registration::Missing));
        fs::write(&host, b"fixture").unwrap();
        assert!(matches!(check(&profile), Registration::Matches));
        assert!(matches!(check(temp.path()), Registration::Different));
        assert_eq!(fs::read_to_string(&file).unwrap(), data);
        assert_eq!(fs::read(&host).unwrap(), b"fixture");
    }
}
