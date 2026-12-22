import { Unit } from '../gen/data_v2_values_pb';

/** The short label printed after a value, as the catalogue spells it. */
const LABEL: Partial<Record<Unit, string>> = {
  [Unit.DEG_F]: '°F',
  [Unit.DEG_C]: '°C',
  [Unit.MPH]: 'mph',
  [Unit.KM_PER_H]: 'km/h',
  [Unit.M_PER_S]: 'm/s',
  [Unit.KN]: 'kn',
  [Unit.AQI]: 'AQI',
  [Unit.DEG]: '°',
  [Unit.IN]: 'in',
  [Unit.IN_HG]: 'inHg',
  [Unit.IN_PER_HOUR]: 'in/h',
  [Unit.MM]: 'mm',
  [Unit.MM_PER_HOUR]: 'mm/h',
  [Unit.CM]: 'cm',
  [Unit.CM_PER_HOUR]: 'cm/h',
  [Unit.H_PA]: 'hPa',
  [Unit.K_PA]: 'kPa',
  [Unit.MM_HG]: 'mmHg',
  [Unit.PERCENT]: '%',
  [Unit.PPM]: 'ppm',
  [Unit.UG_PER_M3]: 'µg/m³',
  [Unit.V]: 'V',
  [Unit.W_PER_M2]: 'W/m²',
  [Unit.MI]: 'mi',
  [Unit.KM]: 'km',
  [Unit.M]: 'm',
  [Unit.FT]: 'ft'
};

export function label(unit: Unit | undefined): string {
  return unit === undefined ? '' : (LABEL[unit] ?? '');
}

/** The centre of the wind dial prints its unit in capitals: MPH, KM/H, M/S, KN. */
export function dialLabel(unit: Unit | undefined): string {
  return label(unit).toUpperCase();
}

/** Spoken names, for the dial's accessible description. */
export function spokenSpeed(unit: Unit | undefined): string {
  switch (unit) {
    case Unit.KM_PER_H:
      return 'kilometres per hour';
    case Unit.M_PER_S:
      return 'metres per second';
    case Unit.KN:
      return 'knots';
    default:
      return 'miles per hour';
  }
}

/** Decimal places a value in this unit is shown with. */
export function places(unit: Unit | undefined): number {
  switch (unit) {
    case Unit.IN:
    case Unit.IN_HG:
    case Unit.IN_PER_HOUR:
      return 2;
    case Unit.MM_HG:
    case Unit.K_PA:
    case Unit.CM:
    case Unit.CM_PER_HOUR:
    case Unit.MM:
    case Unit.MM_PER_HOUR:
    case Unit.M_PER_S:
    case Unit.V:
      return 1;
    default:
      return 0;
  }
}

/**
 * A value with its unit: `45°`, `15 mph`, `0.31″`, `30.12 inHg`. Temperatures carry only the
 * degree sign and inches the inch mark, as on the old page and in the app.
 */
export function format(value: number | undefined, unit: Unit | undefined, digits = places(unit)): string {
  if (value === undefined || !Number.isFinite(value)) return '–';
  const n = value.toFixed(digits);
  const text = n === `-${(0).toFixed(digits)}` ? n.slice(1) : n;
  switch (unit) {
    case Unit.DEG_F:
    case Unit.DEG_C:
    case Unit.DEG:
      return `${text}°`;
    case Unit.IN:
      return `${text}″`;
    case Unit.PERCENT:
      return `${text}%`;
    case undefined:
    case Unit.UNSPECIFIED:
    case Unit.INDEX:
    case Unit.UNITLESS:
    case Unit.COUNT:
      return text;
    default:
      return `${text} ${label(unit)}`;
  }
}

/** Converts a value in `unit` to °F, mph or inches, for logic written in US units. */
export function toUS(value: number, unit: Unit | undefined): number {
  switch (unit) {
    case Unit.DEG_C:
      return (value * 9) / 5 + 32;
    case Unit.KM_PER_H:
      return value / 1.609344;
    case Unit.M_PER_S:
      return value * 2.2369363;
    case Unit.KN:
      return value * 1.1507794;
    case Unit.MM:
    case Unit.MM_PER_HOUR:
      return value / 25.4;
    case Unit.CM:
    case Unit.CM_PER_HOUR:
      return value / 2.54;
    default:
      return value;
  }
}

/** The other way: a °F value in the display unit. */
export function fromFahrenheit(value: number, unit: Unit | undefined): number {
  return unit === Unit.DEG_C ? ((value - 32) * 5) / 9 : value;
}
