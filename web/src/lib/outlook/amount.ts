// The amount words shared by the summaries and the day note:
// "about 2″", "about 3–4″", "less than 1 cm", in the display units.

import { Unit } from '../../gen/data_v2_values_pb';
import type { Amount } from './types';
import { fromInches, round, symbol, type DisplayUnits, type LengthUnit } from './units';

type Form = { kind: 'lessThan'; value: number } | { kind: 'about'; value: number } | { kind: 'between'; a: number; b: number };

export interface ApproximateAmount {
  form: Form;
  unit: LengthUnit;
  places: number;
}

/**
 * Snow (in or cm) and rain in mm are given to whole units; rain and ice in inches
 * to the nearest tenth. A whole-unit amount more than a quarter from the nearest
 * whole number is a range ("about 3–4″"). Under three quarters of a step is
 * "less than" one step.
 */
export function approximateAmount(amount: Amount, units: DisplayUnits): ApproximateAmount {
  const unit = amount.kind === 'snow' ? units.snow : units.rain;
  const step = amount.kind !== 'snow' && unit === Unit.IN ? 0.1 : 1;
  const places = step < 1 ? 1 : 0;
  const n = fromInches(amount.inches, unit) / step;
  const nearest = round(n);
  let form: Form;
  if (n < 0.75) form = { kind: 'lessThan', value: step };
  else if (n < 1.25) form = { kind: 'about', value: step };
  else if (step < 1 || Math.abs(n - nearest) <= 0.25) form = { kind: 'about', value: nearest * step };
  else form = { kind: 'between', a: Math.floor(n) * step, b: Math.ceil(n) * step };
  return { form, unit, places };
}

/** "about 3–4″", "less than 1 cm". */
export function writtenAmount({ form, unit, places }: ApproximateAmount): string {
  const suffix = unit === Unit.IN ? '″' : ` ${symbol(unit)}`;
  const n = (v: number) => v.toFixed(places);
  switch (form.kind) {
    case 'lessThan':
      return `less than ${n(form.value)}${suffix}`;
    case 'about':
      return `about ${n(form.value)}${suffix}`;
    case 'between':
      return `about ${n(form.a)}–${n(form.b)}${suffix}`;
  }
}

/** "about 3 to 4 inches", "less than 1 centimeter". */
export function spokenAmount({ form, unit, places }: ApproximateAmount): string {
  const n = (v: number) => v.toFixed(places);
  const base = unit === Unit.CM ? 'centimeter' : unit === Unit.MM ? 'millimeter' : 'inch';
  const name = (plural: boolean) => (plural ? (base === 'inch' ? 'inches' : `${base}s`) : base);
  switch (form.kind) {
    case 'lessThan':
      return `less than ${n(form.value)} ${name(form.value !== 1)}`;
    case 'about':
      return `about ${n(form.value)} ${name(form.value !== 1)}`;
    case 'between':
      return `about ${n(form.a)} to ${n(form.b)} ${name(true)}`;
  }
}
