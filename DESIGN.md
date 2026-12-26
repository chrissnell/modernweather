---
name: ModernWeather station page
description: The public page for one home weather station, in the iOS app's navy and papaya.
colors:
  navy: "#003049"
  papaya: "#fdf0d5"
  secondary: "rgb(253 240 213 / 0.75)"
  body: "rgb(253 240 213 / 0.85)"
  card: "rgb(253 240 213 / 0.07)"
  card-border: "rgb(253 240 213 / 0.1)"
  hairline: "rgb(253 240 213 / 0.16)"
  highlight: "rgb(253 240 213 / 0.12)"
  today: "rgb(253 240 213 / 0.08)"
  wind: "#9cc3dc"
  live: "#ff5a5f"
  sun: "#ffaa00"
  good: "#3ecf8e"
  fair: "#f5d547"
  bad: "#ff5a5f"
  chart-temperature: "#e8505b"
  chart-pressure: "#e0787a"
  chart-feels: "#ffaa00"
  chart-dew: "#99bbdd"
  chart-humidity: "#fdf0d5"
  chart-wind: "#8db8d6"
  chart-rain: "#2fb3c4"
  chart-snow: "#5fd3e8"
typography:
  display:
    fontFamily: "Roboto Slab, ui-serif, Georgia, serif"
    fontSize: "clamp(84px, 9vw, 112px)"
    fontWeight: 800
    lineHeight: 0.85
    letterSpacing: "-0.03em"
  headline:
    fontFamily: "Roboto Slab, ui-serif, Georgia, serif"
    fontSize: "19px"
    fontWeight: 700
    lineHeight: 1.25
  figure:
    fontFamily: "Roboto Slab, ui-serif, Georgia, serif"
    fontSize: "17px"
    fontWeight: 500
  value:
    fontFamily: "system-ui, -apple-system, Segoe UI, Roboto, Helvetica Neue, sans-serif"
    fontSize: "18px"
    fontWeight: 500
  body:
    fontFamily: "system-ui, -apple-system, Segoe UI, Roboto, Helvetica Neue, sans-serif"
    fontSize: "15px"
    fontWeight: 400
    lineHeight: 1.4
    fontFeature: "tnum"
  label:
    fontFamily: "system-ui, -apple-system, Segoe UI, Roboto, Helvetica Neue, sans-serif"
    fontSize: "12px"
    fontWeight: 600
    letterSpacing: "0.12em"
  caption:
    fontFamily: "system-ui, -apple-system, Segoe UI, Roboto, Helvetica Neue, sans-serif"
    fontSize: "12px"
    fontWeight: 400
rounded:
  bar: "3px"
  control: "8px"
  segmented: "9px"
  card: "12px"
spacing:
  gutter: "clamp(16px, 2.8vw, 40px)"
  row: "8px"
  section: "clamp(36px, 4vw, 56px)"
  column: "40px"
components:
  segmented:
    backgroundColor: "{colors.card}"
    rounded: "{rounded.segmented}"
    padding: "3px"
  segmented-option:
    textColor: "{colors.secondary}"
    typography: "{typography.label}"
    padding: "4px 11px"
    height: "28px"
  segmented-option-selected:
    backgroundColor: "{colors.papaya}"
    textColor: "{colors.navy}"
  chart-card:
    backgroundColor: "{colors.card}"
    rounded: "{rounded.card}"
    padding: "10px 12px 6px"
  alert:
    backgroundColor: "color-mix(in srgb, {colors.wind} 12%, transparent)"
    rounded: "{rounded.card}"
    padding: "9px 16px"
  nav-link:
    textColor: "{colors.secondary}"
    rounded: "{rounded.control}"
    padding: "6px 10px"
  nav-link-current:
    backgroundColor: "{colors.highlight}"
    textColor: "{colors.papaya}"
  icon-button:
    backgroundColor: "{colors.card}"
    textColor: "{colors.papaya}"
    rounded: "{rounded.control}"
    size: "36px"
---

# Design System: ModernWeather station page

## Overview

**Creative North Star: "The app, on a web page"**

The page looks like the RemoteWeather iOS app (`BrandPalette.swift`): papaya text on deep navy, Roboto Slab for the numbers people come for, the platform's own sans for everything else. It is a single long page, read top to bottom: the current reading and forecast first, then alerts, snow, rain, air and radar, then charts and all-time records.

