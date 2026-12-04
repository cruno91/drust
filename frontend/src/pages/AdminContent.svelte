<script lang="ts">
  import { Link } from '@inertiajs/svelte';
  import { stateNames } from '../lib/states';
  import Title from '../lib/Title.svelte';
  import type { NodeSummary, State } from '../lib/types';

  interface Item extends NodeSummary {
    /** State of a newer version that is waiting. */
    draft: State | null;
    canEdit: boolean;
  }
  /** `review` is whether only content that needs review is listed. */
  let { nodes, review }: { nodes: Item[]; review: boolean } = $props();
</script>

<Title text="Content" />

<div class="row">
  <h1>Content</h1>
  <span class="spacer"></span>
  <Link href="/node/add" class="button">Add content</Link>
</div>
<p class="row">
  <Link href="/admin/content" aria-current={review ? undefined : 'page'}>All</Link>
  <Link href="/admin/content?review=true" aria-current={review ? 'page' : undefined}>
    Needs review
  </Link>
</p>
{#if nodes.length}
  <div class="scroll">
    <table>
      <thead><tr><th>Title</th><th>Type</th><th>Status</th><th></th></tr></thead>
      <tbody>
        {#each nodes as node (node.id)}
          <tr>
            <td><Link href={node.draft ? `/node/${node.id}/draft` : node.url}>{node.title}</Link></td>
            <td>{node.type}</td>
            <td>
              {stateNames[node.state]}{node.draft
                ? `, newer version: ${stateNames[node.draft].toLowerCase()}`
                : ''}
            </td>
            <td>{#if node.canEdit}<Link href={`/node/${node.id}/edit`}>Edit</Link>{/if}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
{:else}
  <p class="muted">
    {review ? 'Nothing needs review.' : 'There is no content you can edit yet.'}
  </p>
{/if}
