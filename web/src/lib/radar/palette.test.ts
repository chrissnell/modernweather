import { describe, expect, test } from 'vitest';
import {
  DBZ_BANDS,
  DBZ_COLORS,
  PTYPE_NONE,
  PTYPE_RAIN,
  PTYPE_SNOW,
  PTYPE_SLEET,
  PTYPE_FREEZING_RAIN,
  PTYPE_MIXED,
  PTYPE_BANDS,
  PTYPE_COLORS,
  PTYPE_LABELS,
  buildDbzFillColor,
  buildPtypeFillColor,
  buildRadarFillColor,
  buildLegendRows,
  zoomForWidthMiles,
  parseManifestFrames,
  newestFrames,
  indexAfterRefresh,
  withToken,
  needsToken,
  frameTilesUrl,
  MANIFEST_URL,
  STYLE_URL,
  type Ptype,
} from './palette';

// Index helpers: the palette tables are total over their bands, and a miss is a test failure.
const liquid = (dbz: number): string => {
  const c = DBZ_COLORS[dbz];
  if (c === undefined) throw new Error(`no liquid color at ${dbz}`);
  return c;
};
const winter = (ptype: number, dbz: number): string => {
  const c = PTYPE_COLORS[ptype]?.[dbz];
  if (c === undefined) throw new Error(`no ptype ${ptype} color at ${dbz}`);
  return c;
};

test('zoomForWidthMiles ~200mi at 40N lands around z7-8', () => {
  const z = zoomForWidthMiles(200, 40.5, 800);
  expect(z, `z=${z}`).toBeGreaterThan(6.5);
  expect(z, `z=${z}`).toBeLessThan(8.5);
});

test('zoomForWidthMiles clamps to [3,11]', () => {
  expect(zoomForWidthMiles(20000, 0, 800)).toBe(3);
  expect(zoomForWidthMiles(0.001, 0, 800)).toBe(11);
});

test('buildDbzFillColor is a step expression keyed on dbz', () => {
  const e = buildDbzFillColor();
  expect(e[0]).toBe('step');
  expect(e[1]).toEqual(['get', 'dbz']);
  expect(e[2]).toBe(liquid(DBZ_BANDS[0])); // base = lowest band color
  expect(e[e.length - 2]).toBe(75); // last stop input
  expect(e[e.length - 1]).toBe(liquid(75)); // last stop color
});

test('the dbz step has one stop per band, strictly ascending', () => {
  const e = buildDbzFillColor();
  const stops: number[] = [];
  for (let i = 3; i < e.length; i += 2) {
    const dbz = e[i] as number;
    expect(e[i + 1], `stop ${dbz} maps to its palette color`).toBe(liquid(dbz));
    stops.push(dbz);
  }
  expect(stops).toEqual(DBZ_BANDS.slice(1));
});

test('parseManifestFrames reverses newest-first to oldest-first', () => {
  const frames = parseManifestFrames({
    schema_version: 1,
    frames: [
      { ts: 200, iso: 'b' },
      { ts: 100, iso: 'a' },
    ],
  });
  expect(frames.map((f) => f.ts)).toEqual([100, 200]);
});

test('parseManifestFrames returns [] for a bad manifest', () => {
  expect(parseManifestFrames({ schema_version: 2 })).toEqual([]);
  expect(parseManifestFrames(null)).toEqual([]);
});

// ---- surface precipitation type palette ------------------------------------
// The palette is graywolf's (`web/src/lib/map/sources/radar-source.js`); these
// are its contracts, carried over so this copy cannot drift out from under the
// generator or lose its accessibility properties to an eyeballed edit.

test('ptype codes match the generator contract and are never renumbered', () => {
  // Mirrors graywolf radar-contour/src/ptype.rs. Changing these silently
  // remaps colors on every tile already in the archive.
  expect(PTYPE_NONE).toBe(0);
  expect(PTYPE_RAIN).toBe(1);
  expect(PTYPE_SNOW).toBe(2);
  expect(PTYPE_SLEET).toBe(3);
  expect(PTYPE_FREEZING_RAIN).toBe(4);
  expect(PTYPE_MIXED).toBe(5);
});

