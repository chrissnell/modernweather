# Serve `/metrics` on the Management Port Only — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Stop serving `/metrics` on the public website (it answers 404 there, whatever host or tunnel is in front) and serve it on the management port instead, without a login. Add a `/healthz` page on the public port for the pod's health checks, which currently use `/metrics`. Then add a chart option that tags the pod so Prometheus finds and collects it on its own.

**Architecture:** Today `boot::build_route_tables` puts `mw_http::metrics_table(...)` into the public route tables every time the config is planned. After this change, `/metrics` is a plain `axum` route that `boot::run` merges into the management router *after* `mw_api_mgmt::router` has wrapped its API in the login guard. A route merged after `.layer(...)` is not covered by that layer, so the endpoint stays outside the login check. The scrape closure still gets rebuilt on every plan, because it captures the snapshot state and the collector slot, and those change when the config is saved. It is published into a `LiveMetrics` slot that lives in `Slots`, so it survives re-plans and is swapped at the same moment as the route tables. The management route reads from that slot.

**Tech Stack:** Rust (axum 0.8, tokio), Helm 3.

**Branch / worktree:** `fix/metrics-on-management-port` at `.claude/worktrees/metrics-mgmt-port` (already created from `origin/main`). All commands run from that directory.

---

## The deliberate choice: `/metrics` sits outside the login check

The management API's guard (`crates/mw-api-mgmt/src/guard.rs`, `enforce`) refuses any request without a session, apart from three auth routes. Prometheus can't sign in, so `/metrics` goes **outside** the guard, the same way the UI bundle already does (see the comment in `mw_api_mgmt::router`). That's acceptable for two reasons:

- The management port binds `127.0.0.1` until an administrator account exists. After that it binds whatever `listener.management_listen_addr` says. It's a LAN surface, not an internet one (W5 §3.4).
- The payload is the same Prometheus numbers that are public today. The change makes them *less* exposed, not more.

This is written down as a comment at the merge site (Task 3) so nobody later "fixes" it by moving the route behind the guard.

## Things the executor must know

