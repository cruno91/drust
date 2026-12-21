<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link } from '@inertiajs/svelte';
  import Teasers from '../lib/Teasers.svelte';
  import Rows from '../lib/Rows.svelte';
  import type { NodeSummary } from '../lib/types';
  import type { Display, Row } from '../lib/views';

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
  }
  let { label, nodes, page, pages, path, display, headings, rows, grouped }: Props = $props();
</script>

<Title text={`${label}`} />

<h1>{label}</h1>
{#if display.type === 'teasers'}
  <Teasers {nodes} />
{:else}
  <Rows display={display.type} {headings} {rows} {grouped} />
{/if}
{#if pages > 1}
  <nav class="pager" aria-label="Pages">
    {#if page > 1}<Link href={`${path}?page=${page - 1}`}>Previous</Link>{/if}
    <span>Page {page} of {pages}</span>
    {#if page < pages}<Link href={`${path}?page=${page + 1}`}>Next</Link>{/if}
  </nav>
{/if}
