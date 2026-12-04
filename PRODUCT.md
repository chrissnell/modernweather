# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Users

Two audiences on one screen:

- **Hobbyist station owners** who run RemoteWeather at home: a Davis, Campbell, Ambient or
  AirGradient station on a Pi or a small server, a weather website on their own domain, and
  usually uploads to Weather Underground, PWS Weather or APRS/CWOP.
- **Technical operators** (homelab and amateur-radio people, the owner among them) who know what a
  serial port, a TNC or TimescaleDB is and want to get to the setting fast.

Both have to deal with the technical parts. Every install needs a PostgreSQL/TimescaleDB connection,
serial or network station settings and TLS certificates, so the UI can't hide them. It has to make
them easy to handle.

## Product Purpose

This is the admin console embedded in the `modernweather` daemon. It is not the public weather
website. Admins use it to:

1. connect weather stations (hardware),
2. connect storage (the weather database, and links to and from other RemoteWeather instances),
3. publish a weather website and share data with outside services,
4. answer "is this actually working?" at any time.

The work follows that order: stations, then storage, then website and sharing. Success: a new install
gets from first-run to readings arriving in a few minutes, and on any later visit the admin can tell
at a glance whether anything is broken and what's causing it.

## Positioning

The console tells the truth about running state, not only stored configuration. Every save reports
whether the change is live (a configuration generation compared against each component's applied
generation). Failures are grouped by root cause ("the weather database is down, so these 5 things
are waiting"), not shown as a wall of separate errors.

## Operating Context

- Mostly desktop: setup happens at a desk. A phone has to work well enough to check status or fix a
  setting from the garden.
- Single administrator account, session-cookie auth, first run claimed with a one-time console
  setup code.
- Served by the daemon itself, often on a LAN-only Pi with no internet: no CDN, self-hosted fonts,
  a small bundle budget (`ui/budget.toml`).
- Live data arrives over SSE (`/api/v1/events`): component state, logs, readings.

## Capabilities and Constraints

- Stack: SvelteKit 2 + `adapter-static` SPA, Svelte 5 runes, TypeScript, generated OpenAPI client
  (`openapi-fetch`). Keep Svelte. **Drop the `@chrissnell/chonky-ui` toolkit entirely.**
- Saving applies at once; there is no staging area. The UI shows the system catching up
  (restarting → live, or "saved but waiting / failed" with Undo).
- Turning something off is a config change, not a runtime stop button. Run-now and restart are
  the only runtime controls.
- Plain-language rule: internal terms (component, sink, controller, spool, capability…) never reach
  the screen. Exceptions: APRS/CWOP, callsign, baud rate, hostname, port and TLS keep their own names.
  The copy lives in `ui/src/lib/copy/` and is linted.
- The six-section structure (Home, Stations, Sharing, Website, Data storage, System) isn't
  sacred. The owner is open to rethinking navigation as long as it follows the real workflow.
- Station form: type first, then only the fields that type needs. Test connection sits next to Save.

## Product Principles

1. **Show running state, not stored config.** Every status shown is what's running now.
2. **One problem, one message.** Roll failures up to their root cause.
3. **Short words, few of them.** Labels and hints are brief. Explanations sit behind a disclosure,
   not in front of the task.
4. **Follow the workflow.** Stations → storage → website & sharing; the UI follows that order.
5. **Powerful without clutter.** Technical settings are there and reachable, but not crammed onto
   every page.

## Accessibility & Inclusion

Keyboard reachable throughout; status is never shown by colour alone (every badge has a word);
respects `prefers-reduced-motion`; 44px touch targets on phone; both light and dark themes.
