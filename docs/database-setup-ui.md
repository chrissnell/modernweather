# Weather database setup from the management UI — design

**Status:** approved design, 2026-12-04. **Part D of** `docs/database-provisioning.md`, which it
depends on for `mw_store::provision` (§4.1 there, work item B1).

## 1. Problem

`docs/database-provisioning.md` makes Docker Compose and Helm need no database step and gives
package installs one terminal command. Two groups are still left with a terminal or a form they
cannot fill in:

- people whose database is on another machine or with a provider, who have an admin login for
  it but no terminal habit on the ModernWeather machine;
- people who installed from packages, reach the management page first, and do not know the
  command exists.

Today **Data storage → Database** (`ui/src/routes/data-storage/database/+page.svelte`) only
accepts the details of a login that already exists.

## 2. Goals and non-goals

**Goals**

- While no weather database is configured, the page offers three ways to get one, including one
  where ModernWeather creates the database and its login from an admin login.
- The setup runs the same code as `modernweather db init` (`mw_store::provision`), not a second
  implementation.
- The result is saved through the existing storage save, so the running daemon picks it up with
  no service restart.
- The admin password is used once and never stored, returned or logged.

**Non-goals**

- Moving an existing installation to a new database server (needs a backup and restore; the
  setup choices are hidden once a database is configured).
- The passwordless "run as `postgres` on this machine" path. A web request cannot use it; the
  page shows the terminal command instead.
- Live, step-by-step progress over the event stream. The run takes seconds; a spinner and the
  final step list are enough.

## 3. What the user sees

### 3.1 Where

**Data storage → Database**, and first-run checklist step 4, "Choose where to keep your
readings" (`docs/management-ui-design.md` §0.7), which links to the same page. The choices
below appear **only while no `weather_database` row exists**. Once one does, the page shows
today's status badges and edit form, unchanged.

### 3.2 The three choices

The page asks "How do you want to set up your weather database?":

1. **Set it up for me.**
   Fields: server address; port (5432); admin user (`postgres`); admin password. Under
   **More options**: database name and login name (both `modernweather`), SSL mode (`prefer`).
   **Set up** shows a spinner and "Setting up your weather database…", then the step list:

   ```
   ✓ Server checked (PostgreSQL 17.6, TimescaleDB 2.32)
   ✓ Login 'modernweather' created
   ✓ Database created
   ✗ TimescaleDB is installed but not loaded.
     Run `sudo timescaledb-tune` on the database server and restart PostgreSQL, then try again.
   ```

   On failure the form stays filled in, so **Try again** is one click. On success the page
   switches to the status view, where the badges go green as `db:postgres` connects and builds
   the schema.

2. **The database is on this computer** (installed from packages). Shows
   `sudo modernweather db init` with a copy button and one sentence: run it in a terminal on this
   computer; ModernWeather restarts when it is done and this page updates by itself.

3. **I already have a database login.** Today's form, unchanged.

All text lives in `ui/src/lib/copy/storage.ts` and follows the management UI's vocabulary:
"weather database", with "TimescaleDB" and "PostgreSQL" only in requirement and error lines.
Step texts and fixes are the ones `mw_store::provision` reports, so the page, `db init` and
`db check` say the same thing.

### 3.3 Choice 2 updating by itself

`db init` writes `config.db` and runs `systemctl try-restart modernweather`. The page's
event-stream connection drops and reconnects; on reconnect the page reloads configuration
(`config.load()`), sees the `weather_database` row, and switches to the status view. If the
live client does not already reload configuration after a reconnect, D adds it.

## 4. The API

### 4.1 Endpoint

`POST /api/v1/storage/setup`, registered beside the other storage routes in
`crates/mw-api-mgmt/src/routes.rs`, behind the same sign-in guard, and in the OpenAPI document
under the `storage` tag.

Request:

```json
{
  "host": "db.example.lan",
  "port": 5432,
  "admin_user": "postgres",
  "admin_password": "…",
  "database": "modernweather",
  "user": "modernweather",
  "sslmode": "prefer"
}
```