It is dense but calm. Sections are separated by thin hairlines and small capital headings, not by boxes. Boxes (cards) are kept for things you can open or that frame a plot or map: alerts, charts, the radar.

Every item listed in `web/INVENTORY.md` stays on the page. An item may hide only when its station or sensor is missing.

**Key Characteristics:**
- Navy only. There is no light theme.
- One cream text colour at four strengths; one light blue for wind and links.
- Status colours are traffic lights: green, amber, red.
- Slab serif for the big temperature, section titles and featured numbers; sans for the rest.
- Panels sized to what they hold.

## Colors

Navy ground, papaya ink, and a few signal colours that each mean one thing.

### Primary
- **Navy** (`navy`): the page background and the text on a selected segmented option. Also the translucent backing of the pinned bar and phone tab bar.
- **Papaya** (`papaya`): main text and numbers. Every quieter neutral is papaya at lower strength.

### Secondary
- **Wind blue** (`wind`): the wind dial arc and petals, links, focus rings, forecast precipitation bars, the radar slider. The page's one accent.

### Tertiary
- **Live red** (`live`): the pulsing live dot, the dial's direction marker, and warning-level alerts. Always next to words.
- **Sun amber** (`sun`): watch-level alerts. Always next to words.

### Neutral
- **Secondary text** (`secondary`): labels, units, ages, notes.
- **Body text** (`body`): longer reading text (forecast detail, alert text).
- **Card** / **Card border** (`card`, `card-border`): the fill and edge of charts, radar and buttons.
- **Hairline** (`hairline`): the lines under headings and between rows.
- **Highlight** (`highlight`): the current nav link and hovered buttons.
- **Today** (`today`): the tint behind today's forecast column.

Under "more contrast" every papaya strength goes up and the signal colours get lighter; text becomes full papaya.

### Status
- **Good** (`good`), **Fair** (`fair`), **Bad** (`bad`, same red as live).

### Charts
Each measurement keeps its own line colour (`chart-*`): temperature red, feels-like amber dashed, dew point blue dotted, humidity papaya, pressure soft red, wind blue, rain teal bars, snow cyan. Air-quality charts draw their thresholds in the status colours.

The forecast temperature band uses its own cold-to-hot ramp (violet at 10°F through blue, green, yellow, orange to red at 105°F). It shows temperature, not status.

### Named Rules
**The Navy Only Rule.** One dark navy theme. Never add a light theme or a theme switch.

**The Traffic Light Rule.** Status is green (good), amber (fair) or red (bad), nothing else. The word beside it ("Excellent", "Moderate", "Poor", "Hazardous", "Low") carries the finer grade. Never bronze, purple or royal blue for a status.

**The Borrowed Palette Rule.** Colours come from the iOS app's palette. A new colour needs a matching one in `BrandPalette.swift` first.

## Typography

**Display Font:** Roboto Slab (variable, self-hosted), with Georgia and serif as fallback
**Body Font:** the system sans (`system-ui`, -apple-system, Segoe UI, Roboto)
**Icon Font:** Weather Icons, for forecast conditions, precipitation and the moon

**Character:** a sturdy slab for the numbers and titles, the reader's own system font for everything they read around them, as the app uses SF. All numbers use tabular figures so they don't jump as they update.

### Hierarchy
- **Display** (`display`): the current temperature, once per page.
- **Headline** (`headline`): section titles: Forecast, Radar, Charts, All-time records, and the error page title.
- **Figure** (`figure`, slab 500): featured numbers: record values, the dial's speed (22px), the pinned bar's temperature (20px), forecast high/low labels (600, 13px), the radar frame time (13px).
- **Value** (`value`): readings in the Conditions, Snow, Rain and Air grids.
- **Body** (`body`): default text. The forecast headline is the same sans, a little larger (600, 16px).
- **Label** (`label`, uppercase): group headings (Conditions, Snow, Rain, Air quality), the site name, the live state, alert section names.
- **Caption** (`caption`): cell labels, status words (600), footer, chart readouts.

### Named Rules
**The Slab For Numbers Rule.** Roboto Slab is for the big temperature, section titles and featured numbers. Everything else is sans.

**The Wind Caption Rule.** The wind line under the dial reads "From SE 135° · Gusts 19 MPH": direction word, bearing, a middle dot, gusts with the unit in capitals. "Calm" when calm.

## Layout