const WINTER_TYPES = [PTYPE_SNOW, PTYPE_SLEET, PTYPE_FREEZING_RAIN, PTYPE_MIXED] as const;
const HUED_TYPES = [PTYPE_SNOW, PTYPE_SLEET, PTYPE_FREEZING_RAIN] as const;

test('every band of every ramp has a 6-digit hex color', () => {
  for (const dbz of DBZ_BANDS) {
    expect(DBZ_COLORS[dbz], `liquid band ${dbz}`).toMatch(/^#[0-9a-f]{6}$/);
  }
  for (const ptype of WINTER_TYPES) {
    for (const dbz of PTYPE_BANDS) {
      expect(PTYPE_COLORS[ptype]?.[dbz], `ptype ${ptype} band ${dbz}`).toMatch(/^#[0-9a-f]{6}$/);
    }
  }
});

test('every type has a label for the legend', () => {
  for (const ptype of [PTYPE_NONE, PTYPE_RAIN, ...WINTER_TYPES] as Ptype[]) {
    expect(typeof PTYPE_LABELS[ptype]).toBe('string');
    expect(PTYPE_LABELS[ptype].length).toBeGreaterThan(0);
  }
});

// Small color helpers, so the palette contract is checked numerically rather
// than by eye. Luminance must linearize first: a weighted sum of gamma-encoded
// channels is not luminance and understates differences in the darks.
type Vec3 = [number, number, number];
const rgbOf = (hex: string): Vec3 =>
  [0, 1, 2].map((i) => parseInt(hex.slice(1 + i * 2, 3 + i * 2), 16) / 255) as Vec3;
const toLinear = (c: number) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
const linOf = (hex: string): Vec3 => rgbOf(hex).map(toLinear) as Vec3;
const lumOf = (hex: string) => {
  const [r, g, b] = linOf(hex);
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
const chromaOf = (hex: string) => {
  const c = rgbOf(hex);
  return Math.max(...c) - Math.min(...c);
};
const hueOf = (hex: string) => {
  const [r, g, b] = rgbOf(hex);
  const max = Math.max(r, g, b);
  const d = max - Math.min(r, g, b);
  if (d === 0) return 0;
  let h: number;
  if (max === r) h = ((g - b) / d) % 6;
  else if (max === g) h = (b - r) / d + 2;
  else h = (r - g) / d + 4;
  return (h * 60 + 360) % 360;
};

test('snow keeps the blue family and liquid gives it up', () => {
  // The whole point of the repaint: at the weak reflectivities where winter
  // precip lives, snow must be bluer than rain or the two are one color.
  const blueness = (hex: string) => parseInt(hex.slice(5, 7), 16) - parseInt(hex.slice(1, 3), 16);
  for (const dbz of [10, 15, 20, 25, 30]) {
    const snow = winter(PTYPE_SNOW, dbz);
    expect(blueness(snow), `snow at ${dbz} dBZ should read blue, got ${snow}`).toBeGreaterThan(40);
    expect(blueness(liquid(dbz)), `liquid at ${dbz} dBZ must not be blue, got ${liquid(dbz)}`).toBeLessThan(10);
  }
  for (const dbz of [5, 10, 15, 20, 25, 30]) {
    const h = hueOf(liquid(dbz));
    expect(h > 70 && h < 170, `liquid at ${dbz} dBZ should be green, got ${liquid(dbz)}`).toBe(true);
  }
});

test('the liquid ramp has no duplicate colors and tops out near-white', () => {
  // Two bands shared #ffffff before this palette pass (65 and 70 dBZ), and 75
  // jumped back to #00ff00 -- colliding with the weak-echo greens 70 dB below.
  expect(new Set(Object.values(DBZ_COLORS)).size, 'duplicate color(s) in the liquid ramp').toBe(DBZ_BANDS.length);
  const top = liquid(DBZ_BANDS[DBZ_BANDS.length - 1] ?? 0);
  expect(chromaOf(top), `top band ${top} should be near-neutral`).toBeLessThan(0.1);
  expect(lumOf(top), `top band ${top} should be the brightest`).toBeGreaterThan(0.9);
});

test('every winter ramp darkens monotonically with intensity', () => {
  // Intensity has to read within a type, not only between types.
  for (const ptype of WINTER_TYPES) {
    let prev = Infinity;
    for (const dbz of PTYPE_BANDS) {
      const l = lumOf(winter(ptype, dbz));
      expect(l, `ptype ${ptype} must darken at ${dbz} dBZ (${l} vs ${prev})`).toBeLessThan(prev);
      prev = l;
    }
  }
});

test('mixed is the only desaturated ramp, so it never reads as a hue', () => {
  for (const dbz of PTYPE_BANDS) {
    expect(chromaOf(winter(PTYPE_MIXED, dbz)), `mixed at ${dbz} dBZ must stay neutral`).toBeLessThan(0.12);
  }
  // Only over the bands that publish: below the generator's 20 dBZ floor the
  // hued ramps approach white, where chroma necessarily falls away.
  for (const dbz of PTYPE_BANDS.filter((d) => d >= 20)) {
    for (const ptype of HUED_TYPES) {
      expect(
        chromaOf(winter(ptype, dbz)),
        `ptype ${ptype} at ${dbz} dBZ needs enough chroma to read as a hue`,
      ).toBeGreaterThan(0.15);
    }
  }
});

// ---- color-vision math -----------------------------------------------------
// The palette's correctness claim is "a reader can tell these apart", readers
// with red-green color blindness included. That is not eyeballable, so it is
// computed: sRGB -> linear -> LMS, collapse the lost channel (Vienot et al.
// 1999), back to sRGB, then compare in CIE L*a*b* with CIE76. deltaE under ~5
// is "the same color" to a human.
type Mat3 = [Vec3, Vec3, Vec3];
const matMul = (m: Mat3, v: Vec3): Vec3 =>
  m.map((row) => row[0] * v[0] + row[1] * v[1] + row[2] * v[2]) as Vec3;
const RGB_TO_LMS: Mat3 = [
  [0.31399022, 0.63951294, 0.04649755],
  [0.15537241, 0.75789446, 0.08670142],
  [0.01775239, 0.10944209, 0.87256922],
];
const LMS_TO_RGB: Mat3 = [
  [5.47221206, -4.6419601, 0.16963708],
  [-1.1252419, 2.29317094, -0.1678952],
  [0.02980165, -0.19318073, 1.16364789],
];
// Deuteranopia drops the M cone; protanopia drops L. Each is reconstructed as a
// linear combination of the two the viewer retains.
const DEUTERANOPIA: Mat3 = [
  [1, 0, 0],
  [0.9513092, 0, 0.04866992],
  [0, 0, 1],
];
const PROTANOPIA: Mat3 = [
  [0, 1.05118294, -0.05116099],
  [0, 1, 0],
  [0, 0, 1],
];
// Returns LINEAR rgb, clamped to the displayable gamut, because `labOf` takes
// linear input -- handing it gamma-encoded values silently compresses every
// deltaE and the whole check goes soft.
const simulate = (hex: string, collapse: Mat3): Vec3 => {
  const lms = matMul(RGB_TO_LMS, linOf(hex));
  return matMul(LMS_TO_RGB, matMul(collapse, lms)).map((c) => Math.max(0, Math.min(1, c))) as Vec3;
};
const labOf = (lin: Vec3): Vec3 => {
  const [r, g, b] = lin;
  const xyz: Vec3 = [
    (0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047,
    0.2126 * r + 0.7152 * g + 0.0722 * b,
    (0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883,
  ];
  const f = (t: number) => (t > 0.008856 ? Math.cbrt(t) : 7.787 * t + 16 / 116);
  const [fx, fy, fz] = xyz.map(f) as Vec3;
  return [116 * fy - 16, 500 * (fx - fy), 200 * (fy - fz)];
};
const deltaE = (linA: Vec3, linB: Vec3) => {
  const a = labOf(linA);
  const b = labOf(linB);
  return Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);
};
const VISION: [string, (hex: string) => Vec3][] = [
  ['normal vision', (hex) => linOf(hex)],
  ['deuteranopia', (hex) => simulate(hex, DEUTERANOPIA)],
  ['protanopia', (hex) => simulate(hex, PROTANOPIA)],
];

test('the vision simulation is not an identity (guards the deltaE checks below)', () => {
  // A collapse matrix that silently did nothing would make every dichromacy
  // check pass trivially. Pure red and pure green must converge under both.
  const red = '#ff0000';
  const green = '#00ff00';
  const normal = deltaE(linOf(red), linOf(green));
  for (const [vision, project] of VISION.slice(1)) {
    expect(deltaE(project(red), project(green)), vision).toBeLessThan(normal / 2);
  }
});

test('no two precipitation types look alike, including to dichromats', () => {
  // Hue separation alone is structurally blind to the failure it was meant to
  // prevent: hue is precisely the channel these readers lose. Snow vs freezing
  // rain is also the pair that matters most -- one is a benign inconvenience,
  // the other brings down power lines.
  //
  // Restricted to the bands that publish (the generator runs a 20 dBZ floor);
  // below it the ramps are allowed to converge toward white.
  const published = PTYPE_BANDS.filter((d) => d >= 20);
  for (const [vision, project] of VISION) {
    for (const dbz of published) {
      for (let i = 0; i < WINTER_TYPES.length; i++) {
        for (let j = i + 1; j < WINTER_TYPES.length; j++) {
          const pa = WINTER_TYPES[i] as number;
          const pb = WINTER_TYPES[j] as number;
          const a = winter(pa, dbz);
          const b = winter(pb, dbz);
          const d = deltaE(project(a), project(b));
          expect(
            d,
            `ptype ${pa} vs ${pb} at ${dbz} dBZ under ${vision}: ` +
              `deltaE ${d.toFixed(1)} (${a} vs ${b}) -- too close to tell apart`,
          ).toBeGreaterThan(15);
        }
      }
    }
  }
});

// Winter vs liquid, which the sweep above does not reach: it compares winter
// types to each other at equal dBZ, and a reader looking at one frame sees
// whatever intensities the weather happens to be producing, including snow in
// one state and a convective core in another.
//
// Three of the 240 published combinations collapse, all of them against the
// 65 dBZ liquid band -- the conventional magenta at the extreme end of the NWS
// ramp, which under simulated red-green dichromacy lands on the same
// desaturated blue as mid-intensity snow. Declared here rather than repainted,
// because these hexes are graywolf's and the two repositories have to agree
// about what a color means; the fix belongs upstream in `radar-source.js`.
//
// Checked in BOTH directions: a pair below the bar that is not declared fails,
// and a declared pair that has risen above it fails too, so the list cannot
// outlive the collision it describes.
const CROSS_PHASE_COLLISIONS: [string, number, number, number][] = [
  ['deuteranopia', PTYPE_SNOW, 25, 65],
  ['deuteranopia', PTYPE_SNOW, 30, 65],
  ['protanopia', PTYPE_SNOW, 40, 65],
];

test('winter types stay distinct from liquid, except where it is declared', () => {
  const published = (bands: readonly number[]) => bands.filter((d) => d >= 20);
  const declared = new Set(CROSS_PHASE_COLLISIONS.map((c) => c.join('|')));
  const seen = new Set<string>();
  let compared = 0;
  for (const [vision, project] of VISION) {
    for (const ptype of WINTER_TYPES) {
      for (const wdbz of published(PTYPE_BANDS)) {
        for (const ldbz of published(DBZ_BANDS)) {
          compared++;
          const a = winter(ptype, wdbz);
          const b = liquid(ldbz);
          const d = deltaE(project(a), project(b));
          const key = [vision, ptype, wdbz, ldbz].join('|');
          if (d > 15) continue;
          seen.add(key);
          expect(
            declared.has(key),
            `ptype ${ptype} at ${wdbz} dBZ vs liquid at ${ldbz} dBZ under ${vision}: ` +
              `deltaE ${d.toFixed(1)} (${a} vs ${b}) -- a new collision, not one of the ` +
              'three CROSS_PHASE_COLLISIONS declares',
          ).toBe(true);
        }
      }
    }
  }
  // 3 visions x 4 types x 5 winter bands x 12 liquid bands = 720 (240 per vision).
  expect(compared).toBe(720);
  for (const key of declared) {
    expect(
      seen.has(key),
      `CROSS_PHASE_COLLISIONS declares ${key}, which now separates cleanly -- ` +
        'drop the declaration so the list keeps describing the palette',
    ).toBe(true);
  }
});

test('the two pairs that collapse under dichromacy are split in lightness', () => {
  // The structural reason the test above passes: snow/freezing rain are both
  // blue and sleet/mixed both go near-neutral, so within each pair lightness is
  // the only channel left. Asserted directly so a future edit that re-equalizes
  // those lightnesses fails here with a reason, not opaquely in the deltaE sweep.
  for (const dbz of PTYPE_BANDS) {
    const gap = (a: number, b: number) => lumOf(winter(a, dbz)) - lumOf(winter(b, dbz));
    expect(gap(PTYPE_SNOW, PTYPE_FREEZING_RAIN), `snow must stay clearly lighter than freezing rain at ${dbz} dBZ`).toBeGreaterThan(0.1);
    expect(gap(PTYPE_SLEET, PTYPE_MIXED), `sleet must stay clearly lighter than mixed at ${dbz} dBZ`).toBeGreaterThan(0.1);
  }
});

test('buildPtypeFillColor ramps on dbz within a type and holds above 40', () => {
  const e = buildPtypeFillColor(PTYPE_SNOW);
  expect(e[0]).toBe('step');
  expect(e[1]).toEqual(['get', 'dbz']);
  expect(e[2]).toBe(winter(PTYPE_SNOW, PTYPE_BANDS[0]));
  const stops: unknown[] = [];
  for (let i = 3; i < e.length; i += 2) stops.push(e[i]);
  // No stop above the last winter band, so stronger echo keeps the darkest color.
  expect(stops).toEqual(PTYPE_BANDS.slice(1));
  expect(e[e.length - 1]).toBe(winter(PTYPE_SNOW, 40));
});

test('buildPtypeFillColor falls back to the liquid ramp for an unknown type', () => {
  expect(buildPtypeFillColor(PTYPE_RAIN)).toEqual(buildDbzFillColor());
  expect(buildPtypeFillColor(PTYPE_NONE)).toEqual(buildDbzFillColor());
  expect(buildPtypeFillColor(99)).toEqual(buildDbzFillColor());
});

test('buildRadarFillColor matches on ptype with liquid as the default branch', () => {
  const e = buildRadarFillColor();
  expect(e[0]).toBe('match');
  // Must stay an unwrapped `get`: a to-number/number cast throws on a missing
  // attribute and MapLibre paints every pre-ptype tile black.
  expect(e[1]).toEqual(['get', 'ptype']);
  // Trailing element is the fallback, which must be the liquid ramp so ptype 0
  // (unknown) and 1 (rain) both render as plain precipitation.
  expect(e[e.length - 1]).toEqual(buildDbzFillColor());
  for (const ptype of WINTER_TYPES) {
    const at = e.indexOf(ptype, 2);
    expect(at, `ptype ${ptype} needs a match branch`).toBeGreaterThan(0);
    expect(e[at + 1]).toEqual(buildPtypeFillColor(ptype));
  }
  // Rain is NOT its own branch -- it shares the default, so an old tile with no
  // ptype attribute at all cannot fall through to nothing.
  expect(e.indexOf(PTYPE_RAIN, 2)).toBe(-1);
});

// ---- legend ----------------------------------------------------------------

test('buildLegendRows covers every drawn palette, light to heavy', () => {
  const rows = buildLegendRows();
  expect(rows.map((r) => r.ptype)).toEqual([PTYPE_RAIN, PTYPE_SNOW, PTYPE_SLEET, PTYPE_FREEZING_RAIN, PTYPE_MIXED]);
  for (const row of rows) {
    expect(row.label).toBe(PTYPE_LABELS[row.ptype]);
    const bands = row.ptype === PTYPE_RAIN ? DBZ_BANDS : PTYPE_BANDS;
    expect(row.swatches.map((s) => s.dbz)).toEqual([...bands]);
  }
});

test('every legend swatch is the color the fill expression paints', () => {
  // The legend is only worth having if it cannot drift from the map, so each
  // swatch is checked against the step expression for its own type.
  for (const row of buildLegendRows()) {
    const expr = row.ptype === PTYPE_RAIN ? buildDbzFillColor() : buildPtypeFillColor(row.ptype);
    for (const { dbz, color } of row.swatches) {
      // expr = ['step', input, base, stop1, c1, ...]; the base is the lowest band.
      const at = expr.indexOf(dbz, 3);
      const painted = at > 0 && at % 2 === 1 ? expr[at + 1] : expr[2];
      expect(color, `ptype ${row.ptype} at ${dbz} dBZ`).toBe(painted);
    }
  }
});

// ---- frames and requests (the glue's pure parts) ----------------------------

describe('frame list', () => {
  const f = (ts: number) => ({ ts, iso: String(ts) });

  test('parseManifestFrames skips malformed entries', () => {
    const frames = parseManifestFrames({
      schema_version: 1,
      frames: [f(300), null, { ts: '200', iso: 'x' }, { ts: 150 }, f(100)],
    });
    expect(frames.map((x) => x.ts)).toEqual([100, 300]);
  });

  test('newestFrames keeps the newest N, oldest first', () => {
    const all = [f(1), f(2), f(3), f(4)];
    expect(newestFrames(all, 2).map((x) => x.ts)).toEqual([3, 4]);
    expect(newestFrames(all, 10)).toBe(all);
  });

  test('indexAfterRefresh stays on the shown frame, else jumps to the newest', () => {
    const frames = [f(10), f(20), f(30)];
    expect(indexAfterRefresh(frames, 20)).toBe(1);
    expect(indexAfterRefresh(frames, 5)).toBe(2);
    expect(indexAfterRefresh(frames, null)).toBe(2);
    expect(indexAfterRefresh([], null)).toBe(-1);
  });
});

describe('maps-service requests', () => {
  test('withToken appends t= with the right separator and encodes it', () => {
    expect(withToken('https://a/b', 'x y')).toBe('https://a/b?t=x%20y');
    expect(withToken('https://a/b?c=1', 'k')).toBe('https://a/b?c=1&t=k');
  });

  test('the manifest and frame tiles carry the token; the style does not', () => {
    expect(needsToken(MANIFEST_URL)).toBe(true);
    expect(needsToken(frameTilesUrl(1700000000))).toBe(true);
    expect(needsToken(STYLE_URL)).toBe(false);
    expect(needsToken('https://example.com/radar/manifest.json')).toBe(false);
  });

  test('frame tiles are addressed by timestamp', () => {
    expect(frameTilesUrl(1700000000)).toBe('https://maps.nw5w.com/radar/1700000000/{z}/{x}/{y}.pbf');
  });
});
