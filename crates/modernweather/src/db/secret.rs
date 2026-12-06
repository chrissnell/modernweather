//! `db _make-secret`: the database admin password for Docker Compose
//! (docs/database-provisioning.md §5.2).
//!
//! The image is `FROM scratch`, so there is no shell to make a password with. The file is
//! read by two users: the database image's `postgres` (the owner) and ModernWeather
//! (through the group). Hence mode 0640 and `--owner`.

use std::io::Write as _;
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::Path;

use anyhow::Context as _;
use mw_store::ident;

use super::say;

const LEN: usize = 32;

pub fn run(file: &Path, owner: Option<(u32, u32)>) -> anyhow::Result<bool> {
    let wrote = make(file)?;
    // Every time, not only when written: a run that stopped between writing and handing
    // the file over is repaired by the next one.
    if let Some((uid, gid)) = owner {
        std::os::unix::fs::chown(file, Some(uid), Some(gid))
            .with_context(|| format!("giving {} to {uid}:{gid}", file.display()))?;
    }
    say(if wrote {
        format!("Wrote a new database password to {}", file.display())
    } else {
        format!("{} already holds a password; left as it is", file.display())
    });
    Ok(true)
}

/// Write a new password if `file` is missing or empty. `true` if one was written.
fn make(file: &Path) -> anyhow::Result<bool> {
    match std::fs::metadata(file) {
        Ok(meta) if meta.len() > 0 => {
            set_mode(file)?;
            return Ok(false);
        }
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e).with_context(|| format!("reading {}", file.display())),
    }
    let password = ident::alphanumeric(LEN)?;
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o640)
        .open(file)
        .with_context(|| format!("creating {}", file.display()))?;
    // No newline: the database image reads the whole file as the password.
    out.write_all(password.as_bytes())
        .and_then(|()| out.sync_all())
        .with_context(|| format!("writing {}", file.display()))?;
    set_mode(file)?;
    Ok(true)
}

/// 0640 whatever the umask was.
fn set_mode(file: &Path) -> anyhow::Result<()> {
    std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o640))
        .with_context(|| format!("setting the mode of {}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn scratch(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("mw-secret-{name}-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path)
            .expect("exists")
            .permissions()
            .mode()
            & 0o777
    }

    #[test]
    fn a_missing_file_gets_a_password_readable_by_owner_and_group() {
        let path = scratch("missing");
        assert!(make(&path).expect("writes"));
        let text = std::fs::read_to_string(&path).expect("reads");
        assert_eq!(text.len(), LEN);
        assert!(text.bytes().all(|b| b.is_ascii_alphanumeric()), "{text}");
        assert_eq!(mode(&path), 0o640);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn an_existing_password_is_kept() {
        let path = scratch("kept");
        std::fs::write(&path, "keep-me").expect("writes");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("chmod");
        assert!(!make(&path).expect("reads"));
        assert_eq!(std::fs::read_to_string(&path).expect("reads"), "keep-me");
        assert_eq!(mode(&path), 0o640, "the mode is repaired");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn an_empty_file_is_filled() {
        let path = scratch("empty");
        std::fs::write(&path, "").expect("writes");
        assert!(make(&path).expect("writes"));
        assert_eq!(std::fs::read_to_string(&path).expect("reads").len(), LEN);
        let _ = std::fs::remove_file(&path);
    }
}
