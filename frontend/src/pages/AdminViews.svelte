<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link } from '@inertiajs/svelte';
  import type { View } from '../lib/views';

  let { views }: { views: View[] } = $props();
</script>

<Title text="Views" />

<div class="row">
  <h1>Views</h1>
  <span class="spacer"></span>
  <Link href="/admin/add-view" class="button">Add view</Link>
</div>
{#if views.length}
  <div class="scroll">
    <table>
      <thead><tr><th>Name</th><th>Path</th><th>Actions</th></tr></thead>
      <tbody>
        {#each views as view (view.id)}
          <tr>
            <td>{view.label}</td>
            <td><Link href={view.path}>{view.path}</Link></td>
            <td><Link href={`/admin/views/${view.id}`}>Edit</Link></td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
{:else}
  <p class="muted">A view is a list of content at its own address, such as /news.</p>
{/if}