1. **The chart's probes hit `/metrics` on the `http` port** (`packaging/helm/modernweather/values.yaml:175-194`). Once the daemon change ships, those probes get 404 and the pod is killed. They can't move to the management port either, because that port listens only on loopback until the instance is claimed. `tcpSocket` probes are not enough: the kernel completes a TCP connect from the listen backlog, so a wedged daemon would still pass the liveness probe. So the public listener gets its own `/healthz` route (decided 2026-12-05). It takes the slot `/metrics` leaves: a `Scope::Any` table owned by `http:listener`, the shape that already answered the kubelet's `Host: <pod-ip>`. It replies `ok` from the listener and checks nothing else, because a probe that failed on a down database would restart a daemon that is correctly waiting for one. Task 6 points all three probes at it.
2. **Prometheus can only reach the management port after it binds `0.0.0.0`.** On a claimed install that means `listener.management_listen_addr = 0.0.0.0` (the user's cluster already has it, which is why `http://10.50.0.225/metrics` works). The chart README says so (Task 7).
3. **If a management TLS certificate is configured, the scrape scheme is `https`.** The chart value `metrics.scheme` covers that.
4. **Linux vs macOS tests:** see the `docker-linux-builds` memory. A test that fails only on macOS must be checked in the Linux Docker build before it is put down to the platform.

## File map

| File | Change |
|---|---|
| `crates/mw-http/src/lib.rs` | Replace `metrics_table` (a `RouteTable`) with `metrics_router` (a plain `Router`). Add `health_table` (`/healthz`, owned by the listener). Update module docs and the unit tests. |
| `crates/mw-http/tests/listener.rs`, `crates/mw-http/tests/tls.rs` | These used `metrics_table` only because it was a handy always-there table. Swap in a local `/probe` table. |
| `crates/mw-http/src/component.rs`, `crates/mw-http/src/mount.rs` | Doc comments that say "`/metrics` is on the one listener". |
| `crates/modernweather/src/scrape.rs` (new) | `LiveMetrics` slot, and `with_metrics(mgmt_router, live)`, which merges the route outside the guard. |
| `crates/modernweather/src/main.rs` | `mod scrape;` |
| `crates/modernweather/src/boot.rs` | Mount `/healthz` instead of `/metrics` on the public tables. Carry the scrape closure in `Mounted`. Add `Slots::metrics`, publish it at boot, and merge into the management router. Reword the `http:listener` owner filter's comments. |
| `crates/modernweather/src/admin.rs` | Publish the new scrape closure after a commit. |
| `crates/modernweather/Cargo.toml` | `tower` dev-dependency for `oneshot`. |
| `crates/modernweather/tests/boot.rs` | Public `/metrics` → 404. Public `/healthz` → 200. Management `/metrics` → 200. |
| `packaging/helm/modernweather/values.yaml`, `templates/deployment.yaml`, `README.md` | `metrics.*` values, pod annotations, probes on `/healthz`. |
| `ci/helm/render.sh` | Render checks for the annotations and probes. |
| `docs/service-architecture.md` | §5.10's one-line decision. |

---

### Task 1: `mw-http` — `metrics_router` replaces `metrics_table`

**Files:**
- Modify: `crates/mw-http/src/lib.rs` (module docs ~lines 23-35, `metrics_table` ~146-169, test `metrics_is_a_route_table` ~337-370)

- [ ] **Step 1: Rewrite the unit test to the new API (it fails to compile)**

Replace the test `metrics_is_a_route_table` in `crates/mw-http/src/lib.rs` with:

```rust
    /// `/metrics` is a plain router for the binary to merge into the management router,
    /// and it still renders on demand through the closure it was handed.
    #[tokio::test]
    async fn metrics_router_serves_the_rendered_payload() {
        let router = metrics_router(MetricsRoute::new(
            Arc::new(|| "mw_up 1\n".to_string()),
            "text/plain; version=0.0.4",
        ));
        let resp = router
            .oneshot(
                Request::builder()
                    .uri("/metrics")
                    .body(Body::empty())
                    .expect("a legal request"),
            )
            .await
            .expect("infallible");
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("text/plain; version=0.0.4")
        );
        let body = axum::body::to_bytes(resp.into_body(), 1 << 16)
            .await
            .expect("a readable body");
        assert_eq!(&body[..], b"mw_up 1\n");
    }

    /// `/healthz` is the listener's own table: `Scope::Any`, so any `Host` reaches it,
    /// including the kubelet's `<pod-ip>:<port>`.
    #[tokio::test]
    async fn healthz_is_the_listeners_own_table_and_answers_ok() {
        let table = health_table();
        assert_eq!(table.owner().as_str(), "http:listener");
        assert_eq!(table.scope(), Scope::Any);
        assert_eq!(
            table.manifest().entries,
            vec![RouteEntry::exact("/healthz", Methods::READ)]
        );

        let (mount, _) = Mount::new(vec![table], HostTable::default()).expect("mounts");
        let resp = mount
            .router()
            .oneshot(
                Request::builder()
                    .uri("/healthz")
                    .header(header::HOST, "10.42.0.17:8080")
                    .body(Body::empty())
                    .expect("a legal request"),
            )
            .await
            .expect("infallible");
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), 64)
            .await
            .expect("a readable body");
        assert_eq!(&body[..], b"ok\n");
    }
```

- [ ] **Step 2: Run them to confirm they fail**

Run: `cargo test -p mw-http --lib -- metrics_router_serves_the_rendered_payload healthz_is_the_listeners_own_table_and_answers_ok`
Expected: compile errors, `cannot find function 'metrics_router'` and `cannot find function 'health_table'`.

- [ ] **Step 3: Replace `metrics_table` with `metrics_router`**

Replace the whole `metrics_table` function (doc comment included) with:

```rust
/// `/metrics` as a router for the **management** socket.
///
/// Not a [`RouteTable`]: the public listener does not serve `/metrics`. The binary merges
/// this into the management router *outside* its login guard, because a scraper cannot
/// sign in and the management socket is a LAN surface (W5 §3.4).
///
/// `GET` only (axum also answers `HEAD` with it): the one client is a scraper.
pub fn metrics_router(metrics: MetricsRoute) -> Router {
    Router::new().route(
        "/metrics",
        get(move || {
            let metrics = metrics.clone();
            async move {
                (
                    [(header::CONTENT_TYPE, metrics.content_type)],
                    (metrics.render)(),
                )
            }
        }),
    )
}
```

Directly after it, add the health table:

```rust
/// `/healthz` as a route table, owned by the listener: what the pod's health checks ask.
///
/// Answers `ok` from the listener itself, so it says the process is serving HTTP and
/// nothing about stations or databases: a check that failed on a down database would
/// restart a daemon that is correctly waiting for one. `Scope::Any`, so the kubelet's
/// `Host: <pod-ip>` reaches it. Owned by `http:listener` for the reason `/metrics` was
/// before it: naming an owner lets [`mount`]'s conflict check report a clash by name.
pub fn health_table() -> RouteTable {
    RouteTable::new(
        // `expect` rather than `?`: the id is a literal this function owns.
        ComponentId::new(ID).expect("`http:listener` is a legal component id"),
        RouteManifest::new(
            Scope::Any,
            vec![RouteEntry::exact("/healthz", Methods::READ)],
        ),
        Router::new().route("/healthz", get(|| async { "ok\n" })),
    )
}
```

The imports stay as they are: `ComponentId`, `Methods`, `RouteEntry`, `RouteManifest` and `Scope` are used by `health_table` and `upload_table`. Remove only what the compiler reports as unused.

- [ ] **Step 4: Update the module docs**

Replace the `# /metrics is a route table like any other` section of the crate docs (the two paragraphs starting `§5.10 puts it on` and `The table's owner is`) with:

```rust
//! # `/metrics` is on the management socket, not the public one
//!
//! The public listener answers `404` for `/metrics`, whatever the `Host`. [`metrics_router`]
//! is a plain router the binary merges into the management router, outside its login
//! guard. The recorder is still `mw-obs`'s, and the route is still handed a closure that
//! renders the current payload rather than a registry. That is also why
//! `metrics-exporter-prometheus` is pinned `default-features = false` in
//! `[workspace.dependencies]`: with `http-listener` on, the exporter would bind a port of
//! its own and be a listener-owning site outside this crate.
//!
//! The listener's one public table of its own is [`health_table`], `/healthz`, which the
//! pod's health checks ask.
```

- [ ] **Step 5: Run the unit tests to confirm they pass**

Run: `cargo test -p mw-http --lib -- metrics_router_serves_the_rendered_payload healthz_is_the_listeners_own_table_and_answers_ok`
Expected: 2 passed. (The integration tests in `tests/` will not compile yet. Task 2 fixes them.)

- [ ] **Step 6: Commit (after Task 2, so the crate builds)**

Leave this commit until Task 2's tests compile. See Task 2 Step 6.

---

### Task 2: `mw-http` integration tests stop depending on `/metrics`

`listener.rs` and `tls.rs` used `metrics_table` as a convenient table that always mounts. What they test is the listener (the shared socket, render-on-demand, the drain deadline, TLS and the redirect), not metrics. So they get a local `/probe` table with the same behaviour.

**Files:**
- Modify: `crates/mw-http/tests/listener.rs`
- Modify: `crates/mw-http/tests/tls.rs`
- Modify: `crates/mw-http/src/component.rs` (doc comments only), `crates/mw-http/src/mount.rs` (doc comment only)

- [ ] **Step 1: `listener.rs` — replace the helper**

Change the import line to:

```rust
use mw_http::{bind, HostTable, Listen, Mount, RouteTable};
```

Replace `fn metrics(...)` with:

```rust
/// A `Scope::Any` table that renders on every request. It stands in for any listener-owned
/// route, and it is not `/metrics`, which the public listener no longer serves.
fn probe(payload: impl Fn() -> String + Send + Sync + 'static) -> RouteTable {
    let payload = Arc::new(payload);
    RouteTable::new(
        id("test:probe"),
        RouteManifest::new(Scope::Any, vec![RouteEntry::exact("/probe", Methods::READ)]),
        Router::new().route(
            "/probe",
            axum::routing::get(move || {
                let payload = Arc::clone(&payload);
                async move { ([(axum::http::header::CONTENT_TYPE, CONTENT_TYPE)], payload()) }
            }),
        ),
    )
}
```

Then, in this file:
- every `metrics(` call → `probe(`
- every request path `"/metrics"` → `"/probe"`, including the raw `b"GET /metrics HTTP/1.1..."` in the drain test → `b"GET /probe HTTP/1.1..."`
- rename the test `metrics_and_a_mounted_table_share_the_one_listener` → `a_listener_table_and_a_component_table_share_the_one_socket`
- the file's first doc line: `` `/metrics`, the mounted tables`` → `the mounted tables`
- the drain test's comment `` `/metrics` is on the unauthenticated main port`` → `every public route is on the unauthenticated main port`

- [ ] **Step 2: Add a regression test: the public listener does not serve `/metrics`**

Append to `crates/mw-http/tests/listener.rs`:

```rust
/// `/metrics` is the management socket's (it is merged there by the binary). The public
/// listener answers it with the one 404 for every host, and answers `/healthz` for every
/// host, which is what the pod's health checks rely on.
#[tokio::test]
async fn the_public_listener_serves_healthz_and_not_metrics() {
    let mount = mount(vec![mw_http::health_table(), frozen_like()]);
    let bound = bind(&any_port(), mount.router(), None)
        .await
        .expect("bindable");
    let addr = bound.local_addr();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let server = bound.serve(async move {
        let _ = stopped.await;
    });
    let client = async move {
        for host in ["localhost", "weather.example.com", "10.0.0.5:8080"] {
            let r = request(addr, host, "/metrics").await;
            assert!(r.starts_with("HTTP/1.1 404"), "{host}: {r}");
            let h = request(addr, host, "/healthz").await;
            assert!(h.starts_with("HTTP/1.1 200 OK"), "{host}: {h}");
            assert!(h.ends_with("ok\n"), "{host}: {h}");
        }
        stop.send(()).expect("still listening");
    };
    let (served, ()) = tokio::join!(server, client);
    served.expect("clean shutdown");
}
```

- [ ] **Step 3: `tls.rs` — replace the router helper**

Replace `fn router()` in `crates/mw-http/tests/tls.rs` with:

```rust
fn router() -> Router {
    use mw_component::{ComponentId, Methods, RouteEntry, RouteManifest, Scope};
    let table = mw_http::RouteTable::new(
        ComponentId::new("test:probe").expect("a legal id"),
        RouteManifest::new(Scope::Any, vec![RouteEntry::exact("/probe", Methods::READ)]),
        Router::new().route("/probe", axum::routing::get(|| async { "mw_up 1\n" })),
    );
    let (mount, _) = Mount::new(vec![table], HostTable::default()).expect("the probe table mounts");
    mount.router()
}
```

Then, in this file, change the two raw requests and the expected redirect:
- `b"GET /metrics HTTP/1.1\r\nHost: exact.test..."` → `b"GET /probe HTTP/1.1\r\nHost: exact.test..."`
- `b"GET /metrics?x=1 HTTP/1.1..."` → `b"GET /probe?x=1 HTTP/1.1..."`
- `"location: https://exact.test:{tls_port}/metrics?x=1"` → `"location: https://exact.test:{tls_port}/probe?x=1"`

Check with `grep -n metrics crates/mw-http/tests/tls.rs` that nothing else asserts on the metrics payload. If an assertion checks the body `mw_up 1`, it still holds, because the probe returns the same body.

- [ ] **Step 4: Doc comments in `component.rs` and `mount.rs`**

In `crates/mw-http/src/component.rs`:
- crate-level doc (around line 7): replace "`/metrics` had to be served before any component existed" with "the public site's 404 had to be served before any component existed".
- `fn management` doc: replace "`/metrics` is on the one listener and every node has a `listener` row" with "every node has a `listener` row".
- `register` doc: replace the sentence starting "`/metrics` is on the one listener (§5.10)" through "...says it does." with: "The schema's `listener` row is seeded with defaults, so every node has an address. A node with no website and no station still serves `/healthz` and still answers `404 page not found`, which is what `mw_pipeline::snapshot`'s note about a node with no frozen route table says it does."
- the `.requires(...)` comment: "the listener's own `/metrics`" → "the listener's own `/healthz`".
- test doc `the_route_subscription_is_soft`: "a node whose only table is `/metrics`" → "a node whose only table is `/healthz`".

In `crates/mw-http/src/mount.rs`, the `RouteConflict` doc: replace "the listener's own `/metrics` table (§5.10)" with "the listener's own `/healthz` table".

- [ ] **Step 5: Run the whole crate**

Run: `cargo test -p mw-http`
Expected: all pass, including `the_public_listener_serves_healthz_and_not_metrics`.

Run: `cargo clippy -p mw-http --all-targets -- -D warnings`
Expected: no warnings.

- [ ] **Step 6: Commit Tasks 1 and 2 together**

```bash
git add crates/mw-http
git commit -m "mw-http: /metrics is a management router; /healthz is the listener's own table"
```

---

### Task 3: `LiveMetrics` slot and the guard-free merge

**Files:**
- Create: `crates/modernweather/src/scrape.rs`
- Modify: `crates/modernweather/src/main.rs` (add `mod scrape;` after `mod recover;`, alphabetically)
- Modify: `crates/modernweather/Cargo.toml` (`[dev-dependencies]`: add `tower.workspace = true`)

- [ ] **Step 1: Write the failing tests**

Create `crates/modernweather/src/scrape.rs` with only the tests first:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    /// A stand-in for `mw_api_mgmt::router`: an API wrapped in a guard that refuses
    /// everything, plus a fallback. That is the shape the real one has.
    fn guarded() -> axum::Router {
        axum::Router::new()
            .route("/api/v1/config", axum::routing::get(|| async { "secret" }))
            .layer(axum::middleware::from_fn(
                |_req: axum::extract::Request, _next: axum::middleware::Next| async {
                    StatusCode::UNAUTHORIZED
                },
            ))
            .fallback(|| async { "the bundle" })
    }

    async fn get(router: axum::Router, path: &str) -> (StatusCode, String) {
        let resp = router
            .oneshot(Request::builder().uri(path).body(Body::empty()).expect("legal"))
            .await
            .expect("infallible");
        let status = resp.status();
        let body = axum::body::to_bytes(resp.into_body(), 1 << 16)
            .await
            .expect("readable");
        (status, String::from_utf8_lossy(&body).into_owned())
    }

    #[tokio::test]
    async fn metrics_is_served_without_a_session_and_the_api_is_not() {
        let live = Arc::new(LiveMetrics::new());
        live.publish(Arc::new(|| "mw_up 1\n".to_string()));
        let router = with_metrics(guarded(), Arc::clone(&live));

        let (status, body) = get(router.clone(), "/metrics").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, "mw_up 1\n");

        let (status, _) = get(router, "/api/v1/config").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "the guard still covers the API");
    }

    #[tokio::test]
    async fn a_published_renderer_replaces_the_previous_one() {
        let live = Arc::new(LiveMetrics::new());
        let router = with_metrics(guarded(), Arc::clone(&live));
        assert_eq!(get(router.clone(), "/metrics").await.1, "", "empty before the first plan");

        live.publish(Arc::new(|| "first\n".to_string()));
        assert_eq!(get(router.clone(), "/metrics").await.1, "first\n");
        live.publish(Arc::new(|| "second\n".to_string()));
        assert_eq!(get(router, "/metrics").await.1, "second\n");
    }
}
```

Add `tower.workspace = true` under `[dev-dependencies]` in `crates/modernweather/Cargo.toml`, and `mod scrape;` in `main.rs`.

- [ ] **Step 2: Run to confirm they fail**

Run: `cargo test -p modernweather --bin modernweather scrape::`
Expected: compile errors, `LiveMetrics` and `with_metrics` not found.

- [ ] **Step 3: Implement above the tests**

Put this at the top of `crates/modernweather/src/scrape.rs`:

```rust
//! `/metrics` on the management socket.
//!
//! The scrape closure is rebuilt on every plan: it captures the snapshot state and the
//! collector slot, and both change when a save is committed. The management router is
//! built once. [`LiveMetrics`] is the seam between them. It is held in `boot::Slots`, so it
//! survives a re-plan, and it is published at the same moment as the route tables.