A single centred column up to 1680px wide, with a gutter of `spacing.gutter` on each side. Sections stack with `spacing.section` between them (36 to 56px, growing with the window); side-by-side reading groups have 40px between them.

- **Top row:** Now (400 to 500px wide) beside the Snow, Rain and Air grids, with a thin hairline between them. Stacks under 1100px, with the hairline running across.
- **Below it, each on its own full-width row:** alerts, forecast, radar, charts, all-time records. The radar map is wide and short (3:1; 16:11 on phones).
- **Reading grids:** three columns; air quality spreads to six when snow and rain sit above it, and drops back to three when narrow. Two columns under 520px.
- **Charts:** as many 300px-minimum cards per row as fit.
- **Records:** as many 280px-minimum columns as fit.
- **Phones (under 640px):** section links move to a tab bar fixed at the bottom; the page gets extra bottom padding so nothing hides under it.
- **Pinned bar:** once the temperature scrolls off, a 48px bar slides down with the site name, the temperature and section links. Its background runs the full window width; its contents line up with the page.

**The Fit The Data Rule.** Panels are sized to what they hold. Don't stretch a panel to match a neighbour or pad it with empty space.

**The Nothing Dropped Rule.** Every row in `web/INVENTORY.md` must stay on the page. A row may hide only when its station or sensor is missing.

## Elevation & Depth

Flat. There are no drop shadows. Depth comes from papaya tints over navy: cards at 7%, the today column at 8%, highlight at 12%. The pinned bar and tab bar sit on 92 to 94% navy with a 12px blur. The only glow is the live dot's red pulse ring.

## Shapes

Rounded but not soft: 12px on cards (alerts, charts, radar), 8px on buttons and nav links, 9px on the segmented control with 6px options inside, 3px on bars. Rows and headings are marked by 1px hairlines along the bottom, not boxes. Small round dots mark live status and forecast highs and lows.

## Components

### Segmented control
The range picker for the forecast (10 days / 24 hours) and charts (24 hours to 1 year). A faint card-tinted track; the chosen option turns solid papaya with navy text. Unchosen options are secondary text that brightens on hover. Taller (36px) on touch screens.

### Reading grid (Cells)
A label heading over a hairline, then label-over-value cells, each with its own hairline underneath. A status word may follow the value in its traffic-light colour.

### Wind dial
The app's dial: a 270° speed track, gusts as a fainter arc, the last hour's 16-petal rose in wind blue inside a thin compass ring, a red marker pointing in from where the wind comes, and the speed in slab in the centre. The caption follows the Wind Caption Rule.

### Forecast
A sans headline with a short detail line, with no box around them, then a scrolling strip of columns: condition icon, a filled temperature band with high and low labels, day names, and precipitation bars with chance. Today's column is tinted. Edges fade where more days are off-screen. A dashed line marks freezing.

### Alerts
Collapsible cards filled with a 12% tint of their level: red for warnings, amber for watches, wind blue for the rest. No outline, except when the reader asks for more contrast. Browsers that can't mix the tint show the plain card fill. An outline icon, the name and the time on one line; opening shows timing, source, sections and the full NWS text.

### Chart card
A card with the chart's title, the latest or hovered value on the right, a small key when there's more than one line, and the plot.

### Navigation
Pinned top bar on wider screens, bottom tab bar on phones. Links are secondary text; the current section gets a highlight pill and full papaya.

### Icon button
The radar's play and jump-to-latest buttons: 36px square (44px on touch), card fill and border, highlight on hover, faded when disabled.

## Do's and Don'ts

### Do:
- **Do** keep the page navy with papaya text.
- **Do** take any new colour from the iOS app's `BrandPalette.swift`.
- **Do** colour status green, amber or red and put the grade in the word beside it.
- **Do** use Roboto Slab for the big temperature, section titles and featured numbers, and the system sans for everything else.
- **Do** write the wind caption as "From SE 135° · Gusts 19 MPH".
- **Do** size each panel to its data.
- **Do** keep every item in `web/INVENTORY.md` on the page.
- **Do** keep wind blue for focus rings and links.

### Don't:
- **Don't** add a light theme or a theme switch.
- **Don't** use bronze, purple or royal blue for a status.
- **Don't** add drop shadows; use tints and hairlines.
- **Don't** put Roboto Slab on labels or long text.
- **Don't** stretch or pad a panel to line it up with its neighbour.
- **Don't** remove an inventory item because it is hard to fit.
