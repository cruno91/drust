<script lang="ts">
  import { Link } from '@inertiajs/svelte';
  import { formatDate } from './date';
  import type { NodeSummary } from './types';

  let { nodes }: { nodes: NodeSummary[] } = $props();
</script>

{#each nodes as node (node.id)}
  <article class="teaser">
    <h2><Link href={node.url}>{node.title}</Link></h2>
    <p class="muted">{formatDate(node.created)}</p>
  </article>
{:else}
  <p class="muted">Nothing has been published yet.</p>
{/each}
