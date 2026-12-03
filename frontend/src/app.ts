import type { ResolvedComponent } from '@inertiajs/svelte';
import Layout from './lib/Layout.svelte';

const pages = import.meta.glob<ResolvedComponent>('./pages/*.svelte', { eager: true });

/** How to find and wrap pages, in the browser and on the server. */
export const options = {
  resolve: (name: string) => pages[`./pages/${name}.svelte`],
  layout: () => Layout,
};
