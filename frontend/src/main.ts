import { createInertiaApp, type ResolvedComponent } from '@inertiajs/svelte';
import './app.css';
import Layout from './lib/Layout.svelte';

const pages = import.meta.glob<ResolvedComponent>('./pages/*.svelte', { eager: true });

createInertiaApp({
  resolve: (name) => pages[`./pages/${name}.svelte`],
  layout: () => Layout,
});
