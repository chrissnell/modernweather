import { describe, expect, it } from 'vitest';
import { METRICS, METRICS_BY_KEY } from '../../../generated/ts/metrics';
import { referenceTemperatures } from '../../src/lib/copy/stations';

/**
 * The "Which reading" list is written out in the copy rather than imported from the
 * generated registry, which would ship all of it. This is what keeps the two together.
 */
describe('a snow gauge’s nearby thermometer readings', () => {
  it('offers the outdoor temperature first, so it is the default', () => {
    expect(referenceTemperatures[0]).toEqual({ name: 'out_temp', label: 'Temperature' });
  });

  it('names each reading as the registry does', () => {
    for (const { name, label } of referenceTemperatures) {
      expect(METRICS_BY_KEY[name]?.label, name).toBe(label);
    }
  });

  it('is every outdoor air temperature the registry has, and nothing else', () => {
    // The rule `is_reference_temperature` applies on a save.
    const accepted = METRICS.map((m) => m.key).filter((k) =>
      /^(out_temp|extra_temp[1-7]|temp([1-9]|10))$/.test(k)
    );
    expect(referenceTemperatures.map((r) => r.name).sort()).toEqual(accepted.sort());
    expect(accepted).toHaveLength(18);
  });
});
