<script lang="ts">
  import { PageHeader } from '$lib/ui';
  import Teasers from '../lib/Teasers.svelte';
  import type { NodeSummary } from '../lib/types';

  let { nodes }: { nodes: NodeSummary[] } = $props();
</script>

<!-- The front page's tab shows the site's name alone. -->
<PageHeader title="Latest content" documentTitle="" />
<Teasers {nodes} />