use std::sync::{Arc, RwLock};

/// The current scrape renderer.
pub(crate) struct LiveMetrics(RwLock<mw_http::Render>);

impl LiveMetrics {
    /// Renders nothing until the first plan publishes.
    pub(crate) fn new() -> Self {
        LiveMetrics(RwLock::new(Arc::new(String::new)))
    }

    /// Swap in the renderer for a configuration that has just been committed.
    pub(crate) fn publish(&self, render: mw_http::Render) {
        *self.0.write().unwrap_or_else(|e| e.into_inner()) = render;
    }

    /// Render the payload. The lock is released before the closure runs.
    pub(crate) fn render(&self) -> String {
        let render = Arc::clone(&self.0.read().unwrap_or_else(|e| e.into_inner()));
        render()
    }
}

/// The management router with `/metrics` merged in, **outside** its login guard.
///
/// Deliberate: Prometheus cannot sign in, and the management socket is a LAN surface. It
/// binds loopback until an administrator exists, and `listener.management_listen_addr`
/// after that (W5 §3.4). The merge must come after `mw_api_mgmt::router` has applied its
/// guard layer: an axum layer covers only the routes that existed when it was applied.
/// Do not move this route behind the guard. That would break every scraper.
pub(crate) fn with_metrics(mgmt: axum::Router, live: Arc<LiveMetrics>) -> axum::Router {
    mgmt.merge(mw_http::metrics_router(mw_http::MetricsRoute::new(
        Arc::new(move || live.render()),
        mw_obs::CONTENT_TYPE,
    )))
}
```

If `mw_obs` is not already a dependency of `modernweather`, it is: `boot.rs` uses `mw_obs::CONTENT_TYPE`. No Cargo change is needed for it.

- [ ] **Step 4: Run to confirm they pass**

Run: `cargo test -p modernweather --bin modernweather scrape::`
Expected: 2 passed.

- [ ] **Step 5: Commit**

```bash
git add crates/modernweather/src/scrape.rs crates/modernweather/src/main.rs crates/modernweather/Cargo.toml Cargo.lock
git commit -m "modernweather: a live /metrics renderer for the management router"
```

---

### Task 4: Boot wiring — off the public tables, onto the management router

**Files:**
- Modify: `crates/modernweather/src/boot.rs`
- Modify: `crates/modernweather/src/admin.rs` (`publish`, ~line 544)

- [ ] **Step 1: `Slots` holds the live renderer**

In `boot.rs`, in `struct Slots` (after the `epoch` field, ~line 895), add:

```rust
    /// `/metrics`' renderer on the management socket. Never rebuilt: the management router
    /// holds this `Arc`, and each committed plan publishes into it.
    metrics: Arc<crate::scrape::LiveMetrics>,
