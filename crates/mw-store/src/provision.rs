//! Creating the weather database and its login: steps 1–5 of `modernweather db init`
//! (docs/database-provisioning.md §4.3).
//!
//! Shared by `db init` and the management UI's setup (docs/database-setup-ui.md), so it knows
//! nothing about command lines, `config.db` or systemd. Each step reports as it finishes; a
//! failed step says what went wrong and how to fix it, and nothing after it runs. Every step
//! is safe to repeat.

use std::time::Duration;

use secrecy::{ExposeSecret as _, SecretString};
use serde::{Deserialize, Serialize};
use sqlx::postgres::PgConnectOptions;
use sqlx::{ConnectOptions as _, Connection as _, PgConnection, Row as _};

use crate::version::{self, Observed, VersionError};

/// Length of the generated application password.
pub const PASSWORD_LEN: usize = 32;

/// How long one connection attempt may take.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// The steps, in order. The `snake_case` names are the management API's (setup-ui spec).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    CheckServer,
    CreateLogin,
    CreateDatabase,
    EnableExtensions,
    TestLogin,
}

/// One step's outcome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub step: Step,
    pub ok: bool,
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
}

/// A failure as the operator reads it: what happened, and what to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub detail: String,
    pub fix: Option<String>,
}

impl Problem {
    fn new(detail: impl Into<String>, fix: impl Into<String>) -> Self {
        Problem {
            detail: detail.into(),
            fix: Some(fix.into()),
        }
    }
}

/// What steps 1–4 learn that step 5 needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prepared {
    /// `SHOW hba_file`, for the fix when the server refuses the new login.
    pub hba_file: Option<String>,
}

/// Setup stopped at this step; its report says why.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("database setup stopped at step {0:?}")]
pub struct Stopped(pub Step);

/// Why a [`Target`] was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NameError {
    #[error(
        "`{0}` cannot be used as a name: use up to 63 lower-case letters, digits and \
         underscores, starting with a letter or an underscore"
    )]
    Name(String),
    #[error("the password must be 16 or more letters and digits")]
    Password,
}

/// The database and login to create, and the login's password.
#[derive(Debug)]
pub struct Target {
    database: String,
    login: String,
    password: SecretString,
}

impl Target {
    /// Names and password go into SQL text, so only safe spellings are accepted.
    pub fn new(database: &str, login: &str, password: SecretString) -> Result<Self, NameError> {
        for name in [database, login] {
            if !valid_name(name) {
                return Err(NameError::Name(name.to_string()));
            }
        }
        let pw = password.expose_secret();
        if pw.len() < 16 || !pw.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(NameError::Password);
        }
        Ok(Target {
            database: database.to_string(),
            login: login.to_string(),
            password,
        })
    }

    pub fn database(&self) -> &str {
        &self.database
    }

    pub fn login(&self) -> &str {
        &self.login
    }

    pub fn password(&self) -> &SecretString {
        &self.password
    }
}

fn valid_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    name.len() <= 63
        && matches!(bytes.next(), Some(b'a'..=b'z' | b'_'))
        && bytes.all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_'))
}

/// The URL the daemon will use: the new login, over TCP, at `host:port`.
pub fn app_url(target: &Target, host: &str, port: u16, sslmode: &str) -> SecretString {
    let host = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    };
    SecretString::from(format!(
        "postgres://{}:{}@{host}:{port}/{}?sslmode={sslmode}",
        target.login,
        target.password.expose_secret(),
        target.database
    ))
}

/// The `pg_hba.conf` line that lets the login in from where the daemon connects.
///
/// Names are quoted, so a database called `all` is not read as the keyword. A remote server
/// gets `samenet` rather than one address: in a container the daemon's address changes
/// whenever it restarts.
pub fn hba_line(target: &Target, host: &str) -> String {
    let ip = host.trim_matches(['[', ']']).parse::<std::net::IpAddr>();
    let from = match ip {
        Ok(std::net::IpAddr::V6(v6)) if v6.is_loopback() => "::1/128",
        Ok(ip) if ip.is_loopback() => "127.0.0.1/32",
        // `localhost` may resolve to either; `samehost` matches both.
        _ if host == "localhost" => "samehost",
        _ => "samenet",
    };
    format!(
        "host  \"{}\"  \"{}\"  {from}  scram-sha-256",
        target.database, target.login
    )
}

