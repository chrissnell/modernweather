//! `db:postgres` — the component that owns the weather pool (W2a §4.1, Decision 34).
//!
//! # Why this is a component and not three lines in `main`
//!
//! It is **split from `writer:timescale`**, and W2a §4.1 says why: "pool availability is
//! then independent of write throughput, so what the uploaders wait on is *is the database
//! reachable*, not *is the writer keeping up*". That split is the structural half of the
//! **D-27** fix — in the Go tree, `ValidateTimescaleDBConfig` runs inside four
//! constructors, so PWS, Weather Underground and the snow cache **fail to construct** when
//! the database is down and stay dead until the process restarts.
//!
//! # Readiness is explicit and distinct from `Running` (W2a Decision 22)
//!
//! This component is `Running` from the moment its task starts, and the capability is
//! usable only once the probe has succeeded and the handle is published. A consumer with a
//! hard need sits in `Waiting { on: ReadingStore, provider: db:postgres }` until then,
//! which is a sentence an operator can act on, and goes back to it if the handle is
//! revoked.
//!
//! # The constraint this item was handed, and why it is not redundant
//!
//! **D-62**'s version assertion runs twice. The boot sequence asserts it after the SQLite
//! pool opens and before `plan()` (`modernweather::boot`), and may legitimately **skip**
//! it: a server that is unreachable or slow is logged and started past, because refusing
//! to boot because TimescaleDB is down is the failure **D-27** rejects. That carve-out is
//! only safe while something re-asserts, and this is the item that owns the pool — so the
//! assertion happens again here, on this pool's own first connection, and this time a
//! server that is too old is a `Failed` component rather than a warning.
//!
//! The two halves are the same comparison, [`crate::version::check`], over the same three
//! facts, because the figures live in one place and `ci/sql/assert-timescaledb-version.sql`
//! is read by that module's own tests so the two halves of **D-42** cannot drift.

use std::sync::Arc;
use std::time::Duration;

use mw_component::{
    AlertReader, AlertStore, AlmanacCache, Builder, Capability, ComponentError, ComponentId,
    ComponentSpec, Cx, ForecastStore, Provision, Publisher, Serve, SnowCache, StationRegistry,
    Store, Trigger,
};
use mw_types::{Class, Classify, DisplayChain};
use secrecy::ExposeSecret as _;
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use tracing::{error, info, warn};

use crate::coverage;
use crate::frozen::FrozenReads;
use crate::schema::{self, SchemaError};
use crate::store::TimescaleStore;
use crate::version::{self, VersionError};

/// The component's id. A constant because three other places name it: the spec, the log
/// lines, and `writer:timescale`'s `Waiting { provider }`.
pub const ID: &str = "db:postgres";

/// How many connections the pool holds.
///
/// Four, against the four things that will hold one concurrently once the read path lands:
/// the writer's batch transaction, `window:rollup`'s minute query, `snapshot:warm`'s seed
/// and one `/span`. Not a round number chosen for comfort — the measured load is ~4
/// stations at 0.5 Hz and the writer's statement is one round trip, so a pool sized for
/// throughput would be sized for a load this system does not have. An idle connection
/// against TimescaleDB is a backend process.
const POOL_SIZE: u32 = 4;

/// How long a connection attempt may take before it is a failure to retry.
///
/// Matched to the boot sequence's `PROBE_DEADLINE` for the same reason it exists: a
/// blackholed address answers only when the kernel gives up, which is minutes, and a
/// component parked in `Starting` for minutes is indistinguishable from one that is hung.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// How often the pool is probed once it is published.
const PROBE_INTERVAL: Duration = Duration::from_secs(10);

/// How many consecutive probe failures end this component (and therefore withdraw the
/// handle).
///
/// W2a §3.4: a capability is revoked when it is **genuinely unusable** — "a dead connection
/// pool, not a single failed query". Three at ten seconds is half a minute of silence,
/// which is longer than a PostgreSQL restart takes and shorter than the uploaders' own
/// periods, so a server bounce does not move every consumer through `Waiting` and back.
const FAILURES_BEFORE_REVOKE: u32 = 3;

