//! The traffic light on the management page.

use std::sync::{Mutex, PoisonError};

use chrono::{DateTime, Utc};

use super::client::Trouble;

const RED_AFTER_MINUTES: i64 = 10;

/// The light.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Light {
    /// The output is off.
    Off,
    /// Connected and sending.
    Green,
    /// Connecting, or retrying for under ten minutes.
    Amber,
    /// The broker refused the credentials, or amber for ten minutes.
    Red,
}

impl Light {
    /// `off`, `green`, `amber` or `red`.
    pub fn as_str(self) -> &'static str {
        match self {
            Light::Off => "off",
            Light::Green => "green",
            Light::Amber => "amber",
            Light::Red => "red",
        }
    }
}

/// What the page shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusView {
    /// The light.
    pub light: Light,
    /// One sentence, shown as is.
    pub sentence: String,
    /// When the last state message went out.
    pub last_sent: Option<DateTime<Utc>>,
}

#[derive(Debug, Default)]
struct Inner {
    host: Option<String>,
    /// Why the output is not running, when it is switched on.
    idle_reason: Option<String>,
    connected: bool,
    last_sent: Option<DateTime<Utc>>,
    trouble: Option<(Trouble, DateTime<Utc>)>,
}

/// The publisher writes this; the management API reads it.
#[derive(Debug, Default)]
pub struct Status {
    inner: Mutex<Inner>,
}

impl Status {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The publisher started, talking to `host`.
    pub fn starting(&self, host: &str) {
        *self.lock() = Inner {
            host: Some(host.to_string()),
            ..Inner::default()
        };
    }

    /// The broker accepted the connection.
    pub fn connected(&self) {
        let mut i = self.lock();
        i.connected = true;
        i.trouble = None;
    }

    /// A tick went out.
    pub fn sent(&self, at: DateTime<Utc>) {
        self.lock().last_sent = Some(at);
    }

    /// The connection failed. Trouble that continues keeps its first `since`.
    pub fn lost(&self, trouble: Trouble, at: DateTime<Utc>) {
        let mut i = self.lock();
        i.connected = false;
        let since = i.trouble.map_or(at, |(_, since)| since);
        i.trouble = Some((trouble, since));
    }

    /// No publisher is planned. `reason` says why, when the output is switched on.
    pub fn idle(&self, reason: Option<&str>) {
        *self.lock() = Inner {
            idle_reason: reason.map(str::to_string),
            ..Inner::default()
        };
    }

    /// The publisher stopped.
    pub fn stopped(&self) {
        *self.lock() = Inner::default();
    }

    /// The light and sentence at `now`.
    pub fn view(&self, now: DateTime<Utc>) -> StatusView {
        let i = self.lock();
        let Some(host) = i.host.as_deref() else {
            return StatusView {
                light: Light::Off,
                sentence: i.idle_reason.clone().unwrap_or_else(|| "Off.".to_string()),
                last_sent: None,
            };
        };
        if let Some((trouble, since)) = i.trouble {
            let long = now - since >= chrono::Duration::minutes(RED_AFTER_MINUTES);
            let light = if trouble.is_credentials() || long {
                Light::Red
            } else {
                Light::Amber
            };
            return StatusView {
                light,
                sentence: trouble.status_sentence(host),
                last_sent: i.last_sent,
            };
        }
        if !i.connected {
            return StatusView {
                light: Light::Amber,
                sentence: format!("Connecting to {host}…"),
                last_sent: i.last_sent,
            };
        }
        let sentence = match i.last_sent {
            Some(at) => format!("Connected, last sent {} ago.", ago(now - at)),
            None => "Connected, nothing sent yet.".to_string(),
        };
        StatusView {
            light: Light::Green,
            sentence,
            last_sent: i.last_sent,
        }
    }
}

fn ago(d: chrono::Duration) -> String {
    let s = d.num_seconds().max(0);
    if s < 120 {
        format!("{s} s")
    } else {
        format!("{} min", s / 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mqtt::Trouble;
    use chrono::TimeZone;

    fn t0() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 6, 1, 12, 0, 0)
            .single()
            .expect("valid")
    }

    #[test]
    fn off_until_started() {
        assert_eq!(Status::default().view(t0()).light, Light::Off);
    }

    #[test]
    fn green_when_connected_and_sending() {
        let s = Status::default();
        s.starting("ha.local");
        s.connected();
        s.sent(t0());
        let v = s.view(t0() + chrono::Duration::seconds(12));
        assert_eq!(v.light, Light::Green);
        assert_eq!(v.sentence, "Connected, last sent 12 s ago.");
    }

    #[test]
    fn amber_while_retrying_then_red_after_ten_minutes() {
        let s = Status::default();
        s.starting("ha.local");
        s.lost(Trouble::Unreachable, t0());
        assert_eq!(s.view(t0()).light, Light::Amber);
        assert_eq!(s.view(t0()).sentence, "Can't reach ha.local, retrying.");
        s.lost(Trouble::Unreachable, t0() + chrono::Duration::minutes(5));
        assert_eq!(
            s.view(t0() + chrono::Duration::minutes(9)).light,
            Light::Amber
        );
        assert_eq!(
            s.view(t0() + chrono::Duration::minutes(10)).light,
            Light::Red
        );
    }

    #[test]
    fn red_at_once_for_credentials_and_cleared_by_a_connection() {
        let s = Status::default();
        s.starting("ha.local");
        s.lost(Trouble::NotAuthorised, t0());
        let v = s.view(t0());
        assert_eq!(v.light, Light::Red);
        assert_eq!(v.sentence, "Broker rejected the username or password.");
        s.connected();
        assert_eq!(s.view(t0()).light, Light::Green);
    }
}
