import { describe, expect, it } from 'vitest';
import { UNIT_CHOICES, UNIT_PRESETS, website } from '../../src/lib/copy/website';
import { unitsFromView, unitsToInput } from '../../src/lib/website-units';

describe('the website units form', () => {
  // The spec's table of quantities. The schema types the codes as plain strings, so the
  // table is copied here rather than read from the generated types.
  it('offers exactly the units the server accepts', () => {
    expect(UNIT_PRESETS).toEqual(['us', 'metric', 'uk', 'canada', 'metric_ms']);
    expect(UNIT_CHOICES).toEqual({
      temperature: ['degF', 'degC'],
      speed: ['mph', 'km/h', 'm/s', 'kn'],
      pressure: ['inHg', 'hPa', 'kPa', 'mmHg'],
      rain: ['in', 'mm'],
      snow: ['in', 'cm', 'mm'],
      distance: ['mi', 'km']
    });
  });

  it('names every preset and every unit', () => {
    for (const p of UNIT_PRESETS) expect(website.units.presets[p]).toBeTruthy();
    for (const codes of Object.values(UNIT_CHOICES)) {
      for (const c of codes) expect(website.units.unitNames[c]).toBeTruthy();
    }
  });

  it('reads a stored preference, with unset overrides following the preset', () => {
    const form = unitsFromView({ preset: 'metric', speed: 'kn' });
    expect(form.preset).toBe('metric');
    expect(form.overrides.speed).toBe('kn');
    expect(form.overrides.temperature).toBe('');
  });

  it('falls back to US units for a website with none stored', () => {
    expect(unitsFromView(undefined).preset).toBe('us');
  });

  it('sends a blank override as null, which follows the preset', () => {
    const form = unitsFromView({ preset: 'uk', rain: 'in' });
    form.overrides.rain = '';
    form.overrides.distance = 'km';
    expect(unitsToInput(form)).toEqual({
      preset: 'uk',
      temperature: null,
      speed: null,
      pressure: null,
      rain: null,
      snow: null,
      distance: 'km'
    });
  });
});
