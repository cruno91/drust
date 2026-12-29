<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link, router } from '@inertiajs/svelte';
  import type { NodeSummary, RevisionSummary } from '../lib/types';

  let {
    node,
    revisions,
    page,
    pages
  }: { node: NodeSummary; revisions: RevisionSummary[]; page: number; pages: number } = $props();

  // By default the newest version is compared with the one before it.
  let to = $state<number | undefined>(undefined);
  let from = $state<number | undefined>(undefined);
  const newer = $derived(to ?? revisions[0]?.id);
  const older = $derived(from ?? revisions[1]?.id);

  function compare(event: SubmitEvent) {
    event.preventDefault();
    router.get(`/node/${node.id}/compare`, { from: older, to: newer });
  }
</script>

<Title text={`History of ${node.title}`} />

<p><Link href={node.url}>{node.title}</Link></p>
<h1>History</h1>
<form onsubmit={compare}>
  <div class="scroll">
    <table>
      <thead>
        <tr>
          <th>Older</th><th>Newer</th><th>Saved</th><th>By</th><th>Title</th><th>Status</th><th>Note</th>
        </tr>
      </thead>
      <tbody>
        {#each revisions as revision (revision.id)}
          <tr>
            <td>
              <input
                type="radio"
                name="older"
                aria-label={`Compare from the version saved ${new Date(revision.created * 1000).toLocaleString()}`}
                checked={older === revision.id}
                onchange={() => (from = revision.id)}
              />
            </td>
            <td>
              <input
                type="radio"
                name="newer"
                aria-label={`Compare to the version saved ${new Date(revision.created * 1000).toLocaleString()}`}
                checked={newer === revision.id}
                onchange={() => (to = revision.id)}
              />
            </td>
            <td>
              <Link href={`/node/${node.id}/history/${revision.id}`}>
                {new Date(revision.created * 1000).toLocaleString()}
              </Link>
            </td>
            <td>{revision.author ?? 'Unknown'}</td>
            <td>{revision.title}</td>
            <td>
              {revision.stateLabel}{revision.isCurrent ? ', current version' : ''}
            </td>
            <td>{revision.note}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
  {#if revisions.length > 1}
    <p><button disabled={older === undefined || newer === undefined || older === newer}>Compare versions</button></p>
  {/if}
</form>
{#if pages > 1}
  <nav class="pager" aria-label="Pages">
    {#if page > 1}<Link href={`/node/${node.id}/history?page=${page - 1}`}>Previous</Link>{/if}
    <span>Page {page} of {pages}</span>
    {#if page < pages}<Link href={`/node/${node.id}/history?page=${page + 1}`}>Next</Link>{/if}
  </nav>
{/if}
