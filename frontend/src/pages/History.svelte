<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link } from '@inertiajs/svelte';
  import { stateNames } from '../lib/states';
  import type { NodeSummary, RevisionSummary } from '../lib/types';

  let { node, revisions }: { node: NodeSummary; revisions: RevisionSummary[] } = $props();
</script>

<Title text={`History of ${node.title}`} />

<p><Link href={node.url}>{node.title}</Link></p>
<h1>History</h1>
<div class="scroll">
  <table>
    <thead><tr><th>Saved</th><th>By</th><th>Title</th><th>Status</th><th>Note</th></tr></thead>
    <tbody>
      {#each revisions as revision (revision.id)}
        <tr>
          <td>
            <Link href={`/node/${node.id}/history/${revision.id}`}>
              {new Date(revision.created * 1000).toLocaleString()}
            </Link>
          </td>
          <td>{revision.author ?? 'Unknown'}</td>
          <td>{revision.title}</td>
          <td>
            {stateNames[revision.state]}{revision.isCurrent
              ? ', current version'
              : ''}
          </td>
          <td>{revision.note}</td>
        </tr>
      {/each}
    </tbody>
  </table>
</div>