```

In `Slots::new()` add `metrics: Arc::new(crate::scrape::LiveMetrics::new()),`. In `impl Slots` add:

```rust
    /// The live `/metrics` renderer, for the management router.
    pub(crate) fn metrics(&self) -> Arc<crate::scrape::LiveMetrics> {
        Arc::clone(&self.metrics)
    }

    /// Publish a plan's scrape renderer. **After a commit only**, like the registry.
    pub(crate) fn publish_metrics(&self, render: mw_http::Render) {
        self.metrics.publish(render);
    }
```

- [ ] **Step 2: `Mounted` carries the scrape closure instead of a `/metrics` table**

In `struct Mounted` (after `collector`, ~line 1246), add:

```rust
    /// This plan's `/metrics` renderer, published to the management socket with the tables.
    metrics: mw_http::Render,
```

In `build_route_tables` (~line 1302), change

```rust
    let mut tables = vec![mw_http::metrics_table(mw_http::MetricsRoute::new(
        Arc::new(move || {
```

to

```rust
    // The scrape closure, served on the management socket (`crate::scrape`), not here.
    let metrics: mw_http::Render = Arc::new(move || {
```

and its tail (~lines 1319-1322)

```rust
            render()
        }),
        mw_obs::CONTENT_TYPE,
    ))];
```

to

```rust
            render()
        });
    let mut tables = vec![mw_http::health_table()];
