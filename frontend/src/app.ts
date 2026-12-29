import type { ResolvedComponent } from '@inertiajs/svelte';
import type { Component } from 'svelte';
import Layout from './lib/Layout.svelte';
import MissingPage from './lib/MissingPage.svelte';

const pages = import.meta.glob<ResolvedComponent>('./pages/*.svelte', { eager: true });

/** What a page shows when its component has no file, instead of nothing. */
function missing(name: string): ResolvedComponent {
  console.error(`There is no page component called ${name}: add frontend/src/pages/${name}.svelte`);
  const page = (anchor: Parameters<typeof MissingPage>[0], props: object) =>
    MissingPage(anchor, { ...props, name });
  return { default: page as Component };
}

/** How to find and wrap pages, in the browser and on the server. */
export const options = {
  resolve: (name: string) => pages[`./pages/${name}.svelte`] ?? missing(name),
  layout: () => Layout,
};