/// What one query learns about a server and the database the connection is on. Used by
/// step 1 here and by `db check` (`crate::db_check`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerFacts {
    /// `server_version`, e.g. `17.6`.
    pub server_version: String,
    pub pg_major: u32,
    /// `current_database()`.
    pub database: String,
    /// The version `CREATE EXTENSION timescaledb` would install, if the server has it.
    pub timescale_available: Option<String>,
    /// The version installed in this database.
    pub timescale_installed: Option<String>,
    pub toolkit_available: bool,
    pub toolkit_installed: bool,
    /// Whether `shared_preload_libraries` names `timescaledb`; `None` when this login may not
    /// read the setting.
    pub preloaded: Option<bool>,
    /// `timescaledb.license`: `timescale` (Community) or `apache`; `None` when not loaded.
    pub license: Option<String>,
    /// `current_user`.
    pub login: String,
    pub superuser: bool,
    /// The owner of `current_database()`.
    pub owner: String,
}

/// Ask the server everything step 1 and `db check` need, in one round trip.
pub async fn server_facts(conn: &mut PgConnection) -> Result<ServerFacts, sqlx::Error> {
    let row = sqlx::query(
        "SELECT current_setting('server_version') AS server_version, \
                current_setting('server_version_num')::int / 10000 AS pg_major, \
                current_database()::text AS database, \
                (SELECT default_version FROM pg_available_extensions \
                  WHERE name = 'timescaledb') AS ts_available, \
                (SELECT extversion FROM pg_extension WHERE extname = 'timescaledb') \
                    AS ts_installed, \
                EXISTS (SELECT 1 FROM pg_available_extensions \
                         WHERE name = 'timescaledb_toolkit') AS toolkit_available, \
                EXISTS (SELECT 1 FROM pg_extension WHERE extname = 'timescaledb_toolkit') \
                    AS toolkit_installed, \
                (SELECT setting FROM pg_settings WHERE name = 'shared_preload_libraries') \
                    AS preload, \
                current_setting('timescaledb.license', true) AS license, \
                current_user::text AS login, \
                (SELECT rolsuper FROM pg_roles WHERE rolname = current_user) AS superuser, \
                (SELECT pg_get_userbyid(datdba)::text FROM pg_database \
                  WHERE datname = current_database()) AS owner",
    )
    .fetch_one(&mut *conn)
    .await?;
    let pg_major: i32 = row.try_get("pg_major")?;
    let preload: Option<String> = row.try_get("preload")?;
    let superuser: Option<bool> = row.try_get("superuser")?;
    Ok(ServerFacts {
        server_version: row.try_get("server_version")?,
        // `server_version_num / 10000` is never negative.
        pg_major: u32::try_from(pg_major).unwrap_or(0),
        database: row.try_get("database")?,
        timescale_available: row.try_get("ts_available")?,
        timescale_installed: row.try_get("ts_installed")?,
        toolkit_available: row.try_get("toolkit_available")?,
        toolkit_installed: row.try_get("toolkit_installed")?,
        preloaded: preload.as_deref().map(preloads_timescale),
        license: row.try_get("license")?,
        login: row.try_get("login")?,
        superuser: superuser == Some(true),
        owner: row.try_get("owner")?,
    })
}

/// Whether a `shared_preload_libraries` value names `timescaledb`.
pub(crate) fn preloads_timescale(setting: &str) -> bool {
    setting
        .split(',')
        .map(|s| s.trim().trim_matches('"'))
        .any(|s| s == "timescaledb")
}