```

Keep the closure body (the two sweeps and their comments) unchanged. Add `metrics,` to the `Ok(Mounted { ... })` literal (~line 1429).

Update the doc table on `build_route_tables` (~line 1206): replace the row `` | `/metrics` | none -- §5.10 puts it on the one listener, so every node has it | `` with `` | `/healthz` | none -- the pod's health checks ask it, so every node has it | ``. Below the table, add: "`/metrics` is not a table here. Its renderer is built here and carried out in [`Mounted`] for the management socket (`crate::scrape`)."

- [ ] **Step 3: `into_parts` returns the renderer too**

Change `Mounted::into_parts` to:

```rust
    /// The pieces, for the caller that is about to publish them.
    pub(crate) fn into_parts(
        self,
    ) -> (
        Vec<mw_http::RouteTable>,
        mw_http::HostTable,
        Option<mw_http::CertStore>,
        Option<mw_store::RegistrySnapshot>,
        mw_http::Render,
    ) {
        (self.tables, self.hosts, self.certs, self.registry, self.metrics)
    }
```

In `admin.rs` `publish` (~line 544):

```rust
        let (tables, hosts, certs, registry, metrics) = mounted.into_parts();
```

and right after the `match self.shared.mount.swap(...)` block add:

```rust
        // The scrape closure captures this plan's snapshot and collector slots, so it moves
        // with the tables.
        w.slots.publish_metrics(metrics);