/// Declare `db:postgres`.
///
/// `url` is the configured connection string, which carries a password and is therefore a
/// `SecretString` from the moment it is read (**D-33**). The registry handle travels the
/// same way `mw_station`'s ingress does — through the registrar rather than off the
/// capability bus — because `config:sqlite` has no work item and the binary owns the
/// snapshot as a root resource (`crate::registry`'s module documentation has the whole of
/// that note).
///
/// `configured` is `config.stations` reduced to the three fields [`crate::coverage`] needs,
/// and it travels as data rather than through `registry` for the reason that module gives:
/// a [`StationRegistry`] is keyed for *resolution* and has no enumeration to borrow. It is
/// a snapshot of configuration exactly as `url` is, so it belongs in the closure beside it.
///
/// **It is not in the digest, and the reason is not "so a station change does not restart
/// the pool".** It would not have that effect: `modernweather::boot`'s `shared_fingerprint`
/// covers every station's key, `enabled`, transport and coordinates, and `boot::stamp`
/// folds that epoch into *every* spec's digest -- so adding, re-keying or disabling a
/// station restarts this component already. What the exclusion actually decides is the one
/// column the fingerprint deliberately leaves out: `config.stations.name`, kept out so that
/// a rename does not restart the whole plan. So a display-name-only rename leaves a running
/// pool reporting the previous name in a coverage warning until something else re-plans it.
/// That is the right trade in that direction -- a plan restart is every component, and this
/// is a word in a diagnostic -- and it is stated rather than left to be rediscovered.
pub fn spec(
    url: secrecy::SecretString,
    registry: Arc<dyn StationRegistry>,
    configured: Vec<coverage::Configured>,
) -> Result<ComponentSpec, mw_component::ComponentIdError> {
    let id = ComponentId::new(ID)?;
    // Before the closure takes the URL, because the closure takes it.
    let digest = mw_component::ConfigDigest::of(url_digest_input(&url));
    Ok(ComponentSpec::new(
        id,
        Trigger::Service,
        Builder::serve(move |cx| {
            let url = url.clone();
            let registry = Arc::clone(&registry);
            let configured = configured.clone();
            async move {
                let publisher = cx.publisher::<Arc<dyn Store>>()?;
                let forecasts = cx.publisher::<Arc<dyn ForecastStore>>()?;
                let alerts = cx.publisher::<Arc<dyn AlertStore>>()?;
                let alert_reader = cx.publisher::<Arc<dyn AlertReader>>()?;
                let snow = cx.publisher::<Arc<dyn SnowCache>>()?;
                let almanac = cx.publisher::<Arc<dyn AlmanacCache>>()?;
                Ok(Pool {
                    url,
                    registry,
                    configured,
                    publisher,
                    forecasts,
                    alerts,
                    alert_reader,
                    snow,
                    almanac,
                })
            }
        }),
    )
    // No needs at all: W2a §4.1's table gives `db:postgres` none, which is what makes it a
    // root of the ordering graph and therefore unable to participate in a cycle.
    // Six capabilities, one pool. W2a §4.1's table gives `db:postgres` `ReadingStore`;
    // §2.1 gives `ForecastStore`, `AlertStore` and `SnowCache` the same provider, and
    // `AlmanacCache` -- the write half of the one precomputed cache W2a named and left
    // unowned (`docs/reconciliation.md` **A-M7-6-1**) -- belongs here for the same reason
    // the other three do. The fourth of the five used to be absent, because `/alerts` is
    // not carried forward (**D-69**)
    // and a capability with no consumer is a handle trait nobody has checked against a
    // query. M6-3 gives it one: `docs/reconciliation.md` **A-M6-3-1** keeps the endpoint
    // retired and builds the two components that WRITE alerts, so the trait now has the
    // query set its two callers need and nothing else. `AlertReader` is the weather page's
    // read of the alerts the fourth one writes.
    //
    // Publishing them from one component rather than three is not a convenience: the
    // probe loop below is what decides whether the pool is usable, and a second component
    // over the same URL would be a second answer to that -- which is exactly the split
    // W2a §4.1 made between `db:postgres` and `writer:timescale` and for the same reason.
    .provides([
        Provision::of(Capability::ReadingStore),
        Provision::of(Capability::ForecastStore),
        Provision::of(Capability::AlertStore),
        Provision::of(Capability::AlertReader),
        Provision::of(Capability::SnowCache),
        Provision::of(Capability::AlmanacCache),
    ])
    // The URL is the only configuration this component closes over, so it is the whole of
    // the digest: a re-plan after the operator points the daemon at another server
    // restarts it, and a re-plan that changed something else does not.
    .config_digest(digest)
    // Longer than the default 10 s, because a stop must not interrupt the writer's
    // in-flight transaction (§3.6 names `writer:timescale` and the uplink as the two that
    // need more). The pool is closed on the way out, and closing it while a consumer still
    // holds a connection is what this grace buys time to avoid.
    .grace(Duration::from_secs(15)))
}