`database`, `user` and `sslmode` are optional with the defaults shown; `port` defaults to 5432;
`admin_user` to `postgres`.

Response (a run that finished, successfully or not):

```json
{
  "ok": false,
  "steps": [
    { "step": "check_server", "ok": true,  "detail": "PostgreSQL 17.6, TimescaleDB 2.32" },
    { "step": "create_login", "ok": true,  "detail": "Login 'modernweather' created" },
    { "step": "create_database", "ok": true, "detail": "Database created" },
    { "step": "enable_extensions", "ok": false,
      "detail": "TimescaleDB is installed but not loaded.",
      "fix": "Run `sudo timescaledb-tune` on the database server and restart PostgreSQL, then try again." }
  ]
}
```

| Status | When |
|---|---|
| 200 | the run finished; `ok` says whether it succeeded. A database that refuses is an outcome, not an API error, as the existing page already treats connection failures |
| 409 | a weather database is already configured, or another setup run is in progress |
| 422 | missing or invalid fields, in the usual `ApiError::Invalid` field-error shape |

### 4.2 What a run does

1. **Lock.** One run at a time: a `tokio::sync::Mutex` in `Mgmt`, taken with `try_lock`; busy →
   409. Then re-check that no `weather_database` row exists (409 otherwise).
2. **Pre-check the save.** Preview the storage save the run will end with —
   `try_change(Change::PutStorage { url }, Commit::Preview)`, the mechanism behind
   `POST /api/v1/config/preview` — using the URL the run will produce with a placeholder password.
   If the save would be refused (for example, a station without a time zone), return the refusal
   as a failed first step and change nothing on the database server.
3. **Provision.** Connect as the admin with a 10-second limit and run `mw_store::provision`:
   check the server, create or update the login with a new random password, create the database
   (or take over an empty one; refuse a non-empty one owned by another login), enable the
   extensions, and test the new login over TCP. These are steps 1–5 of `db init`
   (`docs/database-provisioning.md` §4.3), with the same messages and fixes.
4. **Save.** `try_change(Change::PutStorage { storage: StorageInput { url } }, Commit::Save)` —
   the save the page already performs. The running daemon restarts `db:postgres` and the writer
   for it, and `db:postgres` applies the schema (Part A). No service restart.
5. **Respond** with the step list. If the save is refused despite the preview, the last step
   reports it; a rerun is safe because provisioning repeats cleanly with a new password.

### 4.3 The admin password

- Deserialised into a `SecretString` and dropped when the request ends. Never written to
  `config.db`, never returned, never in a log line or event.
- This route's request body is excluded from any request logging; a test enforces it (§5).
- Accepted over whatever connection the management page uses, with no warning — the same
  treatment as the other passwords the page accepts.
- The stored application URL is write-only, as today (D-67).

## 5. Testing

| Area | Verified by |
|---|---|
| Success | API test against the `-ha` image: a fresh server ends with `ok: true`, a `weather_database` row, and `writer:timescale` `Running` without a restart |
| Refusals | TimescaleDB not preloaded; wrong admin password; unreachable server (finishes within the 10 s limit); non-empty database owned by another login; each returns 200 with the failing step and its fix |
| Pre-check | a station without a time zone: refused at the first step, and the database server is unchanged |
| Conflicts | already configured → 409; two concurrent runs → one 409 |
| Secrecy | the admin password appears in no response, log line or event across all the cases above |
| UI | the three choices shown only while unconfigured; spinner then step list; failure keeps the form; success switches view; choice 2 switches view after a reconnect and configuration reload |

## 6. Work items

| # | Item | Depends on |
|---|---|---|
| D1 | `POST /api/v1/storage/setup`: lock, pre-check, provision, save, step report; OpenAPI entry | B1 |
| D2 | Page: the three choices, the setup form and step list, copy in `storage.ts` | D1 |
| D3 | Reload configuration after an event-stream reconnect, if not already done; first-run step 4 links here | D2 |
