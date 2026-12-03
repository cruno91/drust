<script lang="ts">
  import { Link, router } from '@inertiajs/svelte';
  import Fields from '../lib/Fields.svelte';
  import type { NodeSummary, RevisionSummary, ShownField } from '../lib/types';

  interface Props {
    node: NodeSummary;
    fields: ShownField[];
    revision: RevisionSummary;
    canRestore: boolean;
  }
  let { node, fields, revision, canRestore }: Props = $props();
</script>

<svelte:head><title>Earlier version of {node.title} | Rustpal</title></svelte:head>

<p><Link href={`/node/${node.id}/history`}>History</Link></p>
<article>
  <h1>{revision.title}</h1>
  <p class="muted">
    {revision.isCurrent ? 'Current version, saved' : 'Saved'}
    {new Date(revision.created * 1000).toLocaleString()} by {revision.author ?? 'unknown'}
  </p>
  <Fields {fields} />
</article>
{#if canRestore && !revision.isCurrent}
  <div class="row">
    <button onclick={() => router.post(`/node/${node.id}/history/${revision.id}/restore`)}>
      Restore this version
    </button>
  </div>
{/if}