/// What goes into the spec's [`mw_component::ConfigDigest`].
///
/// A separate function with a name, because the obvious thing — hashing the `SecretString`
/// — does not compile and should not: `secrecy` deliberately implements neither `Hash` nor
/// `PartialEq` (**D-33**) so that a credential cannot be compared in non-constant time by
/// accident. The digest is compared within one process by the plan diff, never logged and
/// never persisted, which is what makes exposing the secret to the hasher the right trade
/// rather than a leak.
fn url_digest_input(url: &secrecy::SecretString) -> &str {
    url.expose_secret()
}

/// The body: the pool, and the publish/revoke loop over it.
struct Pool {
    url: secrecy::SecretString,
    registry: Arc<dyn StationRegistry>,
    configured: Vec<coverage::Configured>,
    publisher: Publisher<Arc<dyn Store>>,
    forecasts: Publisher<Arc<dyn ForecastStore>>,
    alerts: Publisher<Arc<dyn AlertStore>>,
    alert_reader: Publisher<Arc<dyn AlertReader>>,
    snow: Publisher<Arc<dyn SnowCache>>,
    almanac: Publisher<Arc<dyn AlmanacCache>>,
}

impl std::fmt::Debug for Pool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pool").finish_non_exhaustive()
    }
}

impl Serve for Pool {
    fn serve(
        self: Box<Self>,
        cx: Cx,
    ) -> mw_component::BoxFuture<'static, Result<(), ComponentError>> {
        Box::pin(self.run(cx))
    }
}

