# App-level components

Built from the primitives in `../ui/`, each owning one product concept:

| Component | What it is |
|---|---|
| `AppShell` | sidebar in setup order with per-section state, connection indicator, theme menu, ⌘K page finder, phone drawer |
| `StatusBadge` | a running thing's state as the server words it (`badge.label` / `badge.tone`) |
| `ScheduleLine` | "Uploads every 10 minutes. Last run 2 min ago…" |
| `CheckResult` | one diagnostic check as a row: what it checks, result, Run, details |
| `CopyField` | a value to copy exactly, with a fallback for plain-http clipboard refusal |
| `FirstRunChecklist` | the resumable getting-started list on Overview |

Generic controls and layout pieces (buttons are classes in `app.css`; `Field`, `Switch`,
`Dialog`, `Notice`, `Section`, `PageHeader`, `Status`…) live in `../ui/`.
