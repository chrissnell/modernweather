import { describe, expect, it } from 'vitest';
import {
  emptyForm,
  fromView,
  intervalProblem,
  portAfterTlsChange,
  toInput,
  tone
} from '../../src/lib/mqtt';
import type { Schemas } from '../../src/lib/api/client';

describe('the MQTT form', () => {
  it('starts with the defaults and every station', () => {
    const f = emptyForm();
    expect(f.port).toBe('1883');
    expect(f.interval).toBe('30');
    expect(f.allStations).toBe(true);
  });

  it('swaps the default port when TLS changes, and leaves a custom port alone', () => {
    expect(portAfterTlsChange('1883', true)).toBe('8883');
    expect(portAfterTlsChange('8883', false)).toBe('1883');
    expect(portAfterTlsChange('', true)).toBe('8883');
    expect(portAfterTlsChange('1999', true)).toBe('1999');
  });

  it('sends an empty password as null, which keeps the stored one', () => {
    const input = toInput({ ...emptyForm(), host: ' ha.local ', username: 'mw', password: '' });
    expect(input.host).toBe('ha.local');
    expect(input.password).toBeNull();
    expect(input.username).toBe('mw');
  });

  it('sends default numbers as null', () => {
    const input = toInput({ ...emptyForm(), host: 'ha.local' });
    expect(input.port).toBeNull();
    expect(input.interval_seconds).toBeNull();
  });

  it('round-trips a stored view', () => {
    const view = {
      enabled: true, host: 'ha.local', tls: true, port: 8884, username: 'mw',
      password: { is_set: true }, interval_seconds: 10, all_stations: false,
      stations: ['backyard']
    } as Schemas['MqttView'];
    const f = fromView(view);
    expect(f.port).toBe('8884');
    expect(f.password).toBe('');
    expect(f.stations).toEqual(['backyard']);
    expect(toInput(f).port).toBe(8884);
  });

  it('knows the shortest interval', () => {
    expect(intervalProblem('4')).toMatch(/5 seconds/);
    expect(intervalProblem('5')).toBeUndefined();
    expect(intervalProblem('')).toBeUndefined();
  });

  it('maps the light to a tone', () => {
    expect(tone('green')).toBe('success');
    expect(tone('amber')).toBe('warning');
    expect(tone('red')).toBe('danger');
    expect(tone('off')).toBe('neutral');
  });
});
