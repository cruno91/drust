import { fileURLToPath } from 'node:url';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import tailwindcss from '@tailwindcss/vite';
import { defineConfig } from 'vite';

export default defineConfig({
  plugins: [tailwindcss(), svelte()],
  // So that the pages of modules and sites can use drust's components.
  resolve: { alias: { $lib: fileURLToPath(new URL('./src/lib', import.meta.url)) } },
  // Bundles everything, so that the render server runs without node_modules.
  ssr: { noExternal: true },
  build: {
    manifest: true,
    rollupOptions: { input: 'src/main.ts' },
  },
});
