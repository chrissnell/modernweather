import { svelte } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vitest/config';

/**
 * Separate from `vite.config.ts` on purpose: the SvelteKit plugin wants a `.svelte-kit`
 * sync to have run and the unit tests are over plain TypeScript modules (§6.7 -- the
 * vocabulary mapping, the `applied_generation` derivation, the SSE state machine and the
 * status renderer), so they are the four things worth testing in isolation and none of
 * them needs the framework. The plain Svelte plugin is here only to compile runes in
 * `*.svelte.ts` modules such as the SSE stream.
 */
export default defineConfig({
  plugins: [svelte()],
  test: {
    environment: 'node',
    include: ['tests/unit/**/*.test.ts']
  }
});