```

- [ ] **Step 4: Publish at boot, and merge into the management router**

In `attach_listener`, right after `let built = build_route_tables(cfg, render, slots, registry)?;` (~line 1519):

```rust
    slots.publish_metrics(Arc::clone(&built.metrics));
```

In `run`, right after the `attach_listener(...)` call (~line 1903) and before `slots` moves into the admin:

```rust
    let live_metrics = slots.metrics();
```

Replace (~line 2046)

```rust
    let mgmt_router = mw_api_mgmt::router(Arc::new(mgmt), guard, mw_api_mgmt::Assets::embedded());
```

with

```rust
    // `/metrics` merged outside the login guard; `crate::scrape::with_metrics` says why.
    let mgmt_router = crate::scrape::with_metrics(
        mw_api_mgmt::router(Arc::new(mgmt), guard, mw_api_mgmt::Assets::embedded()),
        live_metrics,
    );
```

`admin.install_router(mgmt_router.clone())` already follows, so every re-plan's management socket keeps the route.

- [ ] **Step 5: Keep the `http:listener` exemption, and reword it for `/healthz`**

The listener still owns one table, `/healthz`, so both pairing checks keep `.filter(|owner| owner != mw_http::ID)`. Only the reasons change:
- `assert_mounted_tables_match` (~line 973): the comment "`http:listener` owns `/metrics` and provides nothing (§5.10)" → "`http:listener` owns `/healthz` and provides nothing".
- `assert_route_tables_match_the_plan` (~line 1645): "`http:listener` owns `/metrics` and provides nothing: §5.10 makes that route the listener's own rather than a component's" → "`http:listener` owns `/healthz` and provides nothing: that route is the listener's own rather than a component's".
- The test (~line 3193): the comment "by design (§5.10)" → "by design (`/healthz`)", and `.expect("`http:listener` owns `/metrics` and provides nothing")` → `.expect("`http:listener` owns `/healthz` and provides nothing")`.

Also fix three stale comments: the doc near line 19 ("because `/metrics` had to be served before any component existed") becomes "because `/healthz` and the public 404 had to be served before any component existed". At ~line 2536 ("The one listener, planned unconditionally: §5.10 puts `/metrics` on it"), replace the `/metrics` reason with "every node serves `/healthz` and the management socket". At ~line 3113, change "still serves `/metrics`, `/privacy` and `/support`" to "still serves `/healthz`, `/privacy` and `/support`".

- [ ] **Step 6: Build and run the crate's unit tests**

Run: `cargo test -p modernweather --bin modernweather`
Expected: all pass.

Run: `cargo clippy -p modernweather --all-targets -- -D warnings`
Expected: clean.

- [ ] **Step 7: Commit**

```bash
git add crates/modernweather/src/boot.rs crates/modernweather/src/admin.rs
git commit -m "modernweather: serve /metrics on the management port only; /healthz on the public one"
```

---

### Task 5: End-to-end test against the real binary

**Files:**
- Modify: `crates/modernweather/tests/boot.rs` (step "4: it serves /metrics", ~line 261; header doc ~line 29)

- [ ] **Step 1: Change the assertion to the new behaviour**

Replace the block that starts `// 4: it serves /metrics.` and ends after the `mw_build_info` assertion with:

```rust
    // 4: it serves /metrics on the management port, without a session, and the public
    // site does not serve it at all.
    let metrics = get(management_port, "/metrics").await;
    assert!(metrics.starts_with("HTTP/1.1 200 OK"), "{metrics}");
    assert!(
        metrics.contains("content-type: text/plain; version=0.0.4"),
        "a scraper reads the content type: {metrics}"
    );
    assert!(
        metrics.contains("mw_build_info"),
        "the payload is not empty before anything has been counted: {metrics}"
    );
    let public = get(port, "/metrics").await;
    assert!(
        public.starts_with("HTTP/1.1 404"),
        "the public site must not expose /metrics: {public}"
    );
    // What the pod's health checks ask, on an unconfigured node.
    let health = get(port, "/healthz").await;
    assert!(health.starts_with("HTTP/1.1 200 OK"), "{health}");
    assert!(health.ends_with("ok\n"), "{health}");
```

In the file's header quote, change "serves `/metrics`" to "serves `/metrics` on the management port".

- [ ] **Step 2: Run it**

