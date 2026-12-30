import type { ResolvedComponent } from '@inertiajs/svelte';
import type { Component } from 'svelte';
import Layout from './lib/Layout.svelte';
import MissingPage from './lib/MissingPage.svelte';

const builtIn = import.meta.glob<ResolvedComponent>('./pages/*.svelte', { eager: true });
// `drust frontend` adds these for a site: the pages of its modules, named
// `<module>/<Page>`, and its own pages, which replace drust's of the same name.
const modules = import.meta.glob<ResolvedComponent>('./modules/*/*.svelte', { eager: true });
const site = import.meta.glob<ResolvedComponent>('./site/*.svelte', { eager: true });

/** The component of a page, or nothing if no file has its name. */
export function findPage(name: string): ResolvedComponent | undefined {
  return (
    site[`./site/${name}.svelte`] ??
    modules[`./modules/${name}.svelte`] ??
    builtIn[`./pages/${name}.svelte`]
  );
}

/** What a page shows when its component has no file, instead of nothing. */
function missing(name: string): ResolvedComponent {
  console.error(
    `There is no page component called ${name}: add frontend/src/pages/${name}.svelte, or the module's or site's page`,
  );
  const page = (anchor: Parameters<typeof MissingPage>[0], props: object) =>
    MissingPage(anchor, { ...props, name });
  return { default: page as Component };
}

/** How to find and wrap pages, in the browser and on the server. */
export const options = {
  resolve: (name: string) => findPage(name) ?? missing(name),
  layout: () => Layout,
};
