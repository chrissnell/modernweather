// Ported from the iOS app's WindDialGeometryTests, WindRoseBinsTests and WindScaleTests, so
// the web dial is pinned to the same numbers.
import { describe, expect, it } from 'vitest';
import { Unit } from '../../gen/data_v2_values_pb';
import * as G from './geometry';
import { WindRose, bin, binDegrees, type WindSample } from './rose';
import { WindScale, steps } from './scale';

const near = (p: G.Point, x: number, y: number) => {
  expect(Math.abs(p.x - x)).toBeLessThan(0.15);
  expect(Math.abs(p.y - y)).toBeLessThan(0.15);
};

describe('dial geometry', () => {
  it('runs compass points clockwise from north', () => {
    near(G.point(0, 55), 70, 15);
    near(G.point(90, 55), 125, 70);
    near(G.point(180, 55), 70, 125);
    near(G.point(270, 55), 15, 70);
  });

  it('centres the cardinal bins', () => {
    expect([0, 4, 8, 12, 14].map(G.binCenterAngle)).toEqual([0, 90, 180, 270, 315]);
  });

  it('points full cardinal petals the right way, from r 22 to r 50 across ±9°', () => {
    for (const [index, angle] of [[0, 0], [4, 90], [8, 180], [12, 270]] as const) {
      const d = G.petalPath(index, 1)!;
      const tip = G.point(angle, 50);
      const corner = G.point(angle + 9, 50);
      const inner = G.point(angle - 9, 22);
      expect(d).toContain(`${+corner.x.toFixed(3)} ${+corner.y.toFixed(3)}`);
      expect(d).toContain(`M${+inner.x.toFixed(3)} ${+inner.y.toFixed(3)}`);
      expect(Math.hypot(tip.x - 70, tip.y - 70)).toBeCloseTo(50, 9);
    }
    near(G.point(0, 50), 70, 20);
    near(G.point(90, 50), 120, 70);
    near(G.point(180, 50), 70, 120);
    near(G.point(270, 50), 20, 70);
  });

  it('follows the share for petal length and opacity', () => {
    expect(G.petalOuterRadius(0)).toBe(26);
    expect(G.petalOuterRadius(1)).toBe(50);
    expect(G.petalOuterRadius(0.5)).toBe(38);
    expect(G.petalOuterRadius(3)).toBe(50);
    expect(G.petalOpacity(0, [0.35, 1])).toBeCloseTo(0.35, 9);
    expect(G.petalOpacity(1, [0.35, 1])).toBeCloseTo(1, 9);
    expect(G.petalOpacity(0.5, [0.35, 1])).toBeCloseTo(0.675, 9);
  });

  it('draws no petal for an empty bin', () => {
    expect(G.petalPath(3, 0)).toBeUndefined();
    expect(G.petalPath(3, NaN)).toBeUndefined();
  });

  it('runs the track from bottom-left over the top', () => {
    expect(G.trackAngle(0, 40)).toBe(225);
    expect(G.trackAngle(40, 40)).toBe(495);
    expect(G.trackAngle(20, 40)).toBe(360);
    expect(G.trackAngle(90, 40)).toBe(495);
    expect(G.trackAngle(-3, 40)).toBe(225);
    near(G.point(G.trackAngle(0, 40), 62), 26.2, 113.8);
    near(G.point(G.trackAngle(12, 40), 62), 19.8, 33.6);
    near(G.point(G.trackAngle(24, 40), 62), 98.1, 14.8);
    near(G.point(G.trackAngle(40, 40), 62), 113.8, 113.8);
  });

  it('spans the arc, not the gap, with the large-arc flag past 180°', () => {
    expect(G.trackPath(0, 40, 40)).toBe('M26.159 113.841A62 62 0 1 1 113.841 113.841');
    expect(G.trackPath(0, 10, 40)).toContain(' 0 0 1 ');
  });

  it('points the marker inward at the direction', () => {
    const south = G.markerPoints(180);
    near(south[0], 70, 115);
    expect([south[1].x, south[2].x].map((x) => Math.round(x * 10) / 10).sort()).toEqual([62.1, 77.9]);
    expect(Math.abs(south[1].y - 126.4)).toBeLessThan(0.15);
    expect(Math.abs(south[2].y - 126.4)).toBeLessThan(0.15);
    const northwest = G.markerPoints(315);
    near(northwest[0], 38.2, 38.2);
    near(northwest[1], 24.5, 35.7);
    near(northwest[2], 35.7, 24.5);
  });

  it('describes the dial in words', () => {
    const northwest = [0.1, 0.04, 0.02, 0, 0, 0, 0, 0.02, 0.03, 0.03, 0.05, 0.1, 0.3, 0.55, 1.0, 0.45];
    const south = [0.015, 0, 0, 0, 0.03, 0.08, 0.15, 0.51, 1.0, 0.6, 0.2, 0.06, 0.015, 0, 0, 0];
    expect(G.describe(12, 24, 315, northwest, 'miles per hour')).toBe(
      'Wind from the northwest, 12 miles per hour, gusting to 24. Mostly northwest over the last hour.'
    );
    expect(G.describe(8, 8, 180, undefined, 'knots')).toBe('Wind from the south, 8 knots.');
    expect(G.describe(0, undefined, undefined, undefined, 'mph')).toBe('Wind calm.');
    expect(G.describe(undefined, 24, 315, undefined, 'miles per hour')).toBe(
      'Wind from the northwest, speed unavailable.'
    );
    expect(G.describe(undefined, undefined, undefined, south, 'mph')).toBe(
      'Wind speed unavailable. Mostly south over the last hour.'
    );
    expect(G.directionName(350)).toBe('north');
    expect(G.directionName(-90)).toBe('west');
    expect(G.cardinal(135)).toBe('SE');
  });
});

