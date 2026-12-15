import type { Schemas } from '$lib/api/client';
import { UNIT_CHOICES, type UnitQuantity } from './copy/website';

export const UNIT_QUANTITIES = Object.keys(UNIT_CHOICES) as UnitQuantity[];

/** The Units section's state. An override of `''` follows the preset. */
export interface UnitsForm {
  preset: string;
  overrides: Record<UnitQuantity, string>;
}

export function unitsFromView(view: Schemas['UnitsView'] | undefined): UnitsForm {
  const overrides = {} as Record<UnitQuantity, string>;
  for (const q of UNIT_QUANTITIES) overrides[q] = view?.[q] ?? '';
  return { preset: view?.preset ?? 'us', overrides };
}

export function unitsToInput(form: UnitsForm): Schemas['UnitsInput'] {
  const input: Schemas['UnitsInput'] = { preset: form.preset };
  for (const q of UNIT_QUANTITIES) input[q] = form.overrides[q] || null;
  return input;
}

/** Whether any reading is shown in a unit other than the preset's. */
export function hasOverride(form: UnitsForm): boolean {
  return UNIT_QUANTITIES.some((q) => form.overrides[q] !== '');
}
