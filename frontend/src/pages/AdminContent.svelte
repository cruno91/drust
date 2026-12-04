<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link } from '@inertiajs/svelte';
  import { stateNames } from '../lib/states';
  import type { NodeSummary } from '../lib/types';

  let { nodes }: { nodes: NodeSummary[] } = $props();
</script>

<Title text="Content" />

<div class="row">
  <h1>Content</h1>
  <span class="spacer"></span>
  <Link href="/node/add" class="button">Add content</Link>
</div>
{#if nodes.length}
  <div class="scroll">
    <table>
      <thead><tr><th>Title</th><th>Type</th><th>Status</th><th></th></tr></thead>
      <tbody>
        {#each nodes as node (node.id)}
          <tr>
            <td><Link href={node.url}>{node.title}</Link></td>
            <td>{node.type}</td>
            <td>{stateNames[node.state]}</td>
            <td><Link href={`/node/${node.id}/edit`}>Edit</Link></td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
{:else}
  <p class="muted">There is no content you can edit yet.</p>
{/if}
