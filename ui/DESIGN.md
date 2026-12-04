---
name: RemoteWeather management console
description: A quiet white console where a problem and everything it holds up sit side by side.
colors:
  bg: "#ffffff"
  bg-side: "#f4f5f7"
  bg-sunk: "#f7f8fa"
  bg-hover: "#eceef2"
  ink: "#111418"
  ink-2: "#4e5662"
  ink-3: "#6b7380"
  rule: "#dde1e6"
  rule-strong: "#111418"
  field-border: "#b9c0c9"
  accent: "#1d5c3a"
  accent-hover: "#16482d"
  accent-ink: "#ffffff"
  accent-soft: "#e7f2ec"
  link: "#1d5c3a"
  ok: "#1a8a43"
  wait: "#64748b"
  warn: "#e0a200"
  warn-ink: "#8a5f00"
  bad: "#d92d20"
  off: "#9aa1ab"
  ok-soft: "#e9f6ee"
  wait-soft: "#f1f3f6"
  warn-soft: "#fdf6dc"
  bad-soft: "#fdeeed"
  bg-dark: "#14171b"
  bg-side-dark: "#1b1f24"
  bg-sunk-dark: "#191c21"
  bg-hover-dark: "#252a31"
  ink-dark: "#e8ebef"
  ink-2-dark: "#b1b8c2"
  ink-3-dark: "#8f97a3"
  rule-dark: "#2c323a"
  rule-strong-dark: "#c9ced6"
  field-border-dark: "#48505b"
  accent-dark: "#2e7d52"
  accent-hover-dark: "#36905f"
  accent-ink-dark: "#ffffff"
  accent-soft-dark: "#1a2c22"
  link-dark: "#a8c8b5"
  ok-dark: "#4cc77a"
  wait-dark: "#9aa6b8"
  warn-dark: "#f2c14b"
  bad-dark: "#ff6b61"
  off-dark: "#9aa1ab"
  ok-soft-dark: "#18301f"
  wait-soft-dark: "#2c2238"
  warn-soft-dark: "#362817"
  bad-soft-dark: "#3a1f1d"
typography:
  title:
    fontFamily: "Public Sans, system-ui, -apple-system, Segoe UI, sans-serif"
    fontSize: "1.625rem"
    fontWeight: 700
    lineHeight: 1.2
    letterSpacing: "-0.015em"
  headline:
    fontFamily: "Public Sans, system-ui, -apple-system, Segoe UI, sans-serif"
    fontSize: "1.125rem"
    fontWeight: 650
    lineHeight: 1.3
    letterSpacing: "-0.005em"
  body:
    fontFamily: "Public Sans, system-ui, -apple-system, Segoe UI, sans-serif"
    fontSize: "0.9375rem"
    fontWeight: 400
    lineHeight: 1.5
    fontFeature: "tnum"
  body-strong:
    fontFamily: "Public Sans, system-ui, -apple-system, Segoe UI, sans-serif"
    fontSize: "0.9375rem"
    fontWeight: 600
    lineHeight: 1.5
  small:
    fontFamily: "Public Sans, system-ui, -apple-system, Segoe UI, sans-serif"
    fontSize: "0.8125rem"
    fontWeight: 400
    lineHeight: 1.5
  label:
    fontFamily: "Public Sans, system-ui, -apple-system, Segoe UI, sans-serif"
    fontSize: "0.8125rem"
    fontWeight: 700
    letterSpacing: "0.07em"
  literal:
    fontFamily: "ui-monospace, SF Mono, Menlo, Consolas, monospace"
    fontSize: "0.92em"
rounded:
  sm: "4px"
  md: "6px"
  overlay: "10px"
spacing:
  "1": "4px"
  "2": "8px"
  "3": "12px"
  "4": "16px"
  "5": "24px"
  "6": "32px"
  "7": "48px"
  "8": "64px"