/// Step 1's verdict: can ModernWeather's database be set up on this server?
fn assess_server(f: &ServerFacts) -> Result<String, Problem> {
    let observed = Observed::new(
        f.pg_major,
        f.timescale_available.as_deref(),
        f.toolkit_available,
    );
    if let Err(e) = version::check(&observed) {
        return Err(match e {
            VersionError::TimescaleAbsent { .. } => Problem::new(
                "TimescaleDB is not installed on this server.",
                "Install TimescaleDB (Community edition, 2.31 or newer) from Timescale's \
                 repository or image, then try again.",
            ),
            VersionError::PostgresTooOld { .. } => {
                Problem::new(e.to_string(), "ModernWeather needs PostgreSQL 17 or newer.")
            }
            _ => Problem::new(
                e.to_string(),
                "Upgrade TimescaleDB to 2.31 or newer from Timescale's repository or image.",
            ),
        });
    }
    match f.preloaded {
        Some(true) => {}
        Some(false) => {
            return Err(Problem::new(
                "TimescaleDB is installed but not loaded.",
                "Run `sudo timescaledb-tune` on the database server and restart PostgreSQL, \
                 then try again.",
            ))
        }
        None => {
            return Err(Problem::new(
                "The admin login cannot read the server's settings.",
                "Connect as a superuser, such as postgres.",
            ))
        }
    }
    if f.license.as_deref() == Some("apache") {
        return Err(Problem::new(
            "This TimescaleDB is the Apache-only edition, which lacks the compression and \
             continuous aggregates ModernWeather uses.",
            "Install TimescaleDB from Timescale's own repository or image, not your \
             distribution's package or an -oss image.",
        ));
    }
    Ok(format!(
        "PostgreSQL {}, TimescaleDB {}",
        f.server_version,
        f.timescale_available.as_deref().unwrap_or("?")
    ))
}

/// Whose connection failed: it changes the fix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Who {
    Admin,
    App,
}

/// A sqlx failure as a [`Problem`]. `doing` completes "Could not …".
pub(crate) fn describe(e: &sqlx::Error, who: Who, doing: &str) -> Problem {
    let db = e.as_database_error();
    let code = db.and_then(|d| d.code()).map(|c| c.into_owned());
    let message = db.map_or_else(|| e.to_string(), |d| d.message().to_string());
    problem_for(
        code.as_deref(),
        &message,
        version::transport_failure(e),
        who,
        doing,
    )
}

fn problem_for(
    code: Option<&str>,
    message: &str,
    unreachable: bool,
    who: Who,
    doing: &str,
) -> Problem {
    let login = match who {
        Who::Admin => "the admin login",
        Who::App => "ModernWeather's login",
    };
    match code {
        Some("28P01") => Problem::new(
            format!("The password for {login} was not accepted."),
            match who {
                Who::Admin => {
                    "Check the password in the file given to --admin-password-file, or in \
                     PGPASSWORD."
                }
                Who::App => {
                    "Run `sudo modernweather db init` again; it sets a new password and saves it."
                }
            },
        ),
        Some("28000") => Problem::new(
            format!("The database server refused {login}: {message}"),
            "Allow this machine in the server's pg_hba.conf, or run `sudo modernweather db \
             init` on the database machine.",
        ),
        Some("3D000") => Problem::new(
            format!("The database server says: {message}"),
            match who {
                Who::Admin => "End --admin-url with /postgres.",
                Who::App => "Run `sudo modernweather db init` to create it.",
            },
        ),
        Some("42501") => Problem::new(
            format!("Not allowed to {doing} as {login}: {message}"),
            "Connect as a superuser, such as postgres.",
        ),
        _ if unreachable => Problem::new(
            format!("Could not reach the database server: {message}"),
            "Check the address and port, that PostgreSQL is running, and that its \
             listen_addresses setting and any firewall allow this machine.",
        ),
        _ => Problem {
            detail: format!("Could not {doing}: {message}"),
            fix: None,
        },
    }
}

/// Connect once, giving up after [`CONNECT_TIMEOUT`].
pub(crate) async fn connect(options: &PgConnectOptions) -> Result<PgConnection, sqlx::Error> {
    match tokio::time::timeout(CONNECT_TIMEOUT, options.connect()).await {
        Ok(result) => result,
        Err(_) => Err(sqlx::Error::Io(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "no answer within 10 seconds",
        ))),
    }
}

/// Steps 1–4: check the server, create or update the login, create the database, enable
/// the extensions. `admin` must be a superuser connection to any database on the server.
pub async fn prepare(
    admin: &PgConnectOptions,
    target: &Target,
    report: &mut (dyn FnMut(&Report) + Send),
) -> Result<Prepared, Stopped> {
    // The statements carry the password; sqlx must not log them.
    let admin = admin.clone().disable_statement_logging();
    match run_steps(&admin, target, &mut *report).await {
        Ok(prepared) => Ok(prepared),
        Err((step, problem)) => {
            report(&Report {
                step,
                ok: false,
                detail: problem.detail,
                fix: problem.fix,
            });
            Err(Stopped(step))
        }
    }
}

