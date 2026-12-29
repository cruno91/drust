<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link } from '@inertiajs/svelte';
    import type { NodeSummary, RevisionSummary } from '../lib/types';

  let {
    node,
    revisions,
    page,
    pages
  }: { node: NodeSummary; revisions: RevisionSummary[]; page: number; pages: number } = $props();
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
            {revision.stateLabel}{revision.isCurrent
              ? ', current version'
              : ''}
          </td>
          <td>{revision.note}</td>
        </tr>
      {/each}
    </tbody>
  </table>
</div>
{#if pages > 1}
  <nav class="pager" aria-label="Pages">
    {#if page > 1}<Link href={`/node/${node.id}/history?page=${page - 1}`}>Previous</Link>{/if}
    <span>Page {page} of {pages}</span>
    {#if page < pages}<Link href={`/node/${node.id}/history?page=${page + 1}`}>Next</Link>{/if}
  </nav>
{/if}
