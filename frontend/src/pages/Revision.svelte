<script lang="ts">
  import Title from '../lib/Title.svelte';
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

<Title text={`Earlier version of ${node.title}`} />

<p><Link href={`/node/${node.id}/history`}>History</Link></p>
<article>
  <h1>{revision.title}</h1>
  <p class="muted">
    {revision.isCurrent ? 'Current version, saved' : 'Saved'}
    {new Date(revision.created * 1000).toLocaleString()} by {revision.author ?? 'unknown'}
  </p>
  {#if revision.note}<p class="muted">Note: {revision.note}</p>{/if}
  <Fields {fields} />
</article>
{#if canRestore && !revision.isCurrent}
  <div class="row">
    <button onclick={() => router.post(`/node/${node.id}/history/${revision.id}/restore`)}>
      Restore this version
    </button>
  </div>
{/if}
