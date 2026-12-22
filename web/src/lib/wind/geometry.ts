// The wind dial's geometry in its 140 × 140 design space, ported from the iOS app's
// WindDial.swift so the two dials are the same drawing. Angles are compass degrees: 0 is up
// (north), increasing clockwise.

export const DESIGN = 140;
export const CENTER = { x: 70, y: 70 };

export const TRACK_RADIUS = 62;
export const TRACK_WIDTH = 6;
/** The track starts bottom-left and sweeps 270° clockwise over the top. */
export const TRACK_START = 225;
export const TRACK_SWEEP = 270;

export const COMPASS_RADIUS = 55;
export const TICK_INNER_RADIUS = 51;

export const PETAL_INNER = 22;
export const PETAL_MAX = 50;
/** Every non-empty petal is at least this long, so a trace still shows. */
export const PETAL_MIN_LENGTH = 4;
/** Half a petal's angular width; the 22.5° bins leave a small gap. */
export const PETAL_HALF_WIDTH = 9;
export const BIN_COUNT = 16;

export const MARKER_TIP = 45;
export const MARKER_BASE = 56.4;
export const MARKER_HALF_BASE = 7.9;

/** Bottom-centre anchors for "0" and the scale maximum, under the gap's ends. */
export const ZERO_LABEL = { x: 28.2, y: 135 };
export const MAX_LABEL = { x: 111.8, y: 135 };

export interface Point {
  x: number;
  y: number;
}

export function point(compassDegrees: number, radius: number, center: Point = CENTER): Point {
  const r = (compassDegrees * Math.PI) / 180;
  return { x: center.x + radius * Math.sin(r), y: center.y - radius * Math.cos(r) };
}

/** The compass angle on the track for a value on a 0…`scaleMax` scale, clamped to the track. */
export function trackAngle(value: number, scaleMax: number): number {
  if (!(scaleMax > 0) || !Number.isFinite(value)) return TRACK_START;
  return TRACK_START + TRACK_SWEEP * fraction(value, scaleMax);
}

export function fraction(value: number, scaleMax: number): number {
  if (!(scaleMax > 0) || !Number.isFinite(value)) return 0;
  return Math.min(Math.max(value / scaleMax, 0), 1);
}

/** The centre angle of rose bin `index` (0 = N, 4 = E, 8 = S, 12 = W). */
export function binCenterAngle(index: number): number {
  return (index * 360) / BIN_COUNT;
}

export function petalOuterRadius(share: number): number {
  const s = Math.min(Math.max(share, 0), 1);
  return PETAL_INNER + PETAL_MIN_LENGTH + (PETAL_MAX - PETAL_INNER - PETAL_MIN_LENGTH) * s;
}

export function petalOpacity(share: number, range: readonly [number, number]): number {
  const s = Math.min(Math.max(share, 0), 1);
  return range[0] + (range[1] - range[0]) * s;
}

const f = (n: number) => +n.toFixed(3);

/** The annular sector for rose bin `index` as SVG path data, or `undefined` when empty. */
export function petalPath(index: number, share: number): string | undefined {
  if (!(share > 0) || !Number.isFinite(share)) return undefined;
  const c = binCenterAngle(index);
  const outer = petalOuterRadius(share);
  const a = point(c - PETAL_HALF_WIDTH, PETAL_INNER);
  const b = point(c - PETAL_HALF_WIDTH, outer);
  const d = point(c + PETAL_HALF_WIDTH, outer);
  const e = point(c + PETAL_HALF_WIDTH, PETAL_INNER);
  return (
    `M${f(a.x)} ${f(a.y)}L${f(b.x)} ${f(b.y)}` +
    `A${f(outer)} ${f(outer)} 0 0 1 ${f(d.x)} ${f(d.y)}` +
    `L${f(e.x)} ${f(e.y)}` +
    `A${PETAL_INNER} ${PETAL_INNER} 0 0 0 ${f(a.x)} ${f(a.y)}Z`
  );
}

/** The marker's three corners; the tip points inward at `directionDegrees`. */
export function markerPoints(directionDegrees: number): [Point, Point, Point] {
  const base = point(directionDegrees, MARKER_BASE);
  const across = point(directionDegrees + 90, MARKER_HALF_BASE, { x: 0, y: 0 });
  return [
    point(directionDegrees, MARKER_TIP),
    { x: base.x - across.x, y: base.y - across.y },
    { x: base.x + across.x, y: base.y + across.y }
  ];
}

/** The track's arc from `from` to `to` (on a 0…`scaleMax` scale) as SVG path data. */
export function trackPath(from: number, to: number, scaleMax: number): string {
  const start = trackAngle(from, scaleMax);
  const end = trackAngle(to, scaleMax);
  const p = point(start, TRACK_RADIUS);
  const q = point(end, TRACK_RADIUS);
  const large = end - start > 180 ? 1 : 0;
  return `M${f(p.x)} ${f(p.y)}A${TRACK_RADIUS} ${TRACK_RADIUS} 0 ${large} 1 ${f(q.x)} ${f(q.y)}`;
}

/** The track's full length, for drawing a part of it with a dash. */
export const TRACK_LENGTH = (TRACK_SWEEP / 360) * 2 * Math.PI * TRACK_RADIUS;

const NAMES = [
  'north', 'north-northeast', 'northeast', 'east-northeast',
  'east', 'east-southeast', 'southeast', 'south-southeast',
  'south', 'south-southwest', 'southwest', 'west-southwest',
  'west', 'west-northwest', 'northwest', 'north-northwest'
];
const ABBREVIATIONS = ['N', 'NNE', 'NE', 'ENE', 'E', 'ESE', 'SE', 'SSE', 'S', 'SSW', 'SW', 'WSW', 'W', 'WNW', 'NW', 'NNW'];

function sixteenth(degrees: number): number {
  const n = ((degrees % 360) + 360) % 360;
  return Math.round(n / 22.5) % 16;
}

/** "NW" for a compass angle, to the nearest 16th. */
export function cardinal(degrees: number): string {
  return ABBREVIATIONS[sixteenth(degrees)]!;
}

export function directionName(degrees: number): string {
  return NAMES[sixteenth(degrees)]!;
}

export function dominantBin(bins: readonly number[]): number | undefined {
  const peak = Math.max(...bins);
  return peak > 0 ? bins.indexOf(peak) : undefined;
}

/**
 * The dial's spoken description: "Wind from the northwest, 12 miles per hour, gusting to 24.
 * Mostly northwest over the last hour."
 */
export function describe(
  speed: number | undefined,
  gust: number | undefined,
  direction: number | undefined,
  rose: readonly number[] | undefined,
  unitName: string
): string {
  const from = direction === undefined ? undefined : directionName(direction);
  let sentence: string;
  if (speed === undefined) {
    sentence = from ? `Wind from the ${from}, speed unavailable.` : 'Wind speed unavailable.';
  } else {
    const s = Math.round(speed);
    if (s === 0 && (gust ?? 0) < 1) {
      sentence = 'Wind calm.';
    } else {
      sentence = from ? `Wind from the ${from}, ${s} ${unitName}` : `Wind ${s} ${unitName}`;
      if (gust !== undefined && gust > speed) sentence += `, gusting to ${Math.round(gust)}`;
      sentence += '.';
    }
  }
  const d = rose && rose.length === BIN_COUNT ? dominantBin(rose) : undefined;
  return d === undefined ? sentence : `${sentence} Mostly ${NAMES[d]} over the last hour.`;
}
