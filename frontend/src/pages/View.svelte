<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link } from '@inertiajs/svelte';
  import Teasers from '../lib/Teasers.svelte';
  import Rows from '../lib/Rows.svelte';
  import type { NodeSummary } from '../lib/types';
  import ExposedForm from '../lib/ExposedForm.svelte';
  import type { Control, Display, Row } from '../lib/views';

  interface Props {
    label: string;
    nodes: NodeSummary[];
    page: number;
    pages: number;
    path: string;
    display: Display;
    headings: string[];
    rows: Row[];
    grouped: boolean;
    controls: Control[];
  }
  let { label, nodes, page, pages, path, display, headings, rows, grouped, controls }: Props = $props();

  /** The address of another page, keeping what visitors chose. */
  function pageUrl(number: number) {
    const query = new URLSearchParams();
    for (const control of controls) {
      if (control.input === 'range') {
        if (control.value) query.set(`${control.key}_from`, control.value);
        if (control.value_to) query.set(`${control.key}_to`, control.value_to);
      } else if (control.value) {
        query.set(control.key, control.value);
      }
    }
    query.set('page', String(number));
    return `${path}?${query}`;
  }
</script>

<Title text={`${label}`} />

<h1>{label}</h1>
{#if controls.length}<ExposedForm {controls} {path} />{/if}
{#if display.type === 'teasers'}
  <Teasers {nodes} />
{:else}
  <Rows display={display.type} {headings} {rows} {grouped} />
{/if}
{#if pages > 1}
  <nav class="pager" aria-label="Pages">
    {#if page > 1}<Link href={pageUrl(page - 1)}>Previous</Link>{/if}
    <span>Page {page} of {pages}</span>
    {#if page < pages}<Link href={pageUrl(page + 1)}>Next</Link>{/if}
  </nav>
{/if}
