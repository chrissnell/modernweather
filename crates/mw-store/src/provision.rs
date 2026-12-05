//! Creating the weather database and its login: steps 1–5 of `modernweather db init`
//! (docs/database-provisioning.md §4.3).
//!
//! Shared by `db init` and the management UI's setup (docs/database-setup-ui.md), so it knows
//! nothing about command lines, `config.db` or systemd. Each step reports as it finishes; a
//! failed step says what went wrong and how to fix it, and nothing after it runs. Every step
//! is safe to repeat.

use secrecy::{ExposeSecret as _, SecretString};
use serde::{Deserialize, Serialize};

/// Length of the generated application password.
pub const PASSWORD_LEN: usize = 32;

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
pub fn hba_line(target: &Target, host: &str) -> String {
    let local = host == "localhost"
        || host
            .trim_matches(['[', ']'])
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    let from = if local { "127.0.0.1/32" } else { "samenet" };
    format!(
        "host  {}  {}  {from}  scram-sha-256",
        target.database, target.login
    )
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
        assert_eq!(Target::new("a", "b", short).err(), Some(NameError::Password));
        assert_eq!(Target::new("a", "b", quote).err(), Some(NameError::Password));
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
        assert_eq!(hba_line(&t, "127.0.0.1"), "host  weather  mw  127.0.0.1/32  scram-sha-256");
        assert_eq!(hba_line(&t, "localhost"), "host  weather  mw  127.0.0.1/32  scram-sha-256");
        assert_eq!(hba_line(&t, "192.168.1.20"), "host  weather  mw  samenet  scram-sha-256");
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
}
