import type { Schemas } from '$lib/api/client';

const RANK: Record<string, number> = { danger: 4, warning: 3, info: 2, success: 1, neutral: 0 };

/**
 * The part whose badge is worst, so a service sharing several stations shows the one that
 * needs attention rather than whichever happened to be listed first.
 */
export function worst(
  parts: readonly Schemas['ComponentView'][]
): Schemas['ComponentView'] | undefined {
  let pick: Schemas['ComponentView'] | undefined;
  for (const p of parts) {
    if (!pick || (RANK[p.badge.tone] ?? 0) > (RANK[pick.badge.tone] ?? 0)) pick = p;
  }
  return pick;
}
