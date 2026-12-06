//! `mw_api_mgmt::mqtt::MqttProbe`, over `mw_output::mqtt`. The management API may not reach
//! a broker or read SQLite itself; the binary is where the two meet (§1.3 rule 1).

use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use mw_api_mgmt::mqtt::{FoundHomeAssistant, MqttInput, MqttProbe, MqttStatusView, MqttTestResult};
use mw_component::BoxFuture;
use mw_output::mqtt::{MqttSettings, RawSettings, Shared};
use secrecy::SecretString;
use sqlx::SqlitePool;
use tracing::warn;

const FIND_FOR: Duration = Duration::from_secs(3);

/// The MQTT probe.
#[derive(Debug, Clone)]
pub(crate) struct MqttProbes {
    pool: SqlitePool,
    shared: Arc<Shared>,
}

impl MqttProbes {
    pub(crate) fn new(pool: SqlitePool, shared: Arc<Shared>) -> Self {
        Self { pool, shared }
    }

    /// The stored password, for a Test whose password box was left empty.
    async fn stored_password(&self) -> Option<SecretString> {
        let mut conn = match self.pool.acquire().await {
            Ok(c) => c,
            Err(e) => {
                warn!(error = %e, "could not read the stored MQTT password for a test");
                return None;
            }
        };
        match mw_store::config_db::mqtt_output(&mut conn).await {
            Ok(row) => row.and_then(|r| r.password),
            Err(e) => {
                warn!(error = %e, "could not read the stored MQTT password for a test");
                None
            }
        }
    }
}

impl MqttProbe for MqttProbes {
    fn test<'a>(&'a self, input: &'a MqttInput) -> BoxFuture<'a, MqttTestResult> {
        Box::pin(async move {
            let typed = input
                .password
                .clone()
                .filter(|p| !p.is_empty())
                .map(SecretString::from);
            let password = match typed {
                Some(p) => Some(p),
                None => self.stored_password().await,
            };
            let settings = MqttSettings::from_raw(RawSettings {
                host: input.host.clone(),
                port: input.port,
                tls: input.tls,
                username: input.username.clone(),
                password,
                ..RawSettings::default()
            });
            match mw_output::mqtt::test_connection(&settings).await {
                Ok(()) => MqttTestResult {
                    ok: true,
                    sentence: "Connected.".to_string(),
                },
                Err(trouble) => MqttTestResult {
                    ok: false,
                    sentence: trouble.sentence(&settings.host),
                },
            }
        })
    }

    fn find_home_assistant(&self) -> BoxFuture<'_, FoundHomeAssistant> {
        Box::pin(async move {
            FoundHomeAssistant {
                host: mw_output::mqtt::find_home_assistant(FIND_FOR).await,
            }
        })
    }

    fn status(&self) -> MqttStatusView {
        let v = self.shared.status(Utc::now());
        MqttStatusView {
            light: v.light.as_str().to_string(),
            sentence: v.sentence,
            last_sent: v.last_sent,
        }
    }
}
