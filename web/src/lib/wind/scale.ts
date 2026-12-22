import { Unit } from '../../gen/data_v2_values_pb';

/** How long a larger step is held after the last gust that needed it. */
export const HOLD_MS = 60 * 60 * 1000;

/** The dial's steps: 40/60/80 mph, 60/100/130 km/h, 20/30/40 m/s, 35/50/70 kn. */
export function steps(unit: Unit | undefined): number[] {
  switch (unit) {
    case Unit.KM_PER_H:
      return [60, 100, 130];
    case Unit.M_PER_S:
      return [20, 30, 40];
    case Unit.KN:
      return [35, 50, 70];
    default:
      return [40, 60, 80];
  }
}

/**
 * The dial's full-scale value, as the app keeps it: it starts at the unit's base step, grows
 * a step when a gust passes the current top, and shrinks back only once no gust has needed
 * the larger step for an hour.
 */
export class WindScale {
  readonly steps: number[];
  private lastNeeded = new Map<number, number>();

  constructor(
    unit: Unit | undefined,
    private readonly now: () => number = Date.now
  ) {
    this.steps = steps(unit);
  }

  /** Records a reading (in the scale's unit) and returns the scale to draw. */
  record(speed: number, gust: number | undefined): number {
    const peak = Math.max(speed, gust ?? 0);
    const found = this.steps.findIndex((s) => peak <= s);
    const index = found < 0 ? this.steps.length - 1 : found;
    if (index > 0) this.lastNeeded.set(index, this.now());
    return this.max;
  }

  get max(): number {
    const t = this.now();
    let held = 0;
    for (const [index, at] of this.lastNeeded) if (t - at < HOLD_MS && index > held) held = index;
    return this.steps[held]!;
  }
}
