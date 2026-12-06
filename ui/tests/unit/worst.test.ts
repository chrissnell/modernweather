import { describe, expect, it } from 'vitest';
import type { Schemas } from '../../src/lib/api/client';
import { worst } from '../../src/lib/live/worst';

const part = (id: string, tone: string) =>
  ({ id, badge: { tone, label: tone } }) as unknown as Schemas['ComponentView'];

describe('worst', () => {
  it('picks the part that needs attention, not the first one', () => {
    const parts = [part('wu:wu:a', 'success'), part('wu:wu:b', 'danger'), part('wu:wu:c', 'warning')];
    expect(worst(parts)?.id).toBe('wu:wu:b');
  });

  it('keeps the first of equals, and answers nothing for no parts', () => {
    expect(worst([part('a', 'success'), part('b', 'success')])?.id).toBe('a');
    expect(worst([])).toBeUndefined();
  });
});
