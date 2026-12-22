import { describe, expect, it } from 'vitest';
import { axis, band, fromTop, smooth } from './band';

describe('forecast band', () => {
  it('pads the axis six degrees and keeps it at least twelve wide', () => {
    expect(axis([20, 40])).toEqual({ lower: 14, upper: 46 });
    expect(axis([30, 30])).toEqual({ lower: 24, upper: 36 });
    expect(axis([undefined])).toBeUndefined();
  });

  it('measures from the top', () => {
    const a = { lower: 0, upper: 100 };
    expect(fromTop(a, 100)).toBe(0);
    expect(fromTop(a, 25)).toBe(0.75);
  });

  it('runs edge to edge through every point', () => {
    const d = smooth([[50, 10], [150, 30]], 200);
    expect(d.startsWith('M0 10')).toBe(true);
    expect(d).toContain(' 50 10C');
    expect(d).toContain(' 150 30C');
    expect(d.endsWith(' 200 30')).toBe(true);
  });

  it('closes the band back along the lows', () => {
    const d = band([[50, 10], [150, 20]], [[50, 40], [150, 50]], 200);
    expect(d).toContain('L200 50');
    expect(d).toContain(' 50 40C');
    expect(d.endsWith(' 0 40Z')).toBe(true);
  });
});
