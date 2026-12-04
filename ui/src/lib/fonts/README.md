# Public Sans, self-hosted

The console's only typeface: Public Sans (the US Web Design System's neutral sans), one
variable-weight `woff2`, Latin subset, **26.6 KB** against the 45 KB font budget in
`ui/budget.toml`. Embedded rather than fetched because a station on a LAN with no
internet must still render the admin UI properly, and a font CDN is banned by the budget
gate.

Monospace is used only for typed values, paths and log lines, and comes from the system
stack (`--font-mono` in `app.css`), so it costs nothing.

Sourced from Google Fonts' `latin` subset of the variable font. Licence: SIL Open Font
License 1.1, in `LICENSE`.