Run: `cargo test -p modernweather --test boot an_empty_configuration_starts_converges_notifies_serves_and_stops`
Expected: PASS. (Before Task 4 this would fail on the 404 assertion. If it passes before Task 4, the test isn't hitting the ports it thinks it is.)

Then run the crate's other integration tests, which build management routers by hand:
Run: `cargo test -p modernweather --tests`
Expected: all pass.

- [ ] **Step 3: Commit**

```bash
git add crates/modernweather/tests/boot.rs
git commit -m "tests: /metrics on the management port, 404 and /healthz on the public one"
```

---

### Task 6: Helm — Prometheus pod annotations, and probes on `/healthz`

**Files:**
- Modify: `packaging/helm/modernweather/values.yaml` (probes ~lines 175-194; new `metrics` block)
- Modify: `packaging/helm/modernweather/templates/deployment.yaml` (pod annotations ~lines 29-32)
- Modify: `ci/helm/render.sh`

- [ ] **Step 1: Write the failing render checks**

In `ci/helm/render.sh`, before the final `echo "helm render: OK"`, add:

```bash
# Prometheus annotations: on by default, pointing at the management port.
out="$(deployment)"
grep -q 'prometheus.io/scrape: "true"' <<<"$out"
grep -q 'prometheus.io/port: "8081"' <<<"$out"
grep -q 'prometheus.io/path: /metrics' <<<"$out"
grep -q 'prometheus.io/scheme: http' <<<"$out"
# All three probes ask /healthz; none asks /metrics, which the public port does not serve.
! grep -q 'path: /metrics' <<<"$out"
test "$(grep -c 'path: /healthz' <<<"$out")" -eq 3

# Follows a moved management port and an https management socket.
out="$(deployment --set containerPorts.management=9443 --set metrics.scheme=https)"
grep -q 'prometheus.io/port: "9443"' <<<"$out"
grep -q 'prometheus.io/scheme: https' <<<"$out"

# Off, and podAnnotations still render on their own and win on a clash.
out="$(deployment --set metrics.podAnnotations=false --set podAnnotations.foo=bar)"
! grep -q 'prometheus.io/' <<<"$out"
grep -q 'foo: bar' <<<"$out"
out="$(deployment --set-string 'podAnnotations.prometheus\.io/scrape=false')"
grep -q 'prometheus.io/scrape: "false"' <<<"$out"
```

- [ ] **Step 2: Run to confirm it fails**

Run: `ci/helm/render.sh`
Expected: exits non-zero at the first `prometheus.io/scrape` grep.

- [ ] **Step 3: Add the values**

In `values.yaml`, after the `containerPorts` block (before `service:`), add:

```yaml
# -- Metrics ---------------------------------------------------------------------------

# `/metrics` is served on the MANAGEMENT port only, with no login (Prometheus can't sign
# in). The public site answers 404 for it.
#
# With `podAnnotations: true` the pod carries the usual `prometheus.io/*` annotations, so a
# Prometheus that discovers pods by annotation starts collecting on its own. It reaches the
# pod directly; no Service or Ingress is involved.
#
# The management port must listen beyond loopback for that to work: `setupListen` before
# the instance is claimed, and `listener.management_listen_addr = 0.0.0.0` (management UI,
# System -> Advanced) after.
metrics:
  podAnnotations: true
  # `https` when the management API has its own certificate
  # (`listener.management_tls_cert_path`).
  scheme: http
```

Replace the probe block and its comment (~lines 175-194) with:

```yaml
# `/healthz` on the public port: it answers `ok` from the moment the daemon serves HTTP,
# whether or not anything has been set up. It checks nothing else, because a down
# database is something to wait for, not a reason to restart. Not `/metrics`, which only
# the management port serves, and that port listens only on loopback until the instance
# is claimed. Not a bare TCP check either: the kernel accepts connections on the
# daemon's behalf, so a stuck daemon would still pass.
startupProbe:
  httpGet:
    path: /healthz
    port: http
  periodSeconds: 5
  failureThreshold: 24
readinessProbe:
  httpGet:
    path: /healthz
    port: http
  periodSeconds: 10
  failureThreshold: 3
livenessProbe:
  httpGet:
    path: /healthz
    port: http
  periodSeconds: 20
  failureThreshold: 3
```

- [ ] **Step 4: Render the annotations in the pod template**

In `templates/deployment.yaml`, replace

```yaml
      {{- with .Values.podAnnotations }}
      annotations:
        {{- toYaml . | nindent 8 }}
      {{- end }}
```

with

```yaml
      {{- $annotations := dict }}
      {{- if .Values.metrics.podAnnotations }}
      {{- $_ := set $annotations "prometheus.io/scrape" "true" }}
      {{- $_ := set $annotations "prometheus.io/port" (toString .Values.containerPorts.management) }}
      {{- $_ := set $annotations "prometheus.io/path" "/metrics" }}
      {{- $_ := set $annotations "prometheus.io/scheme" .Values.metrics.scheme }}
      {{- end }}
      {{- /* podAnnotations last, so an explicit value wins over the generated ones. */}}
      {{- $annotations = mergeOverwrite $annotations (deepCopy (.Values.podAnnotations | default dict)) }}
      {{- with $annotations }}
      annotations:
        {{- toYaml . | nindent 8 }}
      {{- end }}