impl Pool {
    async fn run(self: Box<Self>, cx: Cx) -> Result<(), ComponentError> {
        // Connect, assert the version, publish. A connection failure here is the ordinary
        // case on a reboot and is retried by the supervisor's backoff; a version failure
        // is retried too, because W2a **Decision 30** forbids permanent give-up -- see
        // `connect`.
        let pool = match self.connect(&cx).await {
            Ok(pool) => pool,
            Err(outcome) => return outcome,
        };

        let store = match TimescaleStore::new(pool.clone(), Arc::clone(&self.registry)) {
            Ok(store) => store,
            Err(e) => {
                pool.close().await;
                // A build/registry disagreement, not a database problem. The next attempt
                // binds the same columns, so this is a component that will keep failing
                // with the column named in `last_error` -- which is the visible state
                // Decision 30 asks for instead of a give-up.
                return Err(ComponentError::tick("build the batch writer", e));
            }
        };
        info!(
            write_columns = store.write_columns(),
            read_columns = store.read_columns(),
            pool = POOL_SIZE,
            "the weather database is usable"
        );
        self.publisher.publish(Arc::new(store) as Arc<dyn Store>);
        // The four tables beside the aggregates, over the same pool and published in the
        // same breath: a consumer that resolved one and not the other would degrade an
        // endpoint for a reason that is not about the database.
        let (forecasts, alerts, alert_reader, snow, almanac) =
            Arc::new(FrozenReads::new(pool.clone())).handles();
        self.forecasts.publish(forecasts);
        self.alerts.publish(alerts);
        self.alert_reader.publish(alert_reader);
        self.snow.publish(snow);
        self.almanac.publish(almanac);

        // The probe loop. W2a §3.4's worked example is explicit about where this ends:
        // `db:postgres` "probe fails -> revokes ReadingStore ... -> **Failed -> Backoff**",
        // while its dependents go only to `Waiting`. So a database that stops answering
        // ends this body with an error rather than parking it in `Running` with the handle
        // withdrawn.
        //
        // **That is not a violation of D-27**, and the asymmetry is the reason: a `Failed`
        // component does not cascade (§3.4's heading is "What `Failed` does to dependents:
        // nothing, by default"). `writer:timescale` and `window:rollup` sit in
        // `Waiting { on: ReadingStore }` and resume on their own; the frozen routes keep
        // serving from the snapshot. What ending the body buys is everything a parked loop
        // cannot have: `mw_component_state{state="backoff"}` instead of a `running` gauge
        // that is lying, `last_error` carrying the cause, `restart_total` moving, and --
        // because the next start runs `connect` again -- a **re-assertion of D-62 against
        // whatever is answering now**, which matters when a URL behind DNS or an HA
        // failover comes back as a different server.
        //
        // The handle is withdrawn without an explicit revoke here:
        // `mw_supervisor::Supervisor::on_exit` calls `bus.revoke_all` before it decides
        // what to do about the exit, "so a consumer is not left holding a handle to a dead
        // provider".
        let mut failures = 0u32;
        loop {
            // The one await a `Service` owns inside its own loop, which A-W6-1 makes
            // explicitly not a second clock: the supervisor owns *when this component
            // runs*, not what it waits on while running.
            tokio::select! {
                () = cx.cancelled() => break,
                () = tokio::time::sleep(PROBE_INTERVAL) => {}
            }
            match sqlx::query("SELECT 1").execute(&pool).await {
                Ok(_) => failures = 0,
                Err(e) => {
                    failures += 1;
                    if failures >= FAILURES_BEFORE_REVOKE {
                        error!(
                            err = %DisplayChain(&e),
                            failures,
                            "the weather database has not answered {failures} probes, so \
                             this component fails and its store handle is withdrawn (W2a \
                             §3.4). Readings keep spooling and nothing is lost; \
                             writer:timescale moves to Waiting and resumes on its own.",
                        );
                        // **Revoke before closing, the same order the cancel path takes
                        // below and for the same reason.** Closing first and leaving
                        // `revoke_all` to the supervisor's `on_exit` left a window in which
                        // `Deferred::load()` still handed out a closed pool, so `/span`,
                        // `/snow` and `/forecast` answered their `500` instead of the
                        // degraded response the absent handle produces -- deterministically
                        // rather than by timing. §3.6's "a consumer must never observe a
                        // revoked capability" is the supervisor's ordering; this is the half
                        // this component owes it, and it owes it on both exits.
                        self.publisher.revoke();
                        self.forecasts.revoke();
                        self.alerts.revoke();
                        self.alert_reader.revoke();
                        self.snow.revoke();
                        self.almanac.revoke();
                        pool.close().await;
                        return Err(ComponentError::tick(
                            "keep the weather database pool usable",
                            mw_component::StoreError::unavailable(e),
                        ));
                    }
                    // Not yet: §3.4 is explicit that a capability is revoked only when it
                    // is "genuinely unusable -- a dead connection pool, not a single
                    // failed query". Logged, because the alternative is a database that
                    // has been intermittent for an hour with nothing anywhere saying so.
                    warn!(
                        err = %DisplayChain(&e),
                        failures,
                        "a weather database probe failed"
                    );
                }
            }
        }

        // Cancelled. Revoke before closing, so no consumer can hold a connection from a
        // pool that is going away. The supervisor's own `revoke_all` runs on a stop too,
        // but it cannot order itself before `pool.close()` -- §3.6's "a consumer must
        // never observe a revoked capability" is the supervisor's ordering, and this is
        // the half this component owes it.
        self.publisher.revoke();
        self.forecasts.revoke();
        self.alerts.revoke();
        self.alert_reader.revoke();
        self.snow.revoke();
        self.almanac.revoke();
        pool.close().await;
        info!("the weather database pool is closed");
        Ok(())
    }

