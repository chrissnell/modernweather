import { describe, expect, it } from 'vitest';
import { air, battery, precipKind, sky, windCaption } from './rules';

describe('rules', () => {
  it('words the sky from solar against clear-sky solar', () => {
    expect(sky(0, 4)).toBe('Night');
    expect(sky(400, 500)).toBe('Clear');
    expect(sky(300, 500)).toBe('Partly cloudy');
    expect(sky(150, 500)).toBe('Cloudy');
    expect(sky(20, 500)).toBe('Overcast');
    expect(sky(undefined, 500)).toBeUndefined();
  });

  it('grades a 12 V battery as the old page did', () => {
    expect(battery(13.1)).toEqual({ word: 'Good', health: 'good' });
    expect(battery(12.6)?.word).toBe('Good');
    expect(battery(12.2)?.word).toBe('Fair');
    expect(battery(11.8)?.word).toBe('Low');
    expect(battery(undefined)).toBeUndefined();
  });

  it('uses the old page’s air-quality bands, upper bounds inclusive', () => {
    expect(air('pm25', 12)?.word).toBe('Good');
    expect(air('pm25', 12.1)?.word).toBe('Moderate');
    expect(air('co2', 420)?.word).toBe('Excellent');
    // Traffic lights only: the word carries the finer grade.
    expect(air('co2', 1800)).toEqual({ word: 'Poor', health: 'fair' });
    expect(air('pm25', 300)).toEqual({ word: 'Hazardous', health: 'bad' });
    expect(air('co2', 6000)).toEqual({ word: 'Dangerous', health: 'bad' });
    expect(air('co2', 1600)?.word).toBe('Poor');
    expect(air('nox', 1)?.word).toBe('Excellent');
    expect(air('aqi', 3)).toEqual({ word: 'Good', health: 'good' });
    expect(air('pm10', undefined)).toBeUndefined();
  });

  it('tells snow from rain by the forecast code', () => {
    expect(precipKind('::S')).toBe('snow');
    expect(precipKind('C:L:RS')).toBe('snow');
    expect(precipKind('::RW')).toBe('rain');
    expect(precipKind('::T')).toBe('rain');
    expect(precipKind('::CL')).toBeUndefined();
    expect(precipKind(undefined)).toBeUndefined();
  });

  it('capitalises the dial caption', () => {
    expect(windCaption(15, 19.4, 'SE', false, 'MPH')).toBe('From SE · Gusts 19 MPH');
    expect(windCaption(15, 19.4, 'SE', false, 'MPH', 134.6)).toBe('From SE 135° · Gusts 19 MPH');
    expect(windCaption(15, undefined, 'N', false, 'MPH', 359.7)).toBe('From N 0°');
    expect(windCaption(15, undefined, 'SE', false, 'MPH')).toBe('From SE');
    expect(windCaption(15, 24, undefined, false, 'KM/H')).toBe('Gusts 24 KM/H');
    expect(windCaption(0, 0, undefined, true, 'MPH')).toBe('Calm');
    expect(windCaption(undefined, undefined, undefined, false, 'MPH')).toBe('Wind unavailable');
  });
});
