// Xweather's coded weather, `coverage:intensity:weather` (for example `::SC`,
// `C:L:S`), parsed into cloud cover and precipitation type.

/** Cloud cover steps, from clear to overcast; the value is the step count. */
export const CloudCover = { clear: 0, few: 1, scattered: 2, broken: 3, overcast: 4 } as const;
export type CloudCover = (typeof CloudCover)[keyof typeof CloudCover];

export type Precipitation = 'none' | 'rain' | 'snow' | 'mixed';
export type Intensity = 'veryLight' | 'light' | 'moderate' | 'heavy' | 'veryHeavy';

export interface CodedWeather {
  coverage: string;
  weather: string;
  intensity: Intensity;
  /** Set only when the weather part is a cloud code. */
  cloudCover?: CloudCover;
  precipitation: Precipitation;
}

const CLOUD_COVERS: Record<string, CloudCover> = {
  CL: CloudCover.clear,
  FW: CloudCover.few,
  SC: CloudCover.scattered,
  BK: CloudCover.broken,
  OV: CloudCover.overcast
};

const INTENSITIES: Record<string, Intensity> = {
  VL: 'veryLight',
  L: 'light',
  H: 'heavy',
  VH: 'veryHeavy'
};

// Freezing and ice-pellet codes count as mixed; hail and thunderstorms as rain.
const PRECIPITATION: Record<string, Precipitation> = {
  S: 'snow',
  SW: 'snow',
  R: 'rain',
  RW: 'rain',
  L: 'rain',
  T: 'rain',
  A: 'rain',
  RS: 'mixed',
  SI: 'mixed',
  WM: 'mixed',
  IP: 'mixed',
  ZR: 'mixed',
  ZL: 'mixed',
  UP: 'mixed'
};

export function codedWeather(code: string): CodedWeather {
  const parts = code.split(':');
  const weather = parts[parts.length - 1] ?? '';
  const full = parts.length >= 3;
  const parsed: CodedWeather = {
    coverage: full ? (parts[0] ?? '') : '',
    weather,
    intensity: (full && INTENSITIES[parts[1] ?? '']) || 'moderate',
    precipitation: PRECIPITATION[weather] ?? 'none'
  };
  const cover = CLOUD_COVERS[weather];
  if (cover !== undefined) parsed.cloudCover = cover;
  return parsed;
}

/** Cloud cover for comparing periods: falling precipitation counts as overcast. */
export function effectiveCloudCover(w: CodedWeather): CloudCover | undefined {
  if (w.cloudCover !== undefined) return w.cloudCover;
  return w.precipitation === 'none' ? undefined : CloudCover.overcast;
}
