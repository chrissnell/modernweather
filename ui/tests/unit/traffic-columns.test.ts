import { describe, expect, it } from 'vitest';
import {
  DEFAULT_SHOWN,
  MAX_WIDTH,
  MIN_WIDTH,
  defaultPrefs,
  gridTemplate,
  parsePrefs,
  toggleColumn,
  type ColumnId
} from '../../src/routes/system/traffic/columns';

describe('parsePrefs', () => {
  it('nothing saved gives the defaults', () => {
    expect(parsePrefs(null)).toEqual(defaultPrefs());
  });

  it('broken JSON gives the defaults', () => {
    expect(parsePrefs('{nope')).toEqual(defaultPrefs());
  });

  it('keeps known columns in table order and drops unknown ones', () => {
    const p = parsePrefs(JSON.stringify({ shown: ['took', 'bogus', 'path', 'ip'] }));
    expect(p.shown).toEqual(['ip', 'path', 'took']);
  });

  it('an empty choice falls back to the default columns', () => {
    expect(parsePrefs(JSON.stringify({ shown: [] })).shown).toEqual(DEFAULT_SHOWN);
  });

  it('clamps widths and drops bad ones', () => {
    const p = parsePrefs(
      JSON.stringify({ widths: { path: 99999, ts: 1, from: 'wide', nope: 100 }, wrap: true })
    );
    expect(p.widths).toEqual({ path: MAX_WIDTH, ts: MIN_WIDTH });
    expect(p.wrap).toBe(true);
  });
});

describe('toggleColumn', () => {
  it('adds a column in table order', () => {
    expect(toggleColumn(['ts', 'path'], 'ip')).toEqual(['ts', 'ip', 'path']);
  });

  it('removes a column', () => {
    expect(toggleColumn(['ts', 'path'], 'ts')).toEqual(['path']);
  });

  it('keeps the last column', () => {
    expect(toggleColumn(['path'], 'path')).toEqual(['path']);
  });
});

describe('gridTemplate', () => {
  it('uses dragged widths and defaults, between empty end tracks', () => {
    const p = { ...defaultPrefs(), shown: ['ts', 'path', 'took'] as ColumnId[], widths: {} };
    expect(gridTemplate(p)).toBe('0px 6.5rem minmax(12rem, 2fr) 4.5rem 0px');
  });

  it('stretches the end track when every column is fixed', () => {
    const p = { ...defaultPrefs(), shown: ['ts', 'path'] as ColumnId[], widths: { path: 700 } };
    expect(gridTemplate(p)).toBe('0px 6.5rem 700px minmax(0px, 1fr)');
  });
});
