//! `db check`.

use anyhow::Context as _;
use mw_store::db_check::{self, Check, Status};
use mw_store::version;
use secrecy::{ExposeSecret as _, SecretString};
use sqlx::postgres::PgConnectOptions;

use super::{say, store};
use crate::args::DbCheck;

pub async fn run(cmd: &DbCheck) -> anyhow::Result<bool> {
    let url = match &cmd.url {
        Some(url) => SecretString::from(url.clone()),
        None => match store::configured_url(&cmd.config).await? {
            Some(url) => url,
            None => {
                mw_obs::console_banner(&[
                    format!(
                        "❌ Weather database: none is saved in {}",
                        cmd.config.display()
                    ),
                    "   Fix: run `sudo modernweather db init`, or set one up in the management \
                     page under Data storage → Database."
                        .to_string(),
                ]);
                return Ok(false);
            }
        },
    };
    show(&url).await
}

/// Run every check against `url` and print them. `Ok(false)` when any failed.
pub async fn show(url: &SecretString) -> anyhow::Result<bool> {
    let options: PgConnectOptions = url.expose_secret().parse().with_context(|| {
        format!(
            "{} is not a PostgreSQL URL",
            version::redact(url.expose_secret())
        )
    })?;
    say(format!("Checking {}", version::redact(url.expose_secret())));
    let checks = db_check::run(&options).await;
    for c in &checks {
        mw_obs::console_banner(&render(c));
    }
    Ok(!checks.iter().any(|c| c.status == Status::Fail))
}

fn render(c: &Check) -> Vec<String> {
    let mark = match c.status {
        Status::Pass => "✅",
        Status::Warn => "⚠️",
        Status::Fail => "❌",
    };
    let mut lines = vec![format!("{mark} {}: {}", c.name, c.detail)];
    if let Some(fix) = &c.fix {
        lines.push(format!("   Fix: {fix}"));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_check_shows_its_fix_on_the_next_line() {
        let c = Check {
            name: db_check::LOADED,
            status: Status::Fail,
            detail: "TimescaleDB is installed but not loaded when the server starts.".into(),
            fix: Some("Run `sudo timescaledb-tune`.".into()),
        };
        assert_eq!(
            render(&c),
            [
                "❌ TimescaleDB loaded: TimescaleDB is installed but not loaded when the server starts.",
                "   Fix: Run `sudo timescaledb-tune`."
            ]
        );
    }

    #[test]
    fn a_passing_check_is_one_line() {
        let c = Check {
            name: db_check::POSTGRES,
            status: Status::Pass,
            detail: "17.6".into(),
            fix: None,
        };
        assert_eq!(render(&c), ["✅ PostgreSQL: 17.6"]);
    }
}
