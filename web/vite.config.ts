import { svelte } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vite';
import { mockApi } from './mock/server.ts';

// The station page. mw-web embeds build/ and serves index.html at `/` with the website's
// title filled in, and build/web/ (content-hashed) under `/web/`. `portal-data` is the
// portal page's data client; mw-web finds `web/portal-data-<hash>.js` and links it.
//
// `pnpm dev` proxies the data API to a running daemon: MW_TARGET=http://127.0.0.1:8080.
// `pnpm dev:mock` answers it with made-up data instead; MW_MOCK=calm|down picks other scenarios.
const target = process.env.MW_TARGET ?? 'http://127.0.0.1:8080';
const mock = process.env.MW_MOCK as 'full' | 'calm' | 'down' | undefined;

export default defineConfig({
  plugins: [svelte(), ...(mock ? [mockApi(mock)] : [])],
  build: {
    outDir: 'build',
    emptyOutDir: false,
    assetsDir: 'web',
    sourcemap: false,
    // MapLibre (about 1 MB) is its own chunk, fetched only when the radar nears the screen.
    chunkSizeWarningLimit: 1100,
    rollupOptions: {
      input: { index: 'index.html', 'portal-data': 'src/portal-data.ts' }
    },
    target: 'es2022'
  },
  server: {
    proxy: mock ? {} : { '/modernweather.data.v2.WeatherData': { target, changeOrigin: false } }
  }
});
