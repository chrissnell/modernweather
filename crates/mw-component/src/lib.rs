//! The component model as code: `ComponentSpec`, `Trigger`, `Capability`,
//! `Need`/`Provision`, `Tick`/`OnReading`/`Serve`, `Cx`, the lifecycle states,
//! `ComponentError` -- **and every capability handle trait**.
//!
//! The handle traits live here and their implementations live in the providing crate
//! (docs/service-architecture.md §1.3, rule 1). That is what lets `mw-pipeline` consume
//! `ReadingStore` without depending on `mw-store`, and it is why there is no dependency
//! cycle anywhere in §1.2's table. The binary is the only place a consumer and a provider
//! meet.
//!
//! Forbidden to depend on every concrete component crate: this crate must not know that a
//! station or a database exists.
//!
//! # The shape of the model, in one place
//!
//! ```text
//! plan time (pure)                     run time (the supervisor drives all of it)
//! ----------------                     ------------------------------------------
//! ComponentSpec {                      Waiting { on } -> Starting -> Running { degraded }
//!   id, trigger, requires, provides,     |                              |
//!   identity, config_digest,             |                              +-> Finished
//!   build: Builder  ------------------>  BuildCx -> Box<dyn Tick|OnReading|Serve>
//! }                                                                    |
//!                                                            Failed -> Backoff
//! ```
//!
//! Two things are worth knowing before reading any single module:
//!
//! - **Declaration is separate from construction and comes first** (W2a §1.1). Phase 1 is
//!   pure data derived from configuration; phase 2 is a builder that runs per start
//!   attempt and whose failure is a lifecycle transition rather than a startup abort.
//! - **The vocabulary here is internal and must not reach a screen** (**D-36**).
//!   "Component `aprs:backyard` is Waiting on Capability WindowedView" tells an operator
//!   nothing; W5 §0 owns the translation. What this crate owes the management API in
//!   exchange is *structure*, which is why `State::Waiting` carries the provider and not
//!   just the capability.
//!
//! # Which capability handle traits exist yet
//!
//! `ComponentControl` and `LogControl` (this crate's own surface), `ReadingStream` and
//! `ScheduleStore` (the two the supervisor itself consumes), `Ingress` -- the write end of
//! `ReadingStream` -- both halves of the reading store, published together as [`Store`]
//! and consumed one half each by `writer:timescale` and `window:rollup` -- [`WindowedView`]
//! -- the roll-up's own surface -- [`LatestSnapshot`], which is what makes the `/latest`
//! handler unable to query -- the two methods of `StationRegistry` that admission and the
//! enrich stage need -- and, as of the frozen REST surface, [`ForecastStore`] and
//! [`SnowCache`], beside [`ReadingStore`]'s `span` and `almanac`. [`AlertStore`] arrived
//! with the Aeris components (M6-3), which also gave the first two their write halves and
//! `ReadingStore` its `mean_series`. [`AlmanacCache`] is the thirteenth and the latest: the
//! almanac records had a reader and no writer, so it is a write-only handle beside
//! [`ReadingStore`]'s `almanac` read, and it brought that trait the two argmax queries
//! (`extreme`, `raw_extreme`) nothing had needed before. `ConfigStore`, `ConfigAdmin` and `HttpRoutes` are
//! still absent and arrive with the work items that consume them, because a handle trait is
//! a *query set* and the item that writes the queries is the item that knows them.
//! `StationRegistry` grew its second method that way, and `ReadingStore` grew `latest` for
//! `snapshot:warm` and then `span`/`almanac` for `api:legacy`.
//!
//! What is fixed here is the mechanism every one of them uses: [`CapabilityHandle`]
//! associates a handle type with its capability, and [`BuildCx`] resolves it in `build`.
//! **Once**, for a `Hard` need -- absence there means `Waiting` and there is nothing for the
//! component to decide. A `Soft` need is the declaration that the component degrades in a
//! defined way instead, and for that the handle is read when it is used: [`Deferred`] has
//! why a once-only read makes `Soft` meaningless and which defect it was observed as.

mod body;
mod capability;
mod control;
mod cx;
mod error;
mod id;
mod identity;
mod ingress;
mod peer;
mod routes;
mod schedule;
mod snapshot;
mod spec;
mod state;
mod store;
mod stream;
mod trigger;
mod window;

pub use body::{BoxFuture, BuildFn, Builder, OnReading, ReadingBatch, Serve, Tick};
pub use capability::{
    Access, Arity, Capability, Freshness, Need, ProviderClass, Provision, ProvisionDetail, Strength,
};
pub use control::{ComponentControl, ControlError, Generation, LogControl, LogControlError};
pub use cx::{
    Additive, BuildCx, CapabilityAccess, CapabilityHandle, CapabilityPublisher, CapabilitySlot, Cx,
    Deferred, Published, Publisher,
};
pub use error::{BuildError, ComponentError, Outcome, PlanError};
pub use id::{stable_hash, ComponentId, ComponentIdError, Fnv1a};
pub use identity::{
    Cardinality, Continuity, IdentityProblem, IdentityShape, IdentitySource, Initiation,
};
pub use ingress::{
    AcceptError, Accepted, AdmitError, Admitted, FrameMeta, Ingress, Reject, StationMeta,
    StationProjection, StationRegistry,
};
pub use peer::{
    Enrolled, Enrolment, PeerAuth, PeerEntry, PeerName, PeerRegistry, PeerStation, PeerWriteError,
};
pub use routes::{
    Match, Methods, RouteEntry, RouteManifest, RouteProvider, Scope, Upload, UploadEndpoint,
    UploadReply, UploadStatus,
};
pub use schedule::{OccurrenceKey, OccurrenceRecord, ScheduleStore, ScheduleStoreError};
pub use snapshot::{
    ETag, Encoding, LatestSnapshot, Payload, PayloadRev, RenderError, Snapshot, SnapshotKey,
    SnapshotRender, SnapshotSource, SnapshotTable, Staleness, WebsiteView,
};
pub use spec::{ComponentSpec, ConfigDigest, SpecFingerprint, DEFAULT_GRACE};
pub use state::{ComponentStatus, Counters, ScheduleState, State, WaitingOn};
pub use store::{
    Alert, AlertReader, AlertStore, AlmanacCache, AlmanacQuery, AlmanacRecord, Bucket, BucketLevel,
    BucketQuery, Bucketed, DepthEstimate, EventClass, ExtremeBucket, ExtremeQuery, Extremum,
    Forecast, ForecastQuery, ForecastStore, LatestQuery, MeanBucket, MeanSeriesQuery, Partial,
    Piece, Range, RangeBucket, RangeQuery, RawExtreme, RawExtremeQuery, ReadingSink, ReadingStore,
    SeriesQuery, SnowCache, SnowEvent, SnowIncrement, SnowPatch, SnowTotals, Span, SpanBucket,
    SpanColumn, SpanQuery, Store, StoreError, Stored, TotalsQuery, WalkCheckpoint,
};
pub use stream::{ReadingStream, ReadingSubscription, StreamError};
pub use trigger::{
    BodyKind, CronProblem, CronSpec, FirstRun, LocalTime, Misfire, Phase, ReadingFilter,
    ReadingPolicy, StationSet, Trigger, TzSource, Zone, ZoneError,
};
pub use window::{Declaration, Resolved, WindowError, WindowedView};