describe('rose', () => {
  const now = 1_800_000_000_000;
  const s = (minutesAgo: number, degrees: number, mph: number): WindSample => ({
    time: now - minutesAgo * 60_000,
    degrees,
    mph
  });
  const range = (n: number) => Array.from({ length: n }, (_, i) => i);

  it('centres bins on north', () => {
    const cases: [number, number][] = [
      [0, 0], [11.2, 0], [11.25, 1], [22.5, 1], [90, 4], [180, 8], [270, 12],
      [315, 14], [348.7, 15], [348.75, 0], [359.9, 0], [360, 0], [-22.5, 15], [720 + 45, 2]
    ];
    for (const [deg, b] of cases) expect(bin(deg), `${deg}°`).toBe(b);
    expect(binDegrees(14)).toBe(315);
  });

  it('weights shares by speed and normalises them', () => {
    const samples = [...range(40).map((i) => s(60 - i, 315, 10)), ...range(20).map((i) => s(20 - i, 0, 5))];
    const rose = new WindRose(samples, now);
    const shares = rose.shares(now);
    expect(shares).toHaveLength(16);
    expect(shares[14]).toBeCloseTo(1, 9);
    expect(shares[0]).toBeCloseTo(0.25, 9);
    expect(shares.filter((x) => x > 0)).toHaveLength(2);
    expect(rose.dominantBin(now)).toBe(14);
  });

  it('leaves out calm samples', () => {
    const samples = [...range(30).map((i) => s(60 - i, 90, 0.5)), ...range(30).map((i) => s(30 - i, 180, 8))];
    const shares = new WindRose(samples, now).shares(now);
    expect(shares[4]).toBe(0);
    expect(shares[8]).toBeCloseTo(1, 9);
  });

  it('is empty when all calm', () => {
    const rose = new WindRose(range(10).map((i) => s(i, 200, 0.4)), now);
    expect(rose.shares(now)).toEqual(new Array(16).fill(0));
    expect(rose.dominantBin(now)).toBeUndefined();
    expect(new WindRose([], now).dominantBin(now)).toBeUndefined();
  });

  it('does not let a dense stream outweigh minute backfill', () => {
    const rose = new WindRose(range(50).map((i) => s(60 - i, 270, 10)), now);
    for (const step of range(200)) rose.append(s(10 - step * 0.05, 90, 10), now);
    const shares = rose.shares(now);
    expect(shares[12]).toBeCloseTo(1, 9);
    expect(Math.abs(shares[4]! - 0.2)).toBeLessThan(0.01);
  });

  it('drops samples older than an hour on append', () => {
    const rose = new WindRose([s(59, 0, 10)], now);
    expect(rose.samples).toHaveLength(1);
    const later = now + 2 * 60_000;
    rose.append({ time: later, degrees: 180, mph: 6 }, later);
    expect(rose.samples.map((x) => x.degrees)).toEqual([180]);
    expect(rose.dominantBin(later)).toBe(8);
  });

  it('drops old samples and sorts the rest when built', () => {
    const rose = new WindRose([s(5, 90, 3), s(90, 0, 3), s(30, 180, 3)], now);
    expect(rose.samples.map((x) => x.degrees)).toEqual([180, 90]);
  });

  it('keeps time order and replaces a duplicate time', () => {
    const rose = new WindRose([], now);
    rose.append(s(1, 90, 5), now);
    rose.append(s(3, 180, 5), now);
    rose.append(s(1, 270, 5), now);
    expect(rose.samples.map((x) => x.degrees)).toEqual([180, 270]);
  });

  it('caps long gaps', () => {
    const shares = new WindRose([s(50, 0, 10), s(1, 180, 10)], now).shares(now);
    expect(shares[0]).toBeCloseTo(1, 9);
    expect(shares[8]).toBeCloseTo(0.2, 9);
  });
});

