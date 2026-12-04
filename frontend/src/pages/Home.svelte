<script lang="ts">
  import Title from '../lib/Title.svelte';
  import Teasers from '../lib/Teasers.svelte';
  import type { NodeSummary } from '../lib/types';

  let { nodes }: { nodes: NodeSummary[] } = $props();
</script>

<Title />

<h1>Latest content</h1>
<Teasers {nodes} />
