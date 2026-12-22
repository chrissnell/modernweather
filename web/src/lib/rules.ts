// Small judgements the page makes about a reading, carried over from the old page and the app.

/** The sky from measured against clear-sky solar, as the app words it. */
export function sky(solar: number | undefined, potential: number | undefined): string | undefined {
  if (solar === undefined || potential === undefined) return undefined;
  if (!(potential > 10)) return 'Night';
  const pct = (solar / potential) * 100;
  if (pct >= 80) return 'Clear';
  if (pct >= 50) return 'Partly cloudy';
  if (pct >= 20) return 'Cloudy';
  if (pct >= 0) return 'Overcast';
  return undefined;
}

/** Traffic-light colours only; a band's word ("Poor", "Hazardous") carries the finer grade. */
export type Health = 'good' | 'fair' | 'bad';

/** A 12 V station battery: Good from 12.6 V, Fair from 12.0 V, else Low. */
export function battery(volts: number | undefined): { word: string; health: Health } | undefined {
  if (volts === undefined || !(volts > 0)) return undefined;
  if (volts >= 12.6) return { word: 'Good', health: 'good' };
  if (volts >= 12.0) return { word: 'Fair', health: 'fair' };
  return { word: 'Low', health: 'bad' };
}

export type AirMetric = 'pm1' | 'pm25' | 'pm10' | 'co2' | 'tvoc' | 'nox' | 'aqi';

type Band = readonly [max: number, word: string, health: Health];

/** The old page's thresholds, each band's upper bound inclusive. */
const BANDS: Record<AirMetric, readonly Band[]> = {
  pm1: [
    [10, 'Good', 'good'],
    [25, 'Moderate', 'fair'],
    [Infinity, 'Unhealthy', 'bad']
  ],
  pm25: [
    [12, 'Good', 'good'],
    [35.4, 'Moderate', 'fair'],
    [150.4, 'Unhealthy', 'bad'],
    [250.4, 'Very unhealthy', 'bad'],
    [Infinity, 'Hazardous', 'bad']
  ],
  pm10: [
    [54, 'Good', 'good'],
    [154, 'Moderate', 'fair'],
    [354, 'Unhealthy', 'bad'],
    [424, 'Very unhealthy', 'bad'],
    [Infinity, 'Hazardous', 'bad']
  ],
  co2: [
    [800, 'Excellent', 'good'],
    [1000, 'Good', 'good'],
    [1500, 'Fair', 'fair'],
    [2000, 'Poor', 'fair'],
    [5000, 'Very unhealthy', 'bad'],
    [Infinity, 'Dangerous', 'bad']
  ],
  tvoc: [
    [100, 'Excellent', 'good'],
    [200, 'Good', 'good'],
    [300, 'Fair', 'fair'],
    [400, 'Poor', 'fair'],
    [Infinity, 'Very unhealthy', 'bad']
  ],
  nox: [
    [20, 'Excellent', 'good'],
    [50, 'Good', 'good'],
    [100, 'Fair', 'fair'],
    [200, 'Poor', 'fair'],
    [Infinity, 'Very unhealthy', 'bad']
  ],
  aqi: [
    [50, 'Good', 'good'],
    [100, 'Moderate', 'fair'],
    [200, 'Unhealthy', 'bad'],
    [300, 'Very unhealthy', 'bad'],
    [Infinity, 'Hazardous', 'bad']
  ]
};

export function air(metric: AirMetric, v: number | undefined): { word: string; health: Health } | undefined {
  if (v === undefined || !Number.isFinite(v)) return undefined;
  const band = BANDS[metric].find(([max]) => v <= max);
  return band && { word: band[1], health: band[2] };
}

/** Whether a forecast period's weather code is snow, or rain, as the old band decided. */
export function precipKind(code: string | undefined): 'snow' | 'rain' | undefined {
  if (!code) return undefined;
  if (/:(S|SW|SI|RS|WM|BS)$/.test(code)) return 'snow';
  if (/:(R|RW|T|TO|UP|ZR|L|BY|ZY)$/.test(code)) return 'rain';
  return undefined;
}

/**
 * The line under the wind dial: "From SE · Gusts 19 MPH", "From SE", "Gusts 19 MPH", "Calm".
 * The app writes "gusts 19 mph"; the owner asked for capitals here.
 */
export function windCaption(
  speed: number | undefined,
  gust: number | undefined,
  cardinal: string | undefined,
  calm: boolean,
  unit: string,
  degrees?: number
): string {
  if (speed === undefined) return 'Wind unavailable';
  if (calm) return 'Calm';
  const g = gust !== undefined ? `Gusts ${Math.round(gust)} ${unit}` : undefined;
  // "From SE 135°": the old page gave the bearing too.
  const from = cardinal && (degrees !== undefined ? `From ${cardinal} ${Math.round(degrees) % 360}°` : `From ${cardinal}`);
  if (from && g) return `${from} · ${g}`;
  if (from) return from;
  return g ?? 'Wind';
}