```

- [ ] **Step 5: Run the render checks and lint**

Run: `ci/helm/render.sh`
Expected: `helm render: OK`

Run: `helm lint packaging/helm/modernweather --set timescaledb.auth.existingSecret=x --set timescaledb.persistence.local.node=n --set timescaledb.persistence.local.path=/p --set timescaledb.persistence.storageClass=s --set timescaledb.backup.bucket=b --set timescaledb.backup.credentials.existingSecret=c --set timescaledb.backup.rehearsal.sourceRepo=o/r`
Expected: `1 chart(s) linted, 0 chart(s) failed`

If a `toYaml` quoting check fails (for example `prometheus.io/scheme: "http"` with quotes), adjust the grep to what Helm actually prints, not the template. Both forms are valid YAML.

- [ ] **Step 6: Bump the chart version**

Bump the patch version in `packaging/helm/modernweather/Chart.yaml` (`version:`). Leave `appVersion` alone. The image that serves `/metrics` on the management port is set via `image.tag` at deploy time.

- [ ] **Step 7: Commit**

```bash
git add packaging/helm/modernweather ci/helm/render.sh
git commit -m "helm: Prometheus pod annotations for /metrics on the management port; probes on /healthz"
```

---

### Task 7: Docs

**Files:**
- Modify: `packaging/helm/modernweather/README.md` (the "Install, then verify" paragraph ~line 304; the values table ~line 325)
- Modify: `docs/service-architecture.md` (§5.10's decision line, ~line 1656)

- [ ] **Step 1: Chart README**

In the "**5. Install**" paragraph, change "`mw_spool_cursor_skipped_envelopes_total` on `/metrics` is `0`" to "`mw_spool_cursor_skipped_envelopes_total` on the management port's `/metrics` is `0`".

Add two rows to the "Values worth knowing about" table:

```markdown
| `metrics.podAnnotations` | `true` | Adds `prometheus.io/scrape`, `/port`, `/path`, `/scheme` to the pod. `/metrics` is on the management port, with no login, and only reachable once that port listens beyond loopback (`listener.management_listen_addr = 0.0.0.0`) |
| `metrics.scheme` | `http` | `https` if the management API has its own certificate |
```

Add a short upgrade note directly under the table:

```markdown
**Upgrading from a chart whose probes used `/metrics`:** the daemon no longer answers
`/metrics` on the public port, so probes overridden to `httpGet: /metrics` on `http` will
fail. Use the chart's defaults, which ask `/healthz`, or change the override's path to
`/healthz`.
```

- [ ] **Step 2: Architecture doc, one line**

In `docs/service-architecture.md` §5.10, change "**Decision: Prometheus text exposition on an additive `/metrics` route on the one listener**" to "**Decision: Prometheus text exposition on a `/metrics` route on the management socket, outside its login guard** (moved off the public listener so the public site does not expose it)". Leave the rest of the section alone.

- [ ] **Step 3: Commit**

```bash
git add packaging/helm/modernweather/README.md docs/service-architecture.md
git commit -m "docs: /metrics lives on the management port"
```

---

### Task 8: Full verification

- [ ] **Step 1: Workspace tests, lints and the layout gate**

Run each and read the output:

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo xtask gate layout
ci/helm/render.sh
```

Expected: all green. If a test fails only on macOS, re-run it in the Linux Docker build (see the `docker-linux-builds` memory) before calling it platform-specific.

- [ ] **Step 2: Check that nothing else still expects `/metrics` on the public port**

Run: `git grep -n '/metrics' -- crates packaging ci | grep -v 'docs/rewrite'`
Expected: hits only in `mw-http/src/lib.rs` (`metrics_router`), `modernweather/src/scrape.rs`, the tests above, the chart's `prometheus.io/path`, `ci/helm/render.sh`'s negative check and README. Any other hit gets a look.

- [ ] **Step 3: Hand off for deployment (user runs these)**

After the PR merges and the release workflow publishes `sha-<short>`:

```bash
helm upgrade modernweather packaging/helm/modernweather -n <ns> --reuse-values \
  --set image.tag=sha-<short>
curl -s -o /dev/null -w '%{http_code}\n' https://<public-host>/metrics   # 404
kubectl get pod -n <ns> -l app.kubernetes.io/name=modernweather          # READY 1/1, no new restarts
curl -s http://10.50.0.225/metrics | head                                 # Prometheus text
kubectl get pod -n <ns> -l app.kubernetes.io/name=modernweather \
  -o jsonpath='{.items[0].metadata.annotations}'                          # prometheus.io/*
```

Then check in Prometheus that the target is `UP` on `<pod-ip>:8081/metrics`.

---

## Self-review notes

- **Public site returns 404 whatever the hostname or tunnel:** the route is gone from the public route tables, so every host falls through to the one 404. Covered by `the_public_listener_serves_healthz_and_not_metrics` (three hosts) and the real-binary test.
- **Pod health checks keep working, and still catch a frozen daemon:** `/healthz` is a listener-owned `Scope::Any` table, the shape the old `/metrics` probe used, and it answers on an unconfigured node. Covered by `healthz_is_the_listeners_own_table_and_answers_ok` (kubelet-style `Host`), the listener test, the real-binary test and `ci/helm/render.sh`.
- **Available at `http://10.50.0.225/metrics` alongside the UI:** merged into the management router. Covered by the real-binary test and `scrape::tests`.
- **Prometheus collects from the pod directly:** `prometheus.io/*` pod annotations, port taken from `containerPorts.management`. Covered by `ci/helm/render.sh`.
- **Outside the login check, deliberately:** `with_metrics` merges after the guard and says so in its doc comment. `metrics_is_served_without_a_session_and_the_api_is_not` proves both halves.
- **Re-plans keep the live renderer:** `LiveMetrics` sits in `Slots` (the `Arc` is shared by clones), is published in `attach_listener` at boot and in `ConfigAdmin::publish` after commits, and is read by the once-built management router. `a_published_renderer_replaces_the_previous_one` covers the swap.