    /// Open the pool, re-assert **D-62** on its first connection, and bring the weather
    /// schema up to date (**D-8**) before the pool is returned.
    ///
    /// `Err` carries the outcome to return: a version that is wrong is a component error,
    /// and so is a connection that could not be made.
    ///
    /// **Both are `ComponentError::tick`, and that is deliberate rather than lazy.**
    /// `Tick`'s own class is `Retryable`, so the supervisor records `Failed` and schedules
    /// `Backoff` for a server that is too old exactly as it does for one that is down —
    /// and W2a **Decision 30** forbids permanent give-up, so that is the right answer: a
    /// component that gave up on PostgreSQL 15 would have to be restarted by hand after
    /// the operator upgraded the server. What distinguishes the two for the person reading
    /// the log is the cause chain and `mw_store::version`'s own `Classify`, which is why
    /// the `VersionError` is carried rather than flattened into a string.
    async fn connect(&self, cx: &Cx) -> Result<PgPool, Result<(), ComponentError>> {
        let connecting = PgPoolOptions::new()
            .max_connections(POOL_SIZE)
            .acquire_timeout(CONNECT_TIMEOUT)
            .connect(self.url.expose_secret());
        let pool = tokio::select! {
            () = cx.cancelled() => return Err(Ok(())),
            pool = connecting => pool,
        };
        let pool = match pool {
            Ok(pool) => pool,
            Err(e) => {
                let failed = version::VersionError::Unreachable {
                    redacted: version::redact(self.url.expose_secret()),
                    source: e,
                };
                // Logged here, not left to the supervisor: it logs a state transition at
                // `debug!`, so a database that is simply not there produced **no log line
                // at all** from this component -- measured, over forty seconds and two
                // restarts. This is the most ordinary failure there is and the one an
                // operator is most likely to be looking for. The dedupe layer throttles
                // the repeat (§5.6), so a backoff loop does not fill the log.
                warn!(
                    err = %DisplayChain(&failed),
                    class = mw_types::Class::RETRYABLE.as_str(),
                    "the weather database could not be reached; this component will retry \
                     and nothing stops ingesting (D-27)"
                );
                return Err(Err(ComponentError::tick(
                    "connect to the weather database",
                    failed,
                )));
            }
        };
        if let Err(e) = self.assert_version(&pool).await {
            pool.close().await;
            return Err(Err(ComponentError::tick(
                "assert the weather database version (D-62)",
                e,
            )));
        }
        // After the version assertion, so a server that is too old gets that error rather
        // than a failed migration; before the pool is returned, so nothing writes into
        // tables that do not exist yet (docs/database-provisioning.md §3.1).
        let migrated = tokio::select! {
            () = cx.cancelled() => {
                // The migration in flight never commits: closing the pool ends the sessions,
                // and the server rolls it back and releases the advisory lock when the
                // statement it is running ends, so a restart may wait on that lock.
                pool.close().await;
                return Err(Ok(()));
            }
            migrated = self.apply_schema(&pool) => migrated,
        };
        if let Err(e) = migrated {
            pool.close().await;
            return Err(Err(ComponentError::tick(
                "apply the weather database migrations (D-8)",
                e,
            )));
        }
        self.report_coverage(&pool).await;
        Ok(pool)
    }

