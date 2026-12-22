export const BIN_COUNT = 16;
export const BIN_WIDTH = 360 / BIN_COUNT;
export const WINDOW_MS = 60 * 60 * 1000;
/** Below this (in mph) the wind is calm and has no direction worth counting. */
export const CALM_MPH = 1;
/** A sample stands for the time until the next one, but never more than this. */
export const MAX_SAMPLE_SPAN_MS = 5 * 60 * 1000;

export interface WindSample {
  /** Milliseconds since the epoch. */
  time: number;
  degrees: number;
  mph: number;
}

export function bin(degrees: number): number {
  const n = ((degrees % 360) + 360) % 360;
  return Math.round(n / BIN_WIDTH) % BIN_COUNT;
}

export function binDegrees(index: number): number {
  return index * BIN_WIDTH;
}

/**
 * The last hour of wind binned into 16 directions, as the app computes it. Each bin's share
 * is the time the wind blew from there weighted by its speed, normalised so the largest bin
 * is 1. One-minute history backfill and the few-second live stream mix without the denser
 * stream outweighing the backfill, because a sample counts for the time until the next one.
 */
export class WindRose {
  /** Inside the window, oldest first. */
  samples: WindSample[];

  constructor(samples: WindSample[], now: number) {
    this.samples = [...samples].sort((a, b) => a.time - b.time);
    this.trim(now);
  }

  /** Adds a sample in time order; one with the same time replaces the one there. */
  append(sample: WindSample, now: number): void {
    let i = this.samples.length - 1;
    while (i >= 0 && this.samples[i]!.time > sample.time) i--;
    if (i >= 0 && this.samples[i]!.time === sample.time) this.samples[i] = sample;
    else this.samples.splice(i + 1, 0, sample);
    this.trim(now);
  }

  trim(now: number): void {
    const cutoff = now - WINDOW_MS;
    this.samples = this.samples.filter((s) => s.time >= cutoff);
  }

  shares(now: number): number[] {
    const cutoff = now - WINDOW_MS;
    const w = this.samples.filter((s) => s.time >= cutoff);
    const totals = new Array<number>(BIN_COUNT).fill(0);
    w.forEach((s, i) => {
      if (s.mph < CALM_MPH) return;
      const end = i + 1 < w.length ? w[i + 1]!.time : now;
      const span = Math.min(Math.max((end - s.time) / 1000, 1), MAX_SAMPLE_SPAN_MS / 1000);
      totals[bin(s.degrees)]! += s.mph * span;
    });
    const largest = Math.max(...totals);
    return largest > 0 ? totals.map((t) => t / largest) : totals;
  }

  dominantBin(now: number): number | undefined {
    const s = this.shares(now);
    const largest = Math.max(...s);
    return largest > 0 ? s.indexOf(largest) : undefined;
  }
}