fn passed(report: &mut (dyn FnMut(&Report) + Send), step: Step, detail: String) {
    report(&Report {
        step,
        ok: true,
        detail,
        fix: None,
    });
}

async fn run_steps(
    admin: &PgConnectOptions,
    target: &Target,
    report: &mut (dyn FnMut(&Report) + Send),
) -> Result<Prepared, (Step, Problem)> {
    let mut conn = connect(admin)
        .await
        .map_err(|e| (Step::CheckServer, describe(&e, Who::Admin, "connect")))?;
    let facts = server_facts(&mut conn).await.map_err(|e| {
        (
            Step::CheckServer,
            describe(&e, Who::Admin, "read the server's version"),
        )
    })?;
    let detail = assess_server(&facts).map_err(|p| (Step::CheckServer, p))?;
    passed(report, Step::CheckServer, detail);
    let hba_file: Option<String> = sqlx::query_scalar("SELECT current_setting('hba_file')")
        .fetch_one(&mut conn)
        .await
        .ok();

    let detail = create_login(&mut conn, target)
        .await
        .map_err(|p| (Step::CreateLogin, p))?;
    passed(report, Step::CreateLogin, detail);

    let detail = create_database(&mut conn, admin, target)
        .await
        .map_err(|p| (Step::CreateDatabase, p))?;
    passed(report, Step::CreateDatabase, detail);
    let _ = conn.close().await;

    let detail = enable_extensions(admin, target, facts.toolkit_available)
        .await
        .map_err(|p| (Step::EnableExtensions, p))?;
    passed(report, Step::EnableExtensions, detail);

    Ok(Prepared { hba_file })
}

/// A utility statement, over the simple protocol so it is never kept in a statement cache.
async fn exec(conn: &mut PgConnection, sql: &str, doing: &str) -> Result<(), Problem> {
    sqlx::raw_sql(sql)
        .execute(&mut *conn)
        .await
        .map(drop)
        .map_err(|e| describe(&e, Who::Admin, doing))
}

/// Step 2.
async fn create_login(conn: &mut PgConnection, t: &Target) -> Result<String, Problem> {
    let superuser: Option<bool> =
        sqlx::query_scalar("SELECT rolsuper FROM pg_roles WHERE rolname = $1")
            .bind(&t.login)
            .fetch_optional(&mut *conn)
            .await
            .map_err(|e| describe(&e, Who::Admin, "look up logins"))?;
    if superuser == Some(true) {
        return Err(Problem::new(
            format!(
                "'{}' is a superuser. ModernWeather's login must not be one.",
                t.login
            ),
            "Choose another name with --user.",
        ));
    }
    exec(
        conn,
        "SET password_encryption = 'scram-sha-256'",
        "set the password encryption",
    )
    .await?;
    let pw = t.password.expose_secret();
    let (sql, detail) = match superuser {
        None => (
            format!("CREATE ROLE \"{}\" LOGIN PASSWORD '{pw}'", t.login),
            format!("Login '{}' created", t.login),
        ),
        Some(_) => (
            format!("ALTER ROLE \"{}\" WITH LOGIN PASSWORD '{pw}'", t.login),
            format!(
                "Login '{}' already existed; its password was changed",
                t.login
            ),
        ),
    };
    exec(conn, &sql, "create the login").await?;
    // So `db check` can see whether TimescaleDB is preloaded; read-only.
    exec(
        conn,
        &format!("GRANT pg_read_all_settings TO \"{}\"", t.login),
        "let the login read the server's settings",
    )
    .await?;
    Ok(detail)
}

