import { sveltekit } from '@sveltejs/kit/vite';
import adapter from '@sveltejs/adapter-static';
import { vitePreprocess } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vite';

export default defineConfig({
  plugins: [
    sveltekit({
      preprocess: vitePreprocess(),
      adapter: adapter({ fallback: 'index.html' })
    })
  ],
  clearScreen: false,
  // no-store: a restarted dev server must not be asked for a component's CSS before the component itself (the webview's cache does that and causes "failed to load virtual css module")
  server: { port: 1420, strictPort: true, headers: { 'Cache-Control': 'no-store' } }
});
