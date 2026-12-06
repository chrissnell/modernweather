# Weather alerts on the public weather page — design

**Status:** approved design, 2026-12-05. Implementation plan to follow.
**Scope:** the public weather website (`crates/mw-web`) and one new read endpoint. Not the
management console, not gRPC.

## Why

The `aeris:alerts:<station>` components fetch alerts every 15 minutes and write them to the
`alerts` table, and nothing reads them. Station pages are used by whole neighbourhoods (the
owner's has several hundred regular visitors), so an active warning should be visible on the page.
The readers are ordinary people, not weather hobbyists. An alert has to be noticed in a second
without making the page feel like an emergency broadcast.

## What visitors see

Approved mockups: [pills, dark](2026-12-05-weather-alerts-display/pills-dark.png),
[pills, light](2026-12-05-weather-alerts-display/pills-light.png),
[details, desktop](2026-12-05-weather-alerts-display/details-desktop.png),
[details, phone](2026-12-05-weather-alerts-display/details-phone.png).

### Pills under the header

- A centred row of pill-shaped buttons directly below the sticky header and above the metric
  groups. It is **not** sticky: it scrolls away with the page.
- The row exists only when there is at least one alert to show. With none, nothing is drawn: no
  empty space and no "all clear".
- Each pill reads **name + time**: "Winter Storm Warning until 6 AM Sat", or "Flood Watch from Sun
  noon" for one that has not begun. An alert with no end time reads "until further notice".
  Below 600 px wide the time is hidden so the pill stays on one line. The pop-up shows it.
- Pills are wide: padding about 8 px × 24 px (7 px × 22 px for statement pills), 12 px gap,
  wrapping onto further centred lines on narrow screens.
- Leading icon: a warning triangle for warnings and watches, a circled "i" for advisories and
  statements. Trailing chevron. Icons are inline SVG with one consistent stroke, not emoji or
  glyphs.

### Levels and colour: shades of red

The page already uses red for every group title and the LIVE badge, so hue alone cannot carry
severity. Strength and fill carry it instead. There is no amber or gold anywhere, at the owner's
request.

| Level | Treatment | Dark theme | Light theme |
|---|---|---|---|
| Warning | **Solid red fill, white text**: the only filled shape on the page | fill `#c42e25` | fill `#c62828` |
| Watch | Red text and icon, red outline, light red tint | `#ff5a4e` on ~12 % tint, ~55 % outline | `#c62828` likewise |
| Advisory | Red text and icon, faint outline, faint tint | `#ff5a4e`, ~5 % tint, ~28 % outline | `#c62828` likewise |
| Statement | Grey: regular-weight text, neutral outline | text `#b9c0c8` | text `#55606b` |

Contrast is checked: white on `#c42e25` is 5.6:1 and on `#c62828` it is 5.6:1. `#ff5a4e` on
`#2a2a2a` is 4.7:1. The warning pill's time text stays full white, because a translucent white
falls under 4.5:1. The values go in `weather.css` as custom properties beside the existing theme
variables, under both `:root` and `html[data-theme="light"]`.

### Which alerts, and how many

- Shown: **warnings, watches, advisories, and Special Weather Statements**. Statements are shown so
  people can find them, but as grey pills with no urgency.
- Any other alert type (outlooks, short-term forecasts and the like) is not shown.
- Alerts that have **not begun yet** are shown, labelled "from …".
- Order: warning, watch, advisory, statement. Within a level, the one that begins soonest comes
  first, then the one that ends soonest.
- **Up to three pills.** If there are more alerts, a fourth grey pill reads "+N more". It opens the
  pop-up as a list of the remaining alerts (name and time per row). Choosing one shows its details,
  with a "Back to all alerts" control.

### The details pop-up

- Tapping a pill opens a modal pop-up over a dimmed page. Use the native `<dialog>` element with
  `showModal()`, which gives focus containment and Escape for free.
- **Desktop:** centred, at most 680 px wide, 14 px radius, a border tinted with the alert red.
- **Below 600 px:** the box rises from the bottom but stays inset 14 px from both sides and from the
  bottom (respecting `safe-area-inset-bottom`). All corners are rounded, it is at most 82 vh tall,
  and its content scrolls inside it.
- Content, top to bottom:
  1. A heading in the level's colour with its icon, for example "Winter Storm Warning".
  2. Timing in plain words: "In effect now, until 6 AM Saturday, December 6", or "Starts 12 PM
     Sunday, December 7, until 6 PM Monday".
  3. Labelled sections, each present only if the message has it: **What**, **Where**, **When**,
     **Impacts**, **What to do**. Labels sit to the left on desktop and above the text on phones.
     Text is capped at about 66 characters per line.
  4. A footer: "From the National Weather Service, Boulder · issued 8:00 AM today", and a "Show the
     full message" toggle that reveals the original text in place, keeping its line breaks.
- **Closing must be obvious:**
  - a labelled **"× Close"** pill button in the top-right corner, at least 40 px tall;
  - on phones, a second full-width **Close** button (48 px tall) at the end of the content;
  - a tap on the dimmed backdrop;
  - Escape.
- On close, focus returns to the pill that opened the pop-up. While it is open, that pill shows a
  soft ring.
- If the server could not split the message into sections, the pop-up shows the summary as one
  plain paragraph, followed by the footer.

### Updating

- The pills appear only when the page's config has `aerisWeatherEnabled`. Without it, the endpoint
  is never called.
- The page fetches alerts on load and then every **5 minutes**. Aeris itself is fetched every 15.
- A changed list re-renders the pills without moving the visitor's scroll position. If the pop-up
  is open for an alert that disappears, it stays open (the visitor is reading it). Its time line
  then reads "This alert has ended".
- Nothing announces a new alert to screen readers when it arrives (no live region). The pills are
  ordinary buttons in reading order: the brief is "seen, not distracting".
- Motion: the pop-up fades and rises in about 180 ms with an ease-out. With
  `prefers-reduced-motion: reduce` it appears without animation. Pills do not animate.

## Where it is built

### The page: JavaScript only, no template change

`crates/mw-web/tests/byte_diff.rs` asserts that the served weather page is byte-identical to the
Go recording, with three documented patches. Alerts must **not** add a fourth. The page's script
creates the pill row and the `<dialog>` at runtime, inserting the row immediately before
`.weather-main`. This is the same approach the forecast band uses.

- New `crates/mw-web/assets/js/weather-alerts.js` holds the rendering and pop-up behaviour.
  Selection and wording are pure functions with no DOM access: choosing the top three and the
  "+N more" count, and formatting "until…", "from…" and "until further notice". They are tested
  by `weather-alerts.test.js` under `node --test`, alongside `weather-forecast-band.test.js`, and
  wired into the same CI step as that file.
- `weather-data-service.js` gains `fetchAlerts(stationId)`. `weather-app.js` starts the 5-minute
  refresh when `aerisWeatherEnabled` is set.
- The new script needs a `<script>` tag, which is a template change. Load it from
  `weather-app.js` instead (dynamic `import()` or an injected script element) so the page HTML is
  unchanged. If that proves unworkable, stop and ask before adding a byte-diff patch.
- The styles go in `weather.css`.

### The endpoint: `GET /api/alerts?station_id=<id>`

A new **owned** endpoint, not part of the frozen legacy contract. It is served next to `/forecast`
in `mw-api-legacy` because the weather page calls that router, and its row in that crate's
endpoint table is marked as new. `/alerts` stays retired (D-69). The new path avoids reviving that
path's Go shape, which carries no level.

**Station:** `station_id` is the same surrogate integer the other website endpoints take, resolved
the same way. A missing, malformed or unknown `station_id` gets the same status and body as
`/forecast` gives in that case.

**Response** (`200`, JSON, `Cache-Control: no-store`):

```json
{
  "alerts": [
    {
      "id": "…",
      "level": "warning",
      "name": "Winter Storm Warning",
      "begins_at": "2026-12-05T18:00:00Z",
      "expires_at": "2026-12-06T13:00:00Z",
      "issued_at": "2026-12-05T15:00:00Z",
      "office": "National Weather Service Boulder CO",
      "sections": {
        "what": "Heavy snow. Total snow accumulations of 8 to 14 inches.",
        "where": "…", "when": "…", "impacts": "…", "actions": "…"
      },
      "summary": "…",
      "full_text": "…"
    }
  ]
}
```

- `level` is one of `warning | watch | advisory | statement`.
- The list is already filtered and sorted as described under "Which alerts, and how many". The
  page does no filtering of its own beyond the top three.
- Timestamps are RFC 3339 UTC. Any of them may be `null`.
- `sections` holds only the keys that were found.
- `summary` is always present: the stored `body`, cleaned (markers removed, lines joined). The page
  shows it only when `sections` is empty.
- With Aeris off, or no alerts, the response is `{"alerts": []}`.

**Level.** The level is the VTEC significance suffix of the alert's type code in the stored
payload (`data.details.type`, for example `WS.W`):

| Suffix | Level |
|---|---|
| `W` | warning |
| `A` | watch |
| `Y` | advisory |
| `S` | statement |

Anything else, or a missing code, is dropped. The implementation must confirm the field path
against a real captured Aeris payload, not trust this document.

**Name.** Aeris sends names in capitals ("WINTER STORM WARNING"). The endpoint returns title case,
with short words lower-case except at the start ("Wind Chill Advisory", "Air Quality Alert",
"Hurricane Force Wind Warning").

**Sections.** NWS products mark their parts as `* WHAT...`, `* WHERE...`, `* WHEN...` and
`* IMPACTS...`, and the actions part as `PRECAUTIONARY/PREPAREDNESS ACTIONS...`. The endpoint
splits on those markers, joins wrapped lines, and leaves the text's own case alone: current NWS
products are mixed case. A product with no markers yields empty `sections` and the cleaned text
in `summary`. Parsing lives in Rust so that it is unit-tested against real products.

**Office.** Read from the payload if Aeris provides it. Otherwise take it from the second line of
`body_full` ("National Weather Service Boulder CO"), or `null`. The page shows the office's town,
"Boulder", by dropping the leading "National Weather Service" and the trailing state code.

### Cancelled alerts: tracking the last successful fetch

`AlertStore::store_alerts` upserts and never deletes (see its documentation). So an alert that the
weather service cancels early stays in the table until its original expiry, and a public page
would keep showing a cancelled warning. The fix:

- A new table `alert_fetches (station_id PK → stations, fetched_at timestamptz NOT NULL)`, added
  in its own migration.
- `store_alerts` sets the station's `fetched_at` to the fetch time **in the same transaction** as
  its upsert, **including when the list is empty**. An empty fetch is how a cancellation arrives.
  Only a successful fetch reaches `store_alerts`, so a failed fetch leaves `fetched_at` alone.
- The endpoint shows an alert only if `alerts.updated_at >= alert_fetches.fetched_at` for its
  station, meaning the most recent successful fetch contained it. It must also not have expired
  (`expires_at` is null or later than now).
- So when Aeris stops listing an alert, it disappears within one fetch period. When fetching fails,
  the last known set stays up until each alert's own expiry, which is safer than going blank in a
  storm.
- Reading needs a capability, because `AlertStore` is write-only. Add a read trait, `AlertReader`,
  to `mw-component` and implement it in `mw-store`, following the `FrozenReads` pattern the
  forecast reader uses.
- Whether `alerts.updated_at` is bumped on an unchanged re-upsert must be checked. The filter
  relies on every alert in a fetch getting that fetch's timestamp. If the current upsert does not
  bump it, change it to, and add a test.

### Not in scope

- **gRPC.** This version serves no live weather data over gRPC. gRPC is only used for ingest
  from stations and between nodes. Alerts are HTTP-only.
- The management console's "last alert fetch" display, which is unchanged.
- Dismissing or hiding alerts per visitor.
- The official NWS per-type colours (Aeris `details.color`). They are stored and not used.
- Push notifications of any kind.

## Errors

| Situation | Behaviour |
|---|---|
| Endpoint unreachable, 5xx, or bad JSON | Keep the last rendered pills and retry at the next 5-minute tick. Nothing is shown to visitors. Log to the console. |
| Database down when the endpoint is called | `503` with the same JSON error shape as the other website endpoints. Handled by the page as above. |
| Aeris disabled | The page never calls the endpoint. If it is called anyway: `200 {"alerts": []}`. |
| Unknown, missing or malformed `station_id` | The same status and body as `/forecast` for the same input. |
| Alert row whose `data` lacks a type code | Dropped from the response, with a `debug` log line naming the alert id. |
| Message with no section markers | Empty `sections` and a `summary` paragraph. |
| No `expires_at` | Shown, reading "until further notice". |
| No `begins_at` | Treated as already in effect. |

## Tests

**Rust, unit:**
- level from the type code: each of the four suffixes, an unknown suffix and a missing code;
- title-casing, including the short-word rule;
- section splitting against at least three real NWS products (winter storm warning, wind advisory,
  special weather statement), one product with no markers, and one with a missing section;
- getting the office from the payload and from `body_full`.

**Rust, against the database** (the existing `mw-store` test harness):
- an expired alert is hidden and an upcoming one is shown;
- an alert absent from the latest fetch is hidden;
- an empty fetch hides everything;
- with no fetch after the last one, alerts stay up until their own expiry;
- the sort order across levels and times;
- `alert_fetches` is written in the same transaction as the upsert;
- `updated_at` advances on an unchanged re-upsert.

**Rust, endpoint:**
- the response shape;
- the `station_id` error cases match `/forecast`;
- `Cache-Control: no-store`.

**JavaScript** (`node --test`):
- top three plus the "+N more" count with 0, 1, 3, 4 and 7 alerts;
- the "until…", "from…" and "until further notice" wording across midnight and across days;
- below 600 px the time is hidden by CSS, so it is not tested here.

**Unchanged:** `crates/mw-web/tests/byte_diff.rs` passes with no new patch.

**Visual check before calling it done:** screenshots of dark and light themes at 1280 px and
390 px with 0, 1 and 5 alerts, the pop-up open on desktop and on a phone, and the "+N more" list.
Check them against the mockups linked above.
