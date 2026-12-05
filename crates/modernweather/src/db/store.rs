//! The weather database's URL in `config.db`, written the way the management API writes it.
//!
//! The packages' `config.db` lives in a directory the `modernweather` account owns. Root must
//! not open files there: that account could plant a symlink (`config.db-wal -> /etc/shadow`)
//! and have root write through it. So when this runs as root and the directory belongs to
//! someone else, the work is done by this binary re-run as the directory's owner
//! (`db _config-read`/`_config-save`), which also leaves the files owned by that account.

use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use anyhow::Context as _;
use mw_store::config_admin::{self, Change};
use mw_store::config_db;
use secrecy::{ExposeSecret as _, SecretString};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};

use super::say;

/// The saved URL, or `None` when there is no `config.db` or no row. Never creates the file.
pub async fn configured_url(path: &Path) -> anyhow::Result<Option<SecretString>> {
    match owner_to_run_as(path)? {
        Some(owner) => match as_owner(owner, "_config-read", path, None).await? {
            Reply::Url(url) => Ok(url.map(SecretString::from)),
            Reply::Saved => anyhow::bail!("the configuration process answered out of turn"),
        },
        None => read_url(path).await,
    }
}

/// Save `url` as the weather database, creating and migrating `config.db` if needed.
pub async fn save_url(path: &Path, url: &SecretString) -> anyhow::Result<()> {
    match owner_to_run_as(path)? {
        Some(owner) => match as_owner(owner, "_config-save", path, Some(url)).await? {
            Reply::Saved => Ok(()),
            Reply::Url(_) => anyhow::bail!("the configuration process answered out of turn"),
        },
        None => write_url(path, url).await,
    }
}

/// Child of [`configured_url`]: running as the directory's owner.
pub async fn read_child(path: &Path) -> anyhow::Result<bool> {
    let url = read_url(path).await?;
    send(&Reply::Url(url.map(|u| u.expose_secret().to_string())));
    Ok(true)
}

/// Child of [`save_url`]: running as the directory's owner, the URL on stdin.
pub async fn save_child(path: &Path) -> anyhow::Result<bool> {
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .context("reading the URL from the parent")?;
    let url = SecretString::from(line.trim_end_matches(['\r', '\n']).to_string());
    write_url(path, &url).await?;
    send(&Reply::Saved);
    Ok(true)
}

async fn read_url(path: &Path) -> anyhow::Result<Option<SecretString>> {
    if !path.exists() {
        return Ok(None);
    }
    let pool = config_db::open(path)
        .await
        .with_context(|| format!("opening {}", path.display()))?;
    let row = config_db::weather_database(&pool).await;
    pool.close().await;
    Ok(row
        .with_context(|| format!("reading the weather database setting in {}", path.display()))?
        .map(|r| r.url))
}

async fn write_url(path: &Path, url: &SecretString) -> anyhow::Result<()> {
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
    saved.with_context(|| format!("saving the weather database in {}", path.display()))?;
    // The file holds a password; 0640 as the packages' `postinst` sets it, whatever the umask.
    for file in with_sidecars(path) {
        if file.exists() {
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640))
                .with_context(|| format!("setting the mode of {}", file.display()))?;
        }
    }
    Ok(())
}

fn with_sidecars(path: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    ["", "-wal", "-shm"].into_iter().map(move |suffix| {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    })
}

/// The directory's owner, when this runs as root and the directory is not root's: then the
/// work is done as that owner. `None`: do it in this process.
fn owner_to_run_as(path: &Path) -> anyhow::Result<Option<(u32, u32)>> {
    if effective_uid() != Some(0) {
        return Ok(None);
    }
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let meta = std::fs::metadata(dir).with_context(|| format!("reading {}", dir.display()))?;
    Ok((meta.uid() != 0).then_some((meta.uid(), meta.gid())))
}

/// One line from a `_config-*` child.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Reply {
    Url(Option<String>),
    Saved,
}

fn send(reply: &Reply) {
    if let Ok(json) = serde_json::to_string(reply) {
        mw_obs::console_banner(&[json]);
    }
}

/// Re-run this binary as `uid:gid` with `setpriv` (util-linux), the URL (if any) on stdin and
/// the answer as a JSON line on stderr; anything else the child prints is shown as it is.
async fn as_owner(
    (uid, gid): (u32, u32),
    sub: &str,
    path: &Path,
    url: Option<&SecretString>,
) -> anyhow::Result<Reply> {
    let exe = std::env::current_exe().context("finding this program's own path")?;
    let mut child = tokio::process::Command::new("setpriv")
        .arg(format!("--reuid={uid}"))
        .arg(format!("--regid={gid}"))
        .args(["--clear-groups", "--"])
        .arg(&exe)
        .args(["db", sub, "--config"])
        .arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("`setpriv` could not be started to open the configuration as its owner")?;

    let mut stdin = child.stdin.take().context("the child's stdin")?;
    if let Some(url) = url {
        stdin
            .write_all(format!("{}\n", url.expose_secret()).as_bytes())
            .await
            .context("handing the URL to the configuration process")?;
    }
    drop(stdin);

    let stderr = child.stderr.take().context("the child's stderr")?;
    let mut lines = BufReader::new(stderr).lines();
    let mut reply = None;
    while let Some(line) = lines.next_line().await? {
        match serde_json::from_str::<Reply>(&line) {
            Ok(r) => reply = Some(r),
            Err(_) => say(line),
        }
    }
    let status = child.wait().await?;
    anyhow::ensure!(
        status.success(),
        "{} could not be opened as the owner of its directory (uid {uid})",
        path.display()
    );
    reply.context("the configuration process gave no answer")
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
        let mode = std::fs::metadata(&path).expect("exists").mode() & 0o777;
        assert_eq!(mode, 0o640, "the saved file holds a password");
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

    #[test]
    fn a_reply_round_trips_and_other_text_is_not_a_reply() {
        for reply in [
            Reply::Url(Some("postgres://a:b@h/d".into())),
            Reply::Url(None),
            Reply::Saved,
        ] {
            let json = serde_json::to_string(&reply).expect("serialises");
            assert_eq!(serde_json::from_str::<Reply>(&json).expect("parses"), reply);
        }
        assert!(serde_json::from_str::<Reply>("setpriv: failed").is_err());
    }
}