components:
  button:
    backgroundColor: "{colors.bg}"
    textColor: "{colors.ink}"
    typography: "{typography.body-strong}"
    rounded: "{rounded.md}"
    padding: "0 14px"
    height: "36px"
  button-hover:
    backgroundColor: "{colors.bg-hover}"
  button-primary:
    backgroundColor: "{colors.accent}"
    textColor: "{colors.accent-ink}"
    typography: "{typography.body-strong}"
    rounded: "{rounded.md}"
    padding: "0 14px"
    height: "36px"
  button-primary-hover:
    backgroundColor: "{colors.accent-hover}"
  button-danger:
    backgroundColor: "{colors.bad}"
    textColor: "#ffffff"
    rounded: "{rounded.md}"
    height: "36px"
  button-quiet:
    backgroundColor: "transparent"
    textColor: "{colors.accent}"
    padding: "0 8px"
    height: "36px"
  button-quiet-hover:
    backgroundColor: "{colors.accent-soft}"
  button-sm:
    typography: "{typography.small}"
    padding: "0 10px"
    height: "30px"
  input:
    backgroundColor: "{colors.bg}"
    textColor: "{colors.ink}"
    rounded: "{rounded.md}"
    padding: "0 10px"
    height: "36px"
    width: "28rem"
  input-disabled:
    backgroundColor: "{colors.bg-sunk}"
    textColor: "{colors.ink-3}"
  section-heading:
    textColor: "{colors.ink}"
    typography: "{typography.label}"
  notice-danger:
    backgroundColor: "{colors.bad-soft}"
    rounded: "{rounded.md}"
    padding: "12px 16px"
  notice-warning:
    backgroundColor: "{colors.warn-soft}"
    rounded: "{rounded.md}"
    padding: "12px 16px"
  notice-info:
    backgroundColor: "{colors.wait-soft}"
    rounded: "{rounded.md}"
    padding: "12px 16px"
  notice-success:
    backgroundColor: "{colors.ok-soft}"
    rounded: "{rounded.md}"
    padding: "12px 16px"
  notice-neutral:
    backgroundColor: "{colors.bg-sunk}"
    rounded: "{rounded.md}"
    padding: "12px 16px"
  sidebar:
    backgroundColor: "{colors.bg-side}"
    width: "240px"
---

# Design System: RemoteWeather management console

Recorded from the shipped code in `ui/src` (tokens in `src/app.css`, components in `src/lib/ui` and `src/lib/components`). When this file and the code disagree, the code is right and this file is stale.

## Overview

**Creative North Star: "The Surface Analysis Chart"**

A quiet white page, like the margin of a weather chart: black type, thin rules, small uppercase labels, and colour only where something has a state. The console's one big idea is cause beside effect: when something is broken, the problem and the list of things waiting on it sit side by side, so "what is broken and why" is one glance. Any page whose item is waiting on something else repeats that arrangement.

Pages are flat and ruled, not boxed. Sections are separated by space and a black hairline under an uppercase heading. The only forest green is for things you can click. Green, slate grey, amber, red and grey mean running, waiting, limited, stopped and off, and each comes with its own shape and its own word so nobody has to tell colours apart.

Words are plain. Every label and hint comes from `src/lib/copy/*.ts`; internal names never reach the screen.

**Key Characteristics:**
- White ground, light grey sidebar, near-black ink, thin grey rules.
- One forest green for actions and links; state colours carry meaning only.
- One drawn mark per state, the same at every size, always next to a word.
- Public Sans with tabular figures; three text sizes plus a page title.
- Flat: no cards, no shadows except things that float over the page (dialogs, toasts, the go-to-page box).

## Colors

A neutral grey-and-ink scheme with one forest green and five state colours, each with a pale tint for backgrounds. Every colour has a light value and a dark value; dark applies with the system setting unless the owner picks Light, and `data-theme='dark'` forces it.