    /// Say whether the configured station keys and the recorded ones are the same set.
    ///
    /// **Here because here is the first moment both facts exist.** The configuration is
    /// read before `plan()` and the database may legitimately be unreachable then (**D-27**),
    /// so the boot sequence cannot do this; the first usable connection can, and it is
    /// already where the version assertion's second half lives for precisely that reason.
    ///
    /// Returns nothing and fails at nothing. [`crate::coverage`]'s closing section has the
    /// argument for warning rather than refusing; what matters at this call site is the
    /// weaker claim that a check which has never found anything must not be able to stop a
    /// daemon, so a query failure here is a line in the log and not a `Failed` component.
    async fn report_coverage(&self, pool: &PgPool) {
        let mut conn = match pool.acquire().await {
            Ok(conn) => conn,
            Err(e) => {
                // One line, at debug: the pool was usable a moment ago, this is a
                // diagnostic rather than a dependency, and the probe loop below is what
                // reports a pool that has genuinely stopped answering.
                tracing::debug!(err = %e, "the station-key coverage check could not acquire \
                                           a connection; it is a diagnostic and is skipped");
                return;
            }
        };
        let recorded = match coverage::recorded(&mut conn).await {
            Ok(recorded) => recorded,
            Err(e) => {
                tracing::debug!(err = %e, "the station-key coverage check could not read \
                                           the `stations` projection; it is skipped");
                return;
            }
        };
        for problem in coverage::problems(&self.configured, &recorded) {
            // One line per problem, each naming its key, exactly as the registry's secret
            // problems are reported at startup: a station whose history is addressed by
            // another key is working correctly and is invisible to every counter, so the
            // only thing that will ever say so is a sentence.
            // `station` is not decoration: `mw_obs::dedupe` keys repetition control on the
            // callsite, the level and that field, so without it every problem shares one
            // bucket and the policy's burst of three is the most that ever reaches the
            // log. `CoverageProblem::station` has the measurement.
            warn!(
                station = %problem.station(),
                problem = %problem,
                "a configured station key and the history in the weather database do not \
                 line up"
            );
        }
    }

    /// **D-62**, on this pool's own connection.
    async fn assert_version(&self, pool: &PgPool) -> Result<(), VersionError> {
        let mut conn = pool.acquire().await.map_err(|source| {
            // An acquire failure here is the connection and not the statement, which is
            // the distinction `VersionError`'s `Classify` reads.
            VersionError::Unreachable {
                redacted: version::redact(self.url.expose_secret()),
                source,
            }
        })?;
        let observed = version::observe(&mut conn).await?;
        let toolkit = match version::check(&observed) {
            Ok(toolkit) => toolkit,
            Err(e) => {
                // Logged here as well as returned, because the boot sequence's assertion
                // is allowed to have been skipped -- so for a server that was down at
                // startup this is the *first* place the operator is told, and the message
                // is the whole value of the assertion.
                if e.class() == Class::Fatal {
                    error!(
                        err = %DisplayChain(&e),
                        "the weather database is not one this build can use. The startup \
                         assertion (D-62) is allowed to be skipped for a server that did \
                         not answer in time (D-27), which is why this check exists here \
                         as well -- and why this is the first message about it."
                    );
                }
                return Err(e);
            }
        };
        if !toolkit {
            warn!("timescaledb_toolkit is not installed; stats_agg and rollup are unavailable");
        }
        info!(server = %observed, "database version asserted on the pool's own connection");
        Ok(())
    }

