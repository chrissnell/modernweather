//! `modernweather db`: set up the weather database, and check it
//! (docs/database-provisioning.md §4).
//!
//! These run instead of the daemon and before any subscriber exists, so what they say goes
//! to the console through `mw_obs::console_banner`, as W5 §3.6's recovery commands do.

mod check;
mod init;
mod local;
mod secret;
mod store;

use mw_store::provision::{Report, Step};

use crate::args::DbCommand;

/// Run a `db` command. `Ok(false)` means it ran and reported a failure, so the exit code is 1
/// with nothing more to print.
pub async fn run(command: &DbCommand) -> anyhow::Result<bool> {
    match command {
        DbCommand::Init(cmd) => init::run(cmd).await,
        DbCommand::Check(cmd) => check::run(cmd).await,
        DbCommand::LocalProvision {
            database,
            user,
            port,
        } => local::child(database, user, *port).await,
        DbCommand::ConfigRead { config } => store::read_child(config).await,
        DbCommand::ConfigSave { config } => store::save_child(config).await,
        DbCommand::MakeSecret { file, owner } => secret::run(file, *owner),
    }
}

fn say(text: impl Into<String>) {
    mw_obs::console_banner(&[text.into()]);
}

/// One setup step, as the operator reads it.
fn show(r: &Report) {
    let label = match r.step {
        Step::CheckServer => "Database server",
        Step::CreateLogin => "Login",
        Step::CreateDatabase => "Database",
        Step::EnableExtensions => "TimescaleDB",
        Step::TestLogin => "Connection test",
    };
    let mark = if r.ok { "✅" } else { "❌" };
    let mut lines = vec![format!("{mark} {label}: {}", r.detail)];
    if let Some(fix) = &r.fix {
        lines.push(format!("   Fix: {fix}"));
    }
    mw_obs::console_banner(&lines);
}
