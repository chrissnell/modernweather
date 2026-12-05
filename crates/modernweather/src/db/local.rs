//! The local path (docs/database-provisioning.md §4.4): no `--admin-url`, run as root on
//! the database machine. The parent re-runs this binary as the `postgres` OS user through
//! `runuser`, which connects over the local socket with peer authentication and runs steps
//! 1–4; the parent, still root, runs steps 5–8. A separate process, because changing user
//! inside an async runtime is not safe.
//!
//! The child reports on stderr (`mw_obs::console_banner`, the console writer commands may
//! use), one JSON object per line; anything else it or `runuser` prints is shown as it is.

use std::process::Stdio;

use anyhow::Context as _;
use mw_store::provision::{self, Prepared, Report, Target};
use secrecy::{ExposeSecret as _, SecretString};
use serde::{Deserialize, Serialize};
use sqlx::postgres::PgConnectOptions;
use sqlx::ConnectOptions as _;
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};

use super::say;

/// One line from the child.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Line {
    Report(Report),
    Prepared(Prepared),
}

/// Where PostgreSQL's socket is on Debian and RHEL; `PGHOST` overrides it.
const SOCKET_DIR: &str = "/var/run/postgresql";

/// Parent: run steps 1–4 as the `postgres` OS user. `Ok(None)` when setup stopped; the
/// failing step has already been shown.
pub async fn provision(
    target: &Target,
    port: u16,
    report: &mut (dyn FnMut(&Report) + Send),
) -> anyhow::Result<Option<Prepared>> {
    let exe = std::env::current_exe().context("finding this program's own path")?;
    let mut child = tokio::process::Command::new("runuser")
        .args(["-u", "postgres", "--"])
        .arg(&exe)
        .args([
            "db",
            "_local-provision",
            "--database",
            target.database(),
            "--user",
            target.login(),
            "--port",
            &port.to_string(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context(
            "`runuser` could not be started; this needs a Linux machine with PostgreSQL installed",
        )?;

    // The password on stdin, never on a command line.
    let mut stdin = child.stdin.take().context("the child's stdin")?;
    stdin
        .write_all(format!("{}\n", target.password().expose_secret()).as_bytes())
        .await
        .context("handing the password to the postgres-user process")?;
    drop(stdin);

    let stderr = child.stderr.take().context("the child's stderr")?;
    let mut lines = BufReader::new(stderr).lines();
    let mut prepared = None;
    let mut reported = false;
    while let Some(line) = lines.next_line().await? {
        match serde_json::from_str::<Line>(&line) {
            Ok(Line::Report(r)) => {
                reported = true;
                report(&r);
            }
            Ok(Line::Prepared(p)) => prepared = Some(p),
            Err(_) => say(line),
        }
    }
    let status = child.wait().await?;
    if !status.success() && !reported {
        say(
            "The setup could not run as the `postgres` user. Is PostgreSQL installed on this \
             machine? If the database is on another machine, give --admin-url instead.",
        );
    }
    Ok(prepared.filter(|_| status.success()))
}

/// Child (`db _local-provision`), running as the `postgres` OS user.
pub async fn child(database: &str, user: &str, port: Option<u16>) -> anyhow::Result<bool> {
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .context("reading the password from the parent")?;
    let password = SecretString::from(line.trim_end_matches(['\r', '\n']).to_string());
    let target = Target::new(database, user, password)?;
    let socket = std::env::var("PGHOST")
        .ok()
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| SOCKET_DIR.to_string());
    let mut admin = PgConnectOptions::new().host(&socket);
    // The port names the socket file (`.s.PGSQL.<port>`), so it picks the cluster.
    if let Some(port) = port {
        admin = admin.port(port);
    }
    let admin = admin
        .username("postgres")
        .database("postgres")
        .disable_statement_logging();
    let mut emit = |r: &Report| send(&Line::Report(r.clone()));
    match provision::prepare(&admin, &target, &mut emit).await {
        Ok(prepared) => {
            send(&Line::Prepared(prepared));
            Ok(true)
        }
        Err(_) => Ok(false),
    }
}

fn send(line: &Line) {
    if let Ok(json) = serde_json::to_string(line) {
        mw_obs::console_banner(&[json]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mw_store::provision::Step;

    #[test]
    fn a_line_round_trips_and_other_text_is_not_a_line() {
        let line = Line::Report(Report {
            step: Step::CreateLogin,
            ok: true,
            detail: "Login 'modernweather' created".into(),
            fix: None,
        });
        let json = serde_json::to_string(&line).expect("serialises");
        assert_eq!(serde_json::from_str::<Line>(&json).expect("parses"), line);
        assert!(serde_json::from_str::<Line>("runuser: user postgres does not exist").is_err());
    }
}
