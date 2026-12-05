//! `db init` (docs/database-provisioning.md §4.3).

use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use mw_store::provision::{self, Report, Target};
use mw_store::{ident, version};
use secrecy::{ExposeSecret as _, SecretString};
use sqlx::postgres::PgConnectOptions;
use sqlx::{ConnectOptions as _, Connection as _};

use super::{check, local, say, show, store};
use crate::args::DbInit;

pub async fn run(cmd: &DbInit) -> anyhow::Result<bool> {
    if cmd.if_unconfigured && store::configured_url(&cmd.config).await?.is_some() {
        say(format!(
            "{} already has a weather database; nothing to do.",
            cmd.config.display()
        ));
        return Ok(true);
    }
    let password = SecretString::from(ident::alphanumeric(provision::PASSWORD_LEN)?);
    let target = Target::new(&cmd.database, &cmd.user, password)?;
    let mut report = |r: &Report| show(r);

    // Steps 1–4, and where the daemon will connect.
    let (prepared, host, port) = match &cmd.admin_url {
        Some(url) => {
            let admin = admin_options(url, cmd.admin_password_file.as_deref())?;
            wait_for(&admin, cmd.wait).await;
            let host = cmd
                .host
                .clone()
                .unwrap_or_else(|| admin.get_host().to_string());
            let port = cmd.port.unwrap_or(admin.get_port());
            match provision::prepare(&admin, &target, &mut report).await {
                Ok(prepared) => (prepared, host, port),
                Err(_) => return Ok(false),
            }
        }
        None => {
            anyhow::ensure!(
                store::effective_uid() == Some(0),
                "run this with sudo on the database machine, or give --admin-url"
            );
            match local::provision(&target, &mut report).await? {
                Some(prepared) => (
                    prepared,
                    cmd.host.clone().unwrap_or_else(|| "127.0.0.1".to_string()),
                    cmd.port.unwrap_or(5432),
                ),
                None => return Ok(false),
            }
        }
    };

    // Step 5.
    let url = provision::app_url(&target, &host, port, &cmd.sslmode);
    if provision::test_login(&url, &target, &host, &prepared, &mut report)
        .await
        .is_err()
    {
        return Ok(false);
    }

    // Steps 6–8.
    store::save_url(&cmd.config, &url).await?;
    say(format!(
        "✅ Saved in {}: ModernWeather will connect to {}",
        cmd.config.display(),
        version::redact(url.expose_secret())
    ));
    if cmd.restart {
        restart();
    }
    say("");
    check::show(&url).await
}

/// The admin connection. The password comes from the file, else `PGPASSWORD`, else the URL;
/// the documentation shows only the first two, so it never appears in a process listing.
fn admin_options(url: &str, password_file: Option<&Path>) -> anyhow::Result<PgConnectOptions> {
    const EXAMPLE: &str =
        "--admin-url is not a PostgreSQL URL, such as postgres://postgres@db.lan/postgres";
    // sqlx reads any scheme as PostgreSQL, so `mysql://…` would otherwise be accepted.
    anyhow::ensure!(
        url.starts_with("postgres://") || url.starts_with("postgresql://"),
        EXAMPLE
    );
    let options: PgConnectOptions = url.parse().context(EXAMPLE)?;
    let password = match password_file {
        Some(path) => Some(first_line(path)?),
        None => std::env::var("PGPASSWORD").ok().filter(|p| !p.is_empty()),
    };
    Ok(match password {
        Some(p) => options.password(&p),
        None => options,
    })
}

fn first_line(path: &Path) -> anyhow::Result<String> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let line = text.lines().next().unwrap_or("").to_string();
    anyhow::ensure!(!line.is_empty(), "{} is empty", path.display());
    Ok(line)
}

/// `--wait`: retry until the server answers or time runs out. A server that answers with an
/// error (a wrong password, say) has answered, so waiting stops and step 1 reports it.
async fn wait_for(admin: &PgConnectOptions, wait: Duration) {
    if wait.is_zero() {
        return;
    }
    let deadline = Instant::now() + wait;
    let mut said = false;
    loop {
        match tokio::time::timeout(Duration::from_secs(10), admin.connect()).await {
            Ok(Ok(conn)) => {
                let _ = conn.close().await;
                return;
            }
            Ok(Err(e)) if e.as_database_error().is_some() => return,
            _ => {}
        }
        if Instant::now() >= deadline {
            return;
        }
        if !said {
            say("Waiting for the database server to accept connections…");
            said = true;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

/// Step 7. The daemon reads its database setting only when it starts.
fn restart() {
    if !Path::new("/run/systemd/system").exists() {
        return;
    }
    let systemctl = |args: &[&str]| {
        std::process::Command::new("systemctl")
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    };
    if !systemctl(&["is-active", "--quiet", "modernweather"]) {
        say("ModernWeather is not running yet. Start it with: sudo systemctl enable --now modernweather");
    } else if systemctl(&["try-restart", "modernweather"]) {
        say("✅ Restarted ModernWeather so it uses the new connection");
    } else {
        say("❌ ModernWeather could not be restarted. Run: sudo systemctl restart modernweather");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_password_file_is_read_to_its_first_line() {
        let path = std::env::temp_dir().join(format!("mw-db-init-pw-{}", std::process::id()));
        std::fs::write(&path, "s3cret\nignored\n").expect("writes");
        assert_eq!(first_line(&path).expect("reads"), "s3cret");
        std::fs::write(&path, "").expect("writes");
        assert!(first_line(&path).is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_bad_admin_url_is_refused_with_an_example() {
        let e = admin_options("mysql://x", None).expect_err("refused");
        assert!(e.to_string().contains("postgres://"), "{e}");
    }
}