describe('scale', () => {
  function clocked(unit: Unit) {
    let t = 1_800_000_000_000;
    const scale = new WindScale(unit, () => t);
    return { scale, advance: (minutes: number) => (t += minutes * 60_000) };
  }

  it('has steps per unit', () => {
    expect(steps(Unit.MPH)).toEqual([40, 60, 80]);
    expect(steps(Unit.KM_PER_H)).toEqual([60, 100, 130]);
    expect(steps(Unit.M_PER_S)).toEqual([20, 30, 40]);
    expect(steps(Unit.KN)).toEqual([35, 50, 70]);
  });

  const cases = [
    [Unit.MPH, 40, 45, 60, 61, 80],
    [Unit.KM_PER_H, 60, 72, 100, 101, 130],
    [Unit.M_PER_S, 20, 20.5, 30, 31, 40],
    [Unit.KN, 35, 39, 50, 51, 70]
  ] as const;

  it('starts at the base and a gust equal to the top does not grow it', () => {
    for (const [unit, base] of cases) {
      const { scale } = clocked(unit);
      expect(scale.max).toBe(base);
      expect(scale.record(base / 2, base)).toBe(base);
    }
  });

  it('grows one or two steps for a gust past the top', () => {
    for (const [unit, , aboveBase, middle, aboveMiddle, top] of cases) {
      const { scale } = clocked(unit);
      expect(scale.record(10, aboveBase)).toBe(middle);
      expect(scale.record(10, aboveMiddle)).toBe(top);
    }
  });

  it('grows on speed alone and caps at the top step', () => {
    expect(clocked(Unit.MPH).scale.record(45, undefined)).toBe(60);
    expect(clocked(Unit.MPH).scale.record(70, 110)).toBe(80);
  });

  it('holds for an hour after the gust, then shrinks', () => {
    for (const [unit, base, aboveBase, middle] of cases) {
      const { scale, advance } = clocked(unit);
      scale.record(10, aboveBase);
      advance(59);
      expect(scale.record(5, 8)).toBe(middle);
      advance(1);
      expect(scale.max).toBe(base);
    }
  });

  it('restarts the hold on a new gust', () => {
    const { scale, advance } = clocked(Unit.MPH);
    scale.record(20, 45);
    advance(40);
    scale.record(20, 50);
    advance(40);
    expect(scale.max).toBe(60);
    advance(20);
    expect(scale.max).toBe(40);
  });

  it('shrinks one step at a time', () => {
    const { scale, advance } = clocked(Unit.MPH);
    scale.record(30, 70);
    advance(30);
    scale.record(30, 50);
    advance(31);
    expect(scale.max).toBe(60);
    advance(30);
    expect(scale.max).toBe(40);
  });
});
