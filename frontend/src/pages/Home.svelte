<script lang="ts">
  import { Link } from '@inertiajs/svelte';
  import { formatDate } from '../lib/date';
  import type { NodeSummary } from '../lib/types';

  let { nodes }: { nodes: NodeSummary[] } = $props();
</script>

<svelte:head><title>Rustpal</title></svelte:head>

<h1>Latest content</h1>
{#each nodes as node (node.id)}
  <article class="teaser">
    <h2><Link href={node.url}>{node.title}</Link></h2>
    <p class="muted">{formatDate(node.created)}</p>
  </article>
{:else}
  <p class="muted">Nothing has been published yet.</p>
{/each}