### Primary
- **Action Forest** (`accent`): buttons that do the main thing, switches, checkboxes. Darker on hover (`accent-hover`). Its pale tint (`accent-soft`) is the hover ground for quiet buttons, the glow around a focused field, and text selection.
- **Link** (`link`): text links and the focus ring. Same forest green as buttons in light mode; in dark mode a soft sage (#a8c8b5) while buttons stay solid dark green (#2e7d52) with white text, because a light green fill or green text reads poorly on black.

### Neutral
- **White Ground** (`bg`): the page and every control's fill.
- **Sidebar Grey** (`bg-side`): the sidebar and the phone top bar. Nothing else.
- **Sunk Grey** (`bg-sunk`): disabled fields, neutral notices, copyable values.
- **Hover Grey** (`bg-hover`): hover on default buttons and sidebar links; empty meter track.
- **Ink** (`ink`): body text and headings. **Ink 2** (`ink-2`): secondary text, hints, table headings. **Ink 3** (`ink-3`): the quietest text: counts, placeholders, units.
- **Rule** (`rule`): hairlines between rows and around notices. **Ink Rule** (`rule-strong`): the line under every section heading; it is the same as ink.
- **Field Border** (`field-border`): the edge of inputs and default buttons.

### State colours and their marks

Each state has a colour, a pale tint for notice backgrounds, and a drawn mark (`StatusMark`). Component code uses the tone names in the left column.

| Tone (code) | Colour | Means | Mark |
|---|---|---|---|
| `success` | green `ok` | running, fine | filled dot |
| `info` | slate grey `wait` | waiting on something else | filled diamond |
| `warning` | traffic-light amber `warn` (words in darker `warn-ink`) | limited, retrying, needs a look | half-filled circle |
| `danger` | red `bad` | stopped, broken | filled square, slightly rounded |
| `neutral` | grey `off` | off, not set up | empty ring |

While something is in progress, a spinner takes the mark's place.

**The Shape-And-Word Rule.** A state is never shown by colour alone. Use `<Status tone label>` (mark plus word, optional sentence underneath) or at minimum `<StatusMark>` beside text that names the state.

**The Forest-Is-For-Clicking Rule.** Forest green means "you can act on this". Do not use it for state, decoration, or emphasis; state colours never go on buttons except the red danger button for destructive actions.

## Typography

**Font:** Public Sans (self-hosted variable font, weights 100 to 900), falling back to the system sans.
**Literal values:** the system monospace, only for things the owner might copy or compare character by character: addresses, keys, raw error text, log lines.

**Character:** a plain, government-sign sans with even figures. Rank comes from weight and colour, not from many sizes.

### Hierarchy
- **Page title** (700, 26px, line 1.2, tightened slightly): the `h1` in `PageHeader`. One per page.
- **Headline** (650, 18px, line 1.3): `h2` outside sections, e.g. a dialog title.
- **Body** (400, 15px, line 1.5): everything else. Bold body (600) for labels, buttons, row names; 650 for notice titles and `h3`.
- **Small** (400, 13px): hints, table column headings, sub-lines in table cells, counts.
- **Section label** (700, 13px, uppercase, spaced 0.07em): section headings only.

Readable text runs no wider than about 68 characters (page descriptions, hints, "More about this" text).

**The Three-Sizes Rule.** Text comes in 13, 15 and 18px plus the 26px page title. A new level of importance is made with weight or ink colour, not a new size.

**The Even-Figures Rule.** Tabular figures are on for the whole page so readings and counts line up in columns. Do not turn them off.

## Layout

- **Shell.** A 240px grey sidebar (setup order: Overview, Stations, Storage, Website, Sharing, each with its state word, then the System pages) and a white content area padded 32px top and 48px sides.
- **Two content widths, chosen by the shell from the address, never by the page.** List and overview pages run up to 1200px (`--content-max`). Settings and detail pages (a single station, storage destination, sharing service, website, and the Administrator, Advanced and This machine pages) are one column at 640px (`--form-max`), so the header, tabs, notices and form share one right edge. A new settings page gets this by adding its path to the `narrow` pattern in `AppShell.svelte`.
- **Spacing** uses the eight-step scale (4, 8, 12, 16, 24, 32, 48, 64px). Common distances: 48px between sections, 32px under the page header and under tabs, 24px between fields in a form, 16px between fields side by side and under a section heading, 8px between buttons.
- **Forms** (`.form`) stack fields in one column at 640px. `.form-row` puts short related fields side by side and wraps them on narrow screens. Actions (`.actions`) come last.
- **Field widths.** A text field or menu stops at 28rem; number fields stop at 11rem; fields inside a `.form-row` and text areas fill their space. Narrow them further with `.w-xs` (7rem, a port), `.w-sm` (12rem), `.w-md` (22rem).
- **Key/value lists** (`.facts`): label column and value column; long values wrap anywhere.
- **Cause beside effect.** On the Overview, a problem sits in a two-thirds column (what broke, the sentence, the fix button) with a one-third "Waiting because of this" list to its right, divided by a vertical hairline. Storage, Website and Sharing follow in three ruled columns. Below 1000px both stack.

### Phones
- At 900px and below the sidebar disappears and a sticky 56px grey top bar with a menu button takes its place; content padding drops to 24px top and 16px sides.
- At 720px and below every control grows to 44px tall, key/value lists become a single column, and notice buttons drop under the text.
- Nothing may be wider than the screen. Tables go inside the shared `.scroll` wrapper in `app.css` so they scroll sideways on their own; tab rows scroll sideways without a scrollbar.

## Elevation & Depth

Flat. Structure comes from rules and space, not boxes or shadows. Only things that float over the page cast a shadow, all using one overlay shadow (`0 12px 32px` soft ink at 18% plus a tight `0 2px 6px`; a single darker shadow in dark mode): dialogs, toasts, and the go-to-page box. The switch knob has a tiny 1px shadow so it reads as a knob.

**The Only-Floating-Things-Cast-Shadows Rule.** If it sits in the page, it has no shadow.

## Shapes

Gently rounded corners (6px) on buttons, fields, notices and the focus ring. Small things use 4px (meter bar, keyboard hint); the floating go-to-page box uses 10px. Marks are tiny drawn shapes, not icons from a set. Lines are 1px hairlines; the two heavier lines are the 2px underline on the current tab and the 2px coloured top line on an Overview problem, in that problem's state colour.

## Components

All shared pieces are exported from `$lib/ui` (`Dialog, Empty, Field, Meter, Notice, PageHeader, Section, Spinner, Status, StatusMark, SubNav, Switch, Toaster, toast`). Buttons, fields and tables are plain elements with classes from `app.css`.

### Page anatomy (top to bottom)
1. **`PageHeader`**: optional back link (small, grey, with a chevron), the page title, an optional status line, an optional description, and page-level buttons on the right.
2. **`SubNav`**: tabs for a thing's sub-pages, as real links. The current tab is ink with a 2px ink underline; others are grey.
3. **Notices** that apply to the whole page.
4. **`Section`s**: each has a small uppercase heading sitting on a 1px ink rule, an optional count in grey, optional buttons at the right of the heading line, then its content. 48px between sections.
5. **Actions** at the end of the form.

### Buttons
- **Shape:** 36px tall (44px on phones), 6px corners, bold body text.
- **Default:** white with a grey border; grey on hover.
- **Primary:** forest green with white text; darker green on hover. One per group, and it comes first.
- **Danger:** red, for deleting. Lives on its own, normally behind a confirm dialog.
- **Quiet:** forest-green text, no border; pale green on hover. For minor in-place actions.
- **Small** (`btn-sm`): 30px, small text, for buttons in section headings and table rows.
- Disabled buttons go to half opacity.

### Save, preview, confirm
On settings pages, Save does not commit straight away. It asks the server what the change will do, then the Save button is replaced, in place, by a neutral notice stating the consequence in one sentence ("This will restart ..."), with the real confirm button (primary, first) and a cancel button beside it. Deleting works the same way through a dialog. Follow `stations/[key]/+page.svelte` with `StationForm`'s `confirm` slot.

### Inputs / Fields
- **Every control goes through `<Field copy={...}>`**: bold label, the control, a one-line hint in small grey text, optional "More about this" disclosure, and the error in small bold red. Hint and error are wired to the control for screen readers.
- **Style:** white, 1px grey border, 6px corners, 36px tall. Border darkens on hover; on focus the border turns forest green with a 3px pale-forest green glow. Invalid fields get a red border. Disabled fields are sunk grey with quiet text.
- Checkboxes and radios are 16px and forest green. On/off settings use `Switch`.

### Notices
`Notice` is an inline message on a pale tint of its state colour with a faint border of the same colour, 6px corners, the state mark at the left, a bold title, grey body, and optional buttons at the right. Use `role="alert"` for failures. Tones: `danger`, `warning`, `info` (waiting), `success`, `neutral` (save preview). `FailureNotice` is the standard way to show a failed request.

### Tables
`.table`: full width, no outer border, small grey column headings, hairline under every row, 12px row padding. Right-align numbers (`.num`) and trailing buttons (`.end`). A grey second line inside a cell uses `.sub`. The row's name links to its page in bold ink (`.rowlink`). Always wrap a table in `.scroll`.

### Navigation (sidebar)
Grey ground, hairline on the right. Links are ink on grey; hover is a darker grey; the current page is a white pill with a faint outline. Each top-level section shows its worst state (mark plus a short word) on the right. The footer shows the live-connection state (same marks as every other state) and the theme menu.

### Other pieces
- **`Status`**: mark plus state word in the state colour, optional sentence underneath in small grey.
- **`Empty`**: a plain title, one line of grey text, and one action; no illustration.
- **`Meter`**: an 8px bar; green under half, amber from half, red from 80%.
- **`CopyField`**: a literal value on sunk grey in monospace with a copy button.
- **`Dialog`** and **toasts**: the only floating surfaces; overlay shadow, page dimmed behind dialogs.

## Do's and Don'ts

### Do:
- **Do** start every page with `PageHeader`, group content in `Section`s, and end forms with primary-first `.actions`.
- **Do** show every state as mark plus word, using the five tones above.
- **Do** put every string in `src/lib/copy/*.ts`, every field label and hint through `Field`, hints as one plain line of 90 characters or fewer. `cargo xtask gate-ui-copy` fails the build on internal terms (component, sink, controller, spool, capability, device, engine, and the rest of its list).
- **Do** wrap every table in `.scroll`, and check the page at phone width: 44px controls, nothing wider than the screen.
- **Do** use tokens (`var(--ink-2)`, `var(--space-5)`) rather than raw colours and sizes.
- **Do** put the blocked items beside the problem whenever an item is waiting on something else.

### Don't:
- **Don't** put cards inside cards, or box sections at all; a section is a heading on a rule.
- **Don't** build stat tiles or big-number dashboards; readings go in tables and key/value lists.
- **Don't** use a thick coloured stripe down one side of a box to signal state. Use a notice tone or a mark.
- **Don't** use decorative gradients. (The shell's `linear-gradient` is a hard edge that paints the sidebar's grey down a long page, not a fade.)
- **Don't** use monospace except for literal values the owner might copy or compare.
- **Don't** add shadows to anything that does not float over the page.
- **Don't** add small uppercase labels above page titles; the uppercase label belongs only to section headings.
- **Don't** use forest green for state or a state colour for a regular button.
