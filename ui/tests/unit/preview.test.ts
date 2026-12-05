import { describe, expect, it } from 'vitest';
import { previewSentence } from '../../src/lib/live/save.svelte';
import { home } from '../../src/lib/copy';
import type { Schemas } from '../../src/lib/api/client';

function named(id: string): Schemas['Named'] {
  return { id, display: id, href: '/', section: 'system' } as Schemas['Named'];
}

function applied(restart: number, unchanged: number): Schemas['Applied'] {
  return {
    affects: [],
    committed: false,
    generation: 1,
    valid: true,
    warnings: [],
    diff: {
      restart: Array.from({ length: restart }, (_, i) => named(`c${i}`)),
      start: [],
      stop: [],
      unchanged,
    },
  };
}

describe('previewSentence', () => {
  // Adding a station restarts every component but the web server, so one is unchanged.
  it('says why nearly everything restarts when only the web server is left alone', () => {
    expect(previewSentence(applied(20, 1))).toContain(home.preview.everything);
  });

  it('counts what is left alone otherwise, in the singular for one', () => {
    expect(previewSentence(applied(1, 1))).toContain('1 other thing is left alone.');
    expect(previewSentence(applied(1, 5))).toContain('5 other things are left alone.');
  });
});
