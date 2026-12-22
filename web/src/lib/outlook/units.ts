// The units the outlook is written in. Rules work in canonical US units
// (°F, mph, inches, inHg); only the rendered text converts.

import { Unit } from '../../gen/data_v2_values_pb';

export type TemperatureUnit = Unit.DEG_F | Unit.DEG_C;
export type SpeedUnit = Unit.MPH | Unit.KM_PER_H | Unit.M_PER_S | Unit.KN;
export type PressureUnit = Unit.IN_HG | Unit.H_PA | Unit.K_PA | Unit.MM_HG;
export type LengthUnit = Unit.IN | Unit.MM | Unit.CM;

export interface DisplayUnits {
  temperature: TemperatureUnit;
  speed: SpeedUnit;
  pressure: PressureUnit;
  rain: LengthUnit;
  snow: LengthUnit;
}

export const US_UNITS: DisplayUnits = {
  temperature: Unit.DEG_F,
  speed: Unit.MPH,
  pressure: Unit.IN_HG,
  rain: Unit.IN,
  snow: Unit.IN
};

export const METRIC_UNITS: DisplayUnits = {
  temperature: Unit.DEG_C,
  speed: Unit.KM_PER_H,
  pressure: Unit.H_PA,
  rain: Unit.MM,
  snow: Unit.CM
};

// Each unit's size in a base unit: m/s, metres, hPa.
const SPEED: Partial<Record<Unit, number>> = {
  [Unit.MPH]: 0.44704,
  [Unit.KM_PER_H]: 1 / 3.6,
  [Unit.M_PER_S]: 1,
  [Unit.KN]: 1852 / 3600
};
const LENGTH: Partial<Record<Unit, number>> = {
  [Unit.IN]: 0.0254,
  [Unit.MM]: 0.001,
  [Unit.CM]: 0.01
};
const PRESSURE: Partial<Record<Unit, number>> = {
  [Unit.IN_HG]: 33.8639,
  [Unit.H_PA]: 1,
  [Unit.K_PA]: 10,
  [Unit.MM_HG]: 1.33322
};
const SYMBOL: Partial<Record<Unit, string>> = {
  [Unit.MPH]: 'mph',
  [Unit.KM_PER_H]: 'km/h',
  [Unit.M_PER_S]: 'm/s',
  [Unit.KN]: 'kn',
  [Unit.IN]: 'in',
  [Unit.MM]: 'mm',
  [Unit.CM]: 'cm',
  [Unit.IN_HG]: 'inHg',
  [Unit.H_PA]: 'hPa',
  [Unit.K_PA]: 'kPa',
  [Unit.MM_HG]: 'mmHg'
};

export const symbol = (unit: Unit): string => SYMBOL[unit] ?? '';

function scale(table: Partial<Record<Unit, number>>, value: number, from: Unit, to: Unit): number {
  const a = table[from];
  const b = table[to];
  return a === undefined || b === undefined || a === b ? value : (value * a) / b;
}

/** A temperature in `unit` as °F; other units pass through. */
export function toFahrenheit(value: number, unit: Unit): number {
  return unit === Unit.DEG_C ? (value * 9) / 5 + 32 : value;
}

export function fromFahrenheit(value: number, unit: Unit): number {
  return unit === Unit.DEG_C ? ((value - 32) * 5) / 9 : value;
}

export const toMph = (value: number, unit: Unit) => scale(SPEED, value, unit, Unit.MPH);
export const fromMph = (value: number, unit: Unit) => scale(SPEED, value, Unit.MPH, unit);
export const toInches = (value: number, unit: Unit) => scale(LENGTH, value, unit, Unit.IN);
export const fromInches = (value: number, unit: Unit) => scale(LENGTH, value, Unit.IN, unit);
const fromInHg = (value: number, unit: Unit) => scale(PRESSURE, value, Unit.IN_HG, unit);

/** Rounds half away from zero, as Swift's `rounded()`. */
export function round(value: number): number {
  return Math.sign(value) * Math.round(Math.abs(value));
}

function whole(value: number): string {
  const r = round(value);
  return String(r === 0 ? 0 : r);
}

/** Fixed places, with trailing zeros dropped ("2.0" → "2", "1.50" → "1.5"). */
function decimal(value: number, places: number): string {
  let text = value.toFixed(places);
  if (text.includes('.')) text = text.replace(/0+$/, '').replace(/\.$/, '');
  return text === '-0' ? '0' : text;
}

/** "9°": whole degrees, no unit letter. */
export function formatTemperature(f: number, units: DisplayUnits): string {
  return `${whole(fromFahrenheit(f, units.temperature))}°`;
}

/** "24 mph", "39 km/h". */
export function formatSpeed(mph: number, units: DisplayUnits): string {
  return `${whole(fromMph(mph, units.speed))} ${symbol(units.speed)}`;
}

/** "0.12 inHg", "4.1 hPa". */
export function formatPressure(inHg: number, units: DisplayUnits): string {
  const places = units.pressure === Unit.IN_HG ? 2 : 1;
  return `${decimal(fromInHg(inHg, units.pressure), places)} ${symbol(units.pressure)}`;
}

function length(inches: number, unit: LengthUnit, inchPlaces: number): string {
  if (unit === Unit.IN) return `${decimal(inches, inchPlaces)}″`;
  return `${decimal(fromInches(inches, unit), 1)} ${symbol(unit)}`;
}

/** "1.84″", "47 mm". */
export const formatRain = (inches: number, units: DisplayUnits) => length(inches, units.rain, 2);

/** "46.3″", "5 cm". */
export const formatSnow = (inches: number, units: DisplayUnits) => length(inches, units.snow, 1);
