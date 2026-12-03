import { svelte } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vite';

export default defineConfig({
  plugins: [svelte()],
  // Bundles everything, so that the render server runs without node_modules.
  ssr: { noExternal: true },
  build: {
    manifest: true,
    rollupOptions: { input: 'src/main.ts' },
  },
});