/// Step 3.
async fn create_database(
    conn: &mut PgConnection,
    admin: &PgConnectOptions,
    t: &Target,
) -> Result<String, Problem> {
    if t.database == "postgres" {
        return Err(not_ours(&t.database));
    }
    let found: Option<(String, bool)> = sqlx::query_as(
        "SELECT pg_get_userbyid(datdba)::text, datistemplate FROM pg_database WHERE datname = $1",
    )
    .bind(&t.database)
    .fetch_optional(&mut *conn)
    .await
    .map_err(|e| describe(&e, Who::Admin, "look up databases"))?;
    if found.as_ref().is_some_and(|(_, template)| *template) {
        return Err(not_ours(&t.database));
    }
    match found.map(|(owner, _)| owner) {
        None => {
            exec(
                conn,
                &format!("CREATE DATABASE \"{}\" OWNER \"{}\"", t.database, t.login),
                "create the database",
            )
            .await?;
            Ok(format!("Database '{}' created", t.database))
        }
        Some(owner) if owner == t.login => Ok(format!(
            "Database '{}' already existed and belongs to '{}'",
            t.database, t.login
        )),
        Some(owner) => {
            let mut db = on_database(admin, &t.database).await?;
            let tables: i64 =
                sqlx::query_scalar("SELECT count(*) FROM pg_tables WHERE schemaname = 'public'")
                    .fetch_one(&mut db)
                    .await
                    .map_err(|e| describe(&e, Who::Admin, "look inside the database"))?;
            let _ = db.close().await;
            if tables > 0 {
                return Err(Problem::new(
                    format!(
                        "Database '{}' already exists, belongs to '{owner}' and has {tables} \
                         table(s) in it.",
                        t.database
                    ),
                    format!(
                        "ModernWeather only sets up an empty database. Choose another name with \
                         --database, or, if this is ModernWeather's database, keep connecting \
                         as '{owner}'."
                    ),
                ));
            }
            exec(
                conn,
                &format!("ALTER DATABASE \"{}\" OWNER TO \"{}\"", t.database, t.login),
                "hand the database to the login",
            )
            .await?;
            Ok(format!(
                "Database '{}' already existed and was empty; it now belongs to '{}'",
                t.database, t.login
            ))
        }
    }
}

/// `postgres` and the templates are the server's own, however empty they look: taking one
/// over would hand it to the login, and a template's extensions to every later database.
fn not_ours(database: &str) -> Problem {
    Problem::new(
        format!("Database '{database}' is one of the server's own and cannot be used."),
        "Choose another name with --database, or leave it out to use 'modernweather'.",
    )
}

async fn on_database(admin: &PgConnectOptions, database: &str) -> Result<PgConnection, Problem> {
    connect(&admin.clone().database(database))
        .await
        .map_err(|e| describe(&e, Who::Admin, "connect to the weather database"))
}

/// Step 4. `CREATE EXTENSION timescaledb` needs a superuser and is in no migration (§3.4).
async fn enable_extensions(
    admin: &PgConnectOptions,
    t: &Target,
    toolkit_available: bool,
) -> Result<String, Problem> {
    let mut conn = on_database(admin, &t.database).await?;
    exec(
        &mut conn,
        "CREATE EXTENSION IF NOT EXISTS timescaledb",
        "enable TimescaleDB",
    )
    .await?;
    let detail = if toolkit_available {
        exec(
            &mut conn,
            "CREATE EXTENSION IF NOT EXISTS timescaledb_toolkit",
            "enable TimescaleDB Toolkit",
        )
        .await?;
        "TimescaleDB and TimescaleDB Toolkit enabled".to_string()
    } else {
        "TimescaleDB enabled. TimescaleDB Toolkit is not installed on this server, so stats_agg \
         and rollup will be unavailable"
            .to_string()
    };
    let _ = conn.close().await;
    Ok(detail)
}

/// Step 5: connect as the new login over TCP, exactly as the daemon will.
pub async fn test_login(
    url: &SecretString,
    target: &Target,
    host: &str,
    prepared: &Prepared,
    report: &mut (dyn FnMut(&Report) + Send),
) -> Result<(), Stopped> {
    let outcome = match url.expose_secret().parse::<PgConnectOptions>() {
        Err(e) => Err(Problem {
            detail: format!("The connection URL could not be read: {e}"),
            fix: None,
        }),
        Ok(options) => match connect(&options.disable_statement_logging()).await {
            Ok(conn) => {
                let _ = conn.close().await;
                Ok(())
            }
            Err(e) => Err(login_problem(&e, target, host, prepared)),
        },
    };
    match outcome {
        Ok(()) => {
            passed(
                report,
                Step::TestLogin,
                format!("ModernWeather's login connected to {host}"),
            );
            Ok(())
        }
        Err(p) => {
            report(&Report {
                step: Step::TestLogin,
                ok: false,
                detail: p.detail,
                fix: p.fix,
            });
            Err(Stopped(Step::TestLogin))
        }
    }
}

