import type { Component } from 'svelte';
import FjordLayout from './fjord/Layout.svelte';

/**
 * A look for the site. Its folder holds `theme.css`, which only sets CSS
 * variables, and optionally a `Layout.svelte` that replaces the layout of
 * public pages.
 */
export interface Theme {
  id: string;
  label: string;
  layout?: Component<{ children: import('svelte').Snippet }>;
}

// Add a theme here after adding its folder. The CSS is loaded below.
export const themes: Theme[] = [
  { id: 'default', label: 'Default' },
  { id: 'fjord', label: 'Fjord', layout: FjordLayout },
];

// Loaded for every page, so that changing theme needs no new request. Only
// the theme named on `<html>` applies.
import.meta.glob('./*/theme.css', { eager: true });
