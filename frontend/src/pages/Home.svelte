<script lang="ts">
  import Teasers from '../lib/Teasers.svelte';
  import type { NodeSummary } from '../lib/types';

  let { nodes }: { nodes: NodeSummary[] } = $props();
</script>

<svelte:head><title>Rustpal</title></svelte:head>

<h1>Latest content</h1>
<Teasers {nodes} />