    /// **D-8**: bring the weather schema up to date from the migrations this build embeds.
    ///
    /// Logged here as well as returned: the supervisor logs state transitions at `debug!`,
    /// and a refused database is something the operator has to act on.
    async fn apply_schema(&self, pool: &PgPool) -> Result<(), SchemaError> {
        match schema::migrate(pool).await {
            Ok(applied) => {
                info!(
                    applied = applied.len(),
                    migrations = schema::WEATHER_MIGRATOR.iter().count(),
                    "the weather database schema is current"
                );
                Ok(())
            }
            Err(e) => {
                error!(
                    err = %DisplayChain(&e),
                    class = e.class().as_str(),
                    "the weather database schema could not be brought up to date; this \
                     component will retry, and readings keep spooling (D-27)"
                );
                Err(e)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use mw_component::{CapabilityAccess, CapabilityPublisher};
    use std::any::Any;
    use std::sync::Mutex;

    /// A capability bus that records rather than routing, so the publish/revoke half of
    /// this component is assertable without a supervisor.
    #[derive(Debug, Default)]
    struct RecordingBus(Mutex<Vec<(Capability, bool)>>);

    impl CapabilityPublisher for RecordingBus {
        fn publish(
            &self,
            _provider: &ComponentId,
            capability: Capability,
            _handle: Arc<dyn Any + Send + Sync>,
        ) {
            self.0
                .lock()
                .expect("not poisoned")
                .push((capability, true));
        }

        fn revoke(&self, _provider: &ComponentId, capability: Capability) {
            self.0
                .lock()
                .expect("not poisoned")
                .push((capability, false));
        }
    }

    /// The component's body, built the way the supervisor builds it.
    fn body(url: &str, cancelled: bool) -> (Box<Pool>, Arc<RecordingBus>, Cx) {
        let bus = Arc::new(RecordingBus::default());
        let token = tokio_util::sync::CancellationToken::new();
        if cancelled {
            token.cancel();
        }
        let (_tx, rx) = tokio::sync::watch::channel(mw_component::Generation::ZERO);
        let cx = Cx::new(
            ComponentId::new(ID).expect("valid"),
            token,
            mw_component::Generation::ZERO,
            rx,
        );
        let access = CapabilityAccess::new(
            Arc::from(Vec::<mw_component::Need>::new()),
            Arc::from(vec![
                Capability::ReadingStore,
                Capability::ForecastStore,
                Capability::AlertStore,
                Capability::AlertReader,
                Capability::SnowCache,
                Capability::AlmanacCache,
            ]),
            Vec::new(),
            Arc::clone(&bus) as Arc<dyn CapabilityPublisher>,
        );
        let build = mw_component::BuildCx::new(cx.clone(), access);
        let publisher = build
            .publisher::<Arc<dyn Store>>()
            .expect("the spec declares this provision");
        let forecasts = build
            .publisher::<Arc<dyn ForecastStore>>()
            .expect("the spec declares this provision");
        let alerts = build
            .publisher::<Arc<dyn AlertStore>>()
            .expect("the spec declares this provision");
        let alert_reader = build
            .publisher::<Arc<dyn AlertReader>>()
            .expect("the spec declares this provision");
        let snow = build
            .publisher::<Arc<dyn SnowCache>>()
            .expect("the spec declares this provision");
        let almanac = build
            .publisher::<Arc<dyn AlmanacCache>>()
            .expect("the spec declares this provision");
        (
            Box::new(Pool {
                url: secrecy::SecretString::from(url.to_string()),
                registry: Arc::new(crate::ConfigRegistry::new(
                    crate::RegistrySnapshot::default(),
                )),
                // Nothing configured: the tests here never reach a database, so the
                // coverage check has nothing to say and no connection to say it over.
                configured: Vec::new(),
                publisher,
                forecasts,
                alerts,
                alert_reader,
                snow,
                almanac,
            }),
            bus,
            cx,
        )
    }

    /// **The password never reaches the message** (**D-33**), and an unreachable server is
    /// `Retryable` rather than `Fatal` (**D-27**) — a reboot is the ordinary case and the
    /// supervisor's backoff is the retry.
    ///
    /// Port 1 is refused immediately on every platform this builds for, so this is a unit
    /// test rather than a timeout.
    #[tokio::test]
    async fn an_unreachable_server_is_retryable_and_its_url_is_redacted() {
        let (pool, bus, cx) = body("postgresql://mw:hunter2@127.0.0.1:1/weather", false);
        let e = pool
            .serve(cx)
            .await
            .expect_err("nothing is listening on port 1");
        let chain = DisplayChain(&e).to_string();
        assert!(
            chain.contains("connect to the weather database"),
            "the action is named (§5.9): {chain}"
        );
        assert!(chain.contains("127.0.0.1:1"), "{chain}");
        assert!(
            !chain.contains("hunter2"),
            "the configured URL carries a password and this message is logged: {chain}"
        );
        // `Retryable`, which is **D-27**: a reboot is the ordinary case and the
        // supervisor's backoff is the retry. Worth asserting even though it changes
        // nothing the supervisor does today -- `ComponentError::tick` is unconditionally
        // `Retryable` and `task::interpret` branches only on `Ignorable` -- because the
        // class is what the log line carries and what the future `tower` stack will read.
        assert_eq!(e.class(), mw_types::Class::RETRYABLE);
        assert!(
            bus.0.lock().expect("not poisoned").is_empty(),
            "nothing was published, so a consumer stays in Waiting rather than being \
             handed a pool that does not work"
        );
    }

    /// A stop during startup is an ordered exit, not a failure: the component returns
    /// `Ok` and publishes nothing. The supervisor cancels in reverse topological order and
    /// a `Failed` here would put a spurious failure in the last thing an operator reads
    /// (§3.6).
    #[tokio::test]
    async fn a_cancelled_start_publishes_nothing_and_returns_ok() {
        // An address that would take the kernel minutes to give up on, so the test is
        // asserting the cancellation arm and not a race with a refusal.
        let (pool, bus, cx) = body("postgresql://mw@192.0.2.1:5432/weather", true);
        pool.serve(cx)
            .await
            .expect("a cancelled start is not a failure");
        assert!(bus.0.lock().expect("not poisoned").is_empty());
    }

    #[test]
    fn the_spec_provides_the_store_and_requires_nothing() {
        let spec = spec(
            secrecy::SecretString::from("postgresql://localhost/mw".to_string()),
            Arc::new(crate::ConfigRegistry::new(
                crate::RegistrySnapshot::default(),
            )),
            Vec::new(),
        )
        .expect("`db:postgres` is a valid component id");
        assert_eq!(spec.id.as_str(), ID);
        assert!(spec.requires.is_empty(), "a root of the ordering graph");
        assert_eq!(
            spec.provides,
            vec![
                Provision::of(Capability::ReadingStore),
                Provision::of(Capability::ForecastStore),
                Provision::of(Capability::AlertStore),
                Provision::of(Capability::AlertReader),
                Provision::of(Capability::SnowCache),
                Provision::of(Capability::AlmanacCache),
            ],
            "the four of W2a §4.1's plus AlmanacCache. AlertStore arrived with M6-3, whose \
             aeris:alerts:* components write it -- the endpoint stays retired (D-69, \
             A-M6-3-1). AlmanacCache arrived with almanac:records, the component W2a \
             described the cache for and never declared (A-M7-6-1). AlertReader arrived with the \
             weather page's alert pills."
        );
        assert!(matches!(spec.trigger, Trigger::Service));
        assert!(
            spec.grace > mw_component::DEFAULT_GRACE,
            "§3.6: the writer's in-flight transaction needs more than the default"
        );
    }

    /// The digest is what makes a re-plan restart this component when the operator points
    /// it at a different server, and not otherwise.
    #[test]
    fn the_digest_follows_the_configured_url() {
        let of = |url: &str, configured: Vec<coverage::Configured>| {
            spec(
                secrecy::SecretString::from(url.to_string()),
                Arc::new(crate::ConfigRegistry::new(
                    crate::RegistrySnapshot::default(),
                )),
                configured,
            )
            .expect("valid")
            .config_digest
        };
        assert_eq!(
            of("postgresql://a/mw", Vec::new()),
            of("postgresql://a/mw", Vec::new())
        );
        assert_ne!(
            of("postgresql://a/mw", Vec::new()),
            of("postgresql://b/mw", Vec::new())
        );
        // The station list is carried for the coverage check and is deliberately NOT in
        // this digest. `spec`'s own documentation has the whole of why, and the part worth
        // an assertion is that it is genuinely absent: a key, a name or an `enabled` flag
        // changing here moves nothing. What restarts the pool on a real station change is
        // `boot::stamp` folding the shared epoch in afterwards, which is a different
        // digest and a different test.
        assert_eq!(
            of("postgresql://a/mw", Vec::new()),
            of(
                "postgresql://a/mw",
                vec![coverage::Configured {
                    station: mw_types::StationKey::new("csi"),
                    name: "CSI".to_owned(),
                    collecting: true,
                }]
            ),
            "the configured stations are not part of this spec's digest"
        );
    }
}
