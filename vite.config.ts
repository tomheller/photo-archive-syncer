import { sveltekit } from '@sveltejs/kit/vite';
import adapter from '@sveltejs/adapter-static';
import { vitePreprocess } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vite';

export default defineConfig({
  plugins: [
    sveltekit({
      preprocess: vitePreprocess(),
      // Component styles are injected by the component itself instead of through virtual CSS modules, which the dev server
      // sometimes failed to produce ("failed to load virtual css module"), leaving Vite to read the .svelte file as CSS.
      compilerOptions: { css: 'injected' },
      adapter: adapter({ fallback: 'index.html' })
    })
  ],
  clearScreen: false,
  // preTransformRequests off: vite-plugin-svelte's component CSS can be requested by the server's own look-ahead before the
  // component has been compiled ("failed to load virtual css module"), which leaves that component unstyled.
  // no-store: a restarted dev server must not be asked for a component's CSS before the component itself (the webview's cache does that and causes "failed to load virtual css module")
  server: { port: 1420, strictPort: true, headers: { 'Cache-Control': 'no-store' }, preTransformRequests: false }
});
