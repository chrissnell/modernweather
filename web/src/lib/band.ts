// The forecast band's geometry: the temperature axis and colour scale (the app's
// TemperatureScale, stops in °F), and smooth paths through the columns.

/** The website's scale, the cold end lightened to read on navy. */
export const STOPS: readonly [f: number, color: string][] = [
  [10, '#8F8CFF'],
  [32, '#5AB4E5'],
  [50, '#5FD0A0'],
  [68, '#F2D15C'],
  [86, '#F59A4A'],
  [105, '#F0606A']
];

/** Degrees added below the lowest and above the highest value. */
export const MARGIN = 6;
/** The smallest axis span, so the band never goes flat. */
export const MIN_SPAN = 12;

export interface Axis {
  lower: number;
  upper: number;
}

/** The axis for these temperatures (display unit), or undefined when there are none. */
export function axis(values: readonly (number | undefined)[]): Axis | undefined {
  const v = values.filter((x): x is number => x !== undefined && Number.isFinite(x));
  if (v.length === 0) return undefined;
  let lower = Math.min(...v) - MARGIN;
  let upper = Math.max(...v) + MARGIN;
  if (upper - lower < MIN_SPAN) {
    const mid = (lower + upper) / 2;
    lower = mid - MIN_SPAN / 2;
    upper = mid + MIN_SPAN / 2;
  }
  return { lower, upper };
}

/** Where a value sits from the top, 0 at `upper` and 1 at `lower` (not clamped). */
export function fromTop(a: Axis, value: number): number {
  return (a.upper - value) / (a.upper - a.lower);
}

/** The points with flat ends added at x = 0 and x = `width`, so the band runs edge to edge. */
function extended(points: readonly [number, number][], width: number): [number, number][] {
  const first = points[0]!;
  const last = points[points.length - 1]!;
  return [[0, first[1]], ...points, [width, last[1]]];
}

/** Cubic Bézier segments through `p` (Catmull-Rom, tension ½), starting from `p[0]`. */
function segments(p: readonly [number, number][]): string {
  let d = '';
  for (let i = 0; i < p.length - 1; i++) {
    const p0 = p[Math.max(i - 1, 0)]!;
    const p1 = p[i]!;
    const p2 = p[i + 1]!;
    const p3 = p[Math.min(i + 2, p.length - 1)]!;
    const c1x = p1[0] + (p2[0] - p0[0]) / 6;
    const c1y = p1[1] + (p2[1] - p0[1]) / 6;
    const c2x = p2[0] - (p3[0] - p1[0]) / 6;
    const c2y = p2[1] - (p3[1] - p1[1]) / 6;
    d += `C${r(c1x)} ${r(c1y)} ${r(c2x)} ${r(c2y)} ${r(p2[0])} ${r(p2[1])}`;
  }
  return d;
}

/** A smooth line through the points, edge to edge. */
export function smooth(points: readonly [number, number][], width: number): string {
  if (points.length === 0) return '';
  const p = extended(points, width);
  return `M${r(p[0]![0])} ${r(p[0]![1])}${segments(p)}`;
}

/** The band between the highs and the lows, closed. */
export function band(highs: readonly [number, number][], lows: readonly [number, number][], width: number): string {
  if (highs.length === 0 || lows.length === 0) return '';
  const back = extended(lows, width).reverse();
  return `${smooth(highs, width)}L${r(back[0]![0])} ${r(back[0]![1])}${segments(back)}Z`;
}

const r = (n: number) => +n.toFixed(2);
