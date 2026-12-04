<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link } from '@inertiajs/svelte';
  import Teasers from '../lib/Teasers.svelte';
  import type { NodeSummary } from '../lib/types';

  interface Props {
    label: string;
    nodes: NodeSummary[];
    page: number;
    pages: number;
    path: string;
  }
  let { label, nodes, page, pages, path }: Props = $props();
</script>

<Title text={`${label}`} />

<h1>{label}</h1>
<Teasers {nodes} />
{#if pages > 1}
  <nav class="pager" aria-label="Pages">
    {#if page > 1}<Link href={`${path}?page=${page - 1}`}>Previous</Link>{/if}
    <span>Page {page} of {pages}</span>
    {#if page < pages}<Link href={`${path}?page=${page + 1}`}>Next</Link>{/if}
  </nav>
{/if}
