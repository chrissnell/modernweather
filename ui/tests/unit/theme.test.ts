import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';

/**
 * The inline theme boot script in `src/app.html`, which runs before first paint and so is
 * invisible to the type checker. It must write `data-theme` only for an explicit stored
 * choice (an attribute pins the theme and stops app.css following the device), never
 * fall back to a theme when storage is denied, and use the same `theme` key the shell's
 * theme menu writes.
 */
const html = readFileSync(new URL('../../src/app.html', import.meta.url), 'utf8');
const script = html.slice(html.indexOf('<script>'), html.indexOf('</script>'));

describe('the theme boot script', () => {
  it('reads the key the theme menu writes', () => {
    expect(script).toContain("localStorage.getItem('theme')");
    expect(script, 'a key of our own is a choice the toggle cannot see').not.toMatch(
      /(chonky|mw)-theme/
    );
  });

  it('writes an attribute only for an explicit choice', () => {
    // Every `setAttribute` in the script must be inside the branch that tested the stored
    // value. Asserted structurally rather than by eye: the guard has to be above it.
    const guard = script.indexOf("stored === 'dark'");
    const writes = [...script.matchAll(/setAttribute\(/g)].map((m) => m.index ?? -1);
    expect(guard, 'the script no longer tests the stored value').toBeGreaterThan(-1);
    expect(writes.length, 'the script writes no attribute at all').toBeGreaterThan(0);
    for (const at of writes) {
      expect(at, 'an attribute is written outside the stored-choice branch').toBeGreaterThan(
        guard
      );
    }
  });

  it('writes nothing when storage is denied', () => {
    // The `catch` must not fall back to a theme: no attribute means the device decides,
    // which is the better failure than defaulting everyone to one of them.
    const tail = script.slice(script.indexOf('catch'));
    expect(tail).not.toContain('setAttribute');
  });

  it('never hard-codes a theme as the answer', () => {
    expect(script).not.toMatch(/setAttribute\(\s*'data-theme'\s*,\s*'(dark|light)'\s*\)/);
  });
});
