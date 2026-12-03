<script lang="ts">
  import Teasers from '../lib/Teasers.svelte';
  import type { NodeSummary } from '../lib/types';

  let { name, nodes }: { name: string; nodes: NodeSummary[] } = $props();
</script>

<svelte:head><title>{name} | Rustpal</title></svelte:head>

<h1>{name}</h1>
<Teasers {nodes} />