/// A refusal at step 5 is nearly always `pg_hba.conf` (RHEL-family defaults); the file is
/// not edited, the line is printed (§4.3 step 5).
fn login_problem(e: &sqlx::Error, t: &Target, host: &str, prepared: &Prepared) -> Problem {
    let code = e
        .as_database_error()
        .and_then(|d| d.code())
        .map(|c| c.into_owned());
    match code.as_deref() {
        Some("28000" | "28P01") => Problem::new(
            "The database server refused ModernWeather's login.",
            format!(
                "Add this line to {} above the other `host` lines, run `sudo systemctl reload \
                 postgresql`, then run this command again:\n     {}",
                prepared.hba_file.as_deref().unwrap_or("pg_hba.conf"),
                hba_line(t, host)
            ),
        ),
        _ => describe(e, Who::App, "connect as ModernWeather's login"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pw() -> SecretString {
        SecretString::from("abcdefghABCDEFGH12345678".to_string())
    }

    #[test]
    fn names_are_lower_case_identifiers_of_at_most_63_bytes() {
        assert!(Target::new("modernweather", "mw_app2", pw()).is_ok());
        assert!(Target::new("_x", "y", pw()).is_ok());
        for bad in ["", "Weather", "2db", "a-b", "a b", "a\"b", &"a".repeat(64)] {
            assert_eq!(
                Target::new(bad, "mw", pw()).err(),
                Some(NameError::Name(bad.to_string())),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn a_password_must_be_long_and_alphanumeric() {
        let short = SecretString::from("abc123".to_string());
        let quote = SecretString::from("abcdefghABCDEFGH'2345678".to_string());
        assert_eq!(
            Target::new("a", "b", short).err(),
            Some(NameError::Password)
        );
        assert_eq!(
            Target::new("a", "b", quote).err(),
            Some(NameError::Password)
        );
    }

    #[test]
    fn the_app_url_names_the_login_host_port_database_and_sslmode() {
        let t = Target::new("weather", "mw", pw()).expect("valid");
        assert_eq!(
            app_url(&t, "db", 5432, "prefer").expose_secret(),
            "postgres://mw:abcdefghABCDEFGH12345678@db:5432/weather?sslmode=prefer"
        );
        assert_eq!(
            app_url(&t, "::1", 5433, "require").expose_secret(),
            "postgres://mw:abcdefghABCDEFGH12345678@[::1]:5433/weather?sslmode=require"
        );
    }

    #[test]
    fn the_hba_line_fits_a_local_or_a_remote_server() {
        let t = Target::new("weather", "mw", pw()).expect("valid");
        let line = |host| hba_line(&t, host);
        assert_eq!(
            line("127.0.0.1"),
            r#"host  "weather"  "mw"  127.0.0.1/32  scram-sha-256"#
        );
        assert_eq!(
            line("::1"),
            r#"host  "weather"  "mw"  ::1/128  scram-sha-256"#
        );
        assert_eq!(
            line("[::1]"),
            r#"host  "weather"  "mw"  ::1/128  scram-sha-256"#
        );
        assert_eq!(
            line("localhost"),
            r#"host  "weather"  "mw"  samehost  scram-sha-256"#
        );
        assert_eq!(
            line("192.168.1.20"),
            r#"host  "weather"  "mw"  samenet  scram-sha-256"#
        );
    }

    #[test]
    fn a_database_called_all_is_not_the_keyword() {
        let t = Target::new("all", "mw", pw()).expect("valid");
        assert!(hba_line(&t, "10.0.0.5").starts_with(r#"host  "all"  "mw""#));
    }

    #[test]
    fn a_report_serialises_in_the_management_apis_shape() {
        let r = Report {
            step: Step::CheckServer,
            ok: true,
            detail: "PostgreSQL 17.6, TimescaleDB 2.32.2".into(),
            fix: None,
        };
        assert_eq!(
            serde_json::to_string(&r).expect("serialises"),
            r#"{"step":"check_server","ok":true,"detail":"PostgreSQL 17.6, TimescaleDB 2.32.2"}"#
        );
    }

    fn healthy() -> ServerFacts {
        ServerFacts {
            server_version: "17.6".into(),
            pg_major: 17,
            database: "postgres".into(),
            timescale_available: Some("2.32.2".into()),
            timescale_installed: None,
            toolkit_available: true,
            toolkit_installed: false,
            preloaded: Some(true),
            license: Some("timescale".into()),
            login: "postgres".into(),
            superuser: true,
            owner: "postgres".into(),
        }
    }

    #[test]
    fn a_ready_server_passes_step_one_and_says_its_versions() {
        assert_eq!(
            assess_server(&healthy()),
            Ok("PostgreSQL 17.6, TimescaleDB 2.32.2".to_string())
        );
    }

    #[test]
    fn a_server_without_timescaledb_is_stopped_with_an_install_fix() {
        let f = ServerFacts {
            timescale_available: None,
            ..healthy()
        };
        let p = assess_server(&f).expect_err("refused");
        assert_eq!(p.detail, "TimescaleDB is not installed on this server.");
        assert!(p.fix.is_some_and(|f| f.contains("Timescale's repository")));
    }

    #[test]
    fn an_old_postgres_or_timescaledb_is_stopped() {
        let old_pg = ServerFacts {
            pg_major: 16,
            ..healthy()
        };
        assert!(assess_server(&old_pg).is_err());
        let old_ts = ServerFacts {
            timescale_available: Some("2.19.3".into()),
            ..healthy()
        };
        assert!(assess_server(&old_ts).is_err());
    }

    #[test]
    fn timescaledb_that_is_not_preloaded_is_stopped_with_the_tune_fix() {
        let f = ServerFacts {
            preloaded: Some(false),
            ..healthy()
        };
        assert_eq!(
            assess_server(&f),
            Err(Problem::new(
                "TimescaleDB is installed but not loaded.",
                "Run `sudo timescaledb-tune` on the database server and restart PostgreSQL, \
                 then try again."
            ))
        );
    }

    #[test]
    fn an_admin_login_that_cannot_read_settings_is_stopped() {
        let f = ServerFacts {
            preloaded: None,
            ..healthy()
        };
        let p = assess_server(&f).expect_err("refused");
        assert!(p.fix.is_some_and(|f| f.contains("superuser")));
    }

    #[test]
    fn the_apache_only_edition_is_stopped() {
        let f = ServerFacts {
            license: Some("apache".into()),
            ..healthy()
        };
        let p = assess_server(&f).expect_err("refused");
        assert!(p.detail.contains("Apache"), "{}", p.detail);
    }

    #[test]
    fn the_preload_setting_is_read_as_a_list() {
        assert!(preloads_timescale("timescaledb"));
        assert!(preloads_timescale("pg_stat_statements, timescaledb"));
        assert!(preloads_timescale("\"timescaledb\""));
        assert!(!preloads_timescale(""));
        assert!(!preloads_timescale("timescaledb_toolkit"));
    }

    #[test]
    fn a_wrong_admin_password_points_at_the_password_file() {
        let p = problem_for(
            Some("28P01"),
            "password authentication failed",
            false,
            Who::Admin,
            "connect",
        );
        assert_eq!(
            p.detail,
            "The password for the admin login was not accepted."
        );
        assert!(p.fix.is_some_and(|f| f.contains("--admin-password-file")));
    }

    #[test]
    fn a_wrong_app_password_says_to_run_init_again() {
        let p = problem_for(
            Some("28P01"),
            "password authentication failed",
            false,
            Who::App,
            "connect",
        );
        assert!(p.fix.is_some_and(|f| f.contains("db init")));
    }

    #[test]
    fn a_missing_privilege_asks_for_a_superuser() {
        let p = problem_for(
            Some("42501"),
            "permission denied to create role",
            false,
            Who::Admin,
            "create the login",
        );
        assert!(p.detail.contains("create the login"), "{}", p.detail);
        assert!(p.fix.is_some_and(|f| f.contains("superuser")));
    }

    #[test]
    fn an_unreachable_server_gets_the_network_fix() {
        let e = sqlx::Error::Io(std::io::Error::new(
            std::io::ErrorKind::ConnectionRefused,
            "refused",
        ));
        let p = describe(&e, Who::Admin, "connect");
        assert!(
            p.detail.starts_with("Could not reach the database server"),
            "{}",
            p.detail
        );
        assert!(p.fix.is_some_and(|f| f.contains("listen_addresses")));
    }

    #[test]
    fn anything_else_is_reported_with_the_servers_words_and_no_fix() {
        let p = problem_for(
            Some("XX000"),
            "internal error",
            false,
            Who::Admin,
            "create the database",
        );
        assert_eq!(
            p,
            Problem {
                detail: "Could not create the database: internal error".into(),
                fix: None
            }
        );
    }
}
