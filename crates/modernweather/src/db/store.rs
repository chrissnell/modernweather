//! The weather database's URL in `config.db`, written the way the management API writes it.

use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use mw_store::config_admin::{self, Change};
use mw_store::config_db;
use secrecy::{ExposeSecret as _, SecretString};

/// The saved URL, or `None` when there is no `config.db` or no row. Never creates the file.
pub async fn configured_url(path: &Path) -> anyhow::Result<Option<SecretString>> {
    if !path.exists() {
        return Ok(None);
    }
    let pool = config_db::open(path)
        .await
        .with_context(|| format!("opening {}", path.display()))?;
    let row = config_db::weather_database(&pool).await;
    pool.close().await;
    fix_ownership(path)?;
    Ok(row
        .with_context(|| format!("reading the weather database setting in {}", path.display()))?
        .map(|r| r.url))
}

/// Save `url` as the weather database, creating and migrating `config.db` if needed.
pub async fn save_url(path: &Path, url: &SecretString) -> anyhow::Result<()> {
    // Migrated first, so this works before the daemon has ever started (§4.3 step 6).
    let pool = config_db::open_and_migrate(path)
        .await
        .with_context(|| format!("opening {}", path.display()))?;
    let saved = async {
        let mut tx = pool.begin().await?;
        config_admin::apply(
            &mut tx,
            &Change::PutWeatherDatabase(url.expose_secret().to_string()),
        )
        .await?;
        tx.commit().await?;
        anyhow::Ok(())
    }
    .await;
    pool.close().await;
    fix_ownership(path)?;
    saved.with_context(|| format!("saving the weather database in {}", path.display()))
}

/// Run as root, give `config.db` and its WAL/SHM files to the directory's owner with mode
/// 0640, as the packages' `postinst` does; otherwise the daemon could not open a file root
/// just created.
fn fix_ownership(path: &Path) -> anyhow::Result<()> {
    if effective_uid() != Some(0) {
        return Ok(());
    }
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let owner = std::fs::metadata(dir).with_context(|| format!("reading {}", dir.display()))?;
    for suffix in ["", "-wal", "-shm"] {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        let file = PathBuf::from(name);
        if file.exists() {
            std::os::unix::fs::chown(&file, Some(owner.uid()), Some(owner.gid()))
                .with_context(|| format!("giving {} to the directory's owner", file.display()))?;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640))
                .with_context(|| format!("setting the mode of {}", file.display()))?;
        }
    }
    Ok(())
}

/// This process's effective user id, from `/proc` (Linux); `None` elsewhere. Read from the
/// file rather than `geteuid(2)`, which would need `libc` or `unsafe`.
pub fn effective_uid() -> Option<u32> {
    euid_from_status(&std::fs::read_to_string("/proc/self/status").ok()?)
}

fn euid_from_status(status: &str) -> Option<u32> {
    status
        .lines()
        .find_map(|l| l.strip_prefix("Uid:"))?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mw-db-store-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a temporary directory");
        dir
    }

    #[tokio::test]
    async fn a_saved_url_reads_back_and_a_second_save_replaces_it() {
        let dir = scratch_dir("save");
        let path = dir.join("config.db");
        let first = SecretString::from("postgres://mw:a@db:5432/modernweather".to_string());
        let second = SecretString::from("postgres://mw:b@db:5432/modernweather".to_string());

        save_url(&path, &first)
            .await
            .expect("saves into a new config.db");
        save_url(&path, &second).await.expect("saves again");

        let read = configured_url(&path).await.expect("reads").expect("a row");
        assert_eq!(read.expose_secret(), second.expose_secret());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_missing_config_has_no_url_and_is_not_created() {
        let dir = scratch_dir("missing");
        let path = dir.join("config.db");
        assert!(configured_url(&path).await.expect("reads").is_none());
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_effective_uid_is_the_second_uid_field() {
        let status = "Name:\tmodernweather\nUid:\t1000\t0\t0\t0\nGid:\t1000\t1000\t1000\t1000\n";
        assert_eq!(euid_from_status(status), Some(0));
        assert_eq!(euid_from_status("Name:\tx\n"), None);
    }
}
