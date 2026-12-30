<script lang="ts">
  import { Link } from '@inertiajs/svelte';
  import LayoutList from '@lucide/svelte/icons/layout-list';
  import Plus from '@lucide/svelte/icons/plus';
  import { Badge } from '$lib/components/ui/badge';
  import { buttonVariants } from '$lib/components/ui/button';
  import { EmptyState, PageHeader, TableCard } from '$lib/ui';
  import type { View } from '../lib/views';

  let { views }: { views: View[] } = $props();
  const shownAs = { teasers: 'Titles and dates', list: 'List', table: 'Table' };
</script>

{#snippet addLink()}
  <Link href="/admin/add-view" data-slot="button" class={buttonVariants()}><Plus aria-hidden="true" />Add view</Link>
{/snippet}

<PageHeader
  title="Views"
  description="A view is a list of content at its own address, such as /news."
  actions={addLink}
/>

{#if views.length}
  <TableCard caption="Views" hideCaption stacked>
    <thead>
      <tr><th scope="col">Name</th><th scope="col">Path</th><th scope="col">Shown as</th></tr>
    </thead>
    <tbody>
      {#each views as view (view.id)}
        <tr>
          <th scope="row" data-label="Name" class="font-normal">
            <Link href={`/admin/views/${view.id}`} class="font-medium">{view.label}</Link>
          </th>
          <td data-label="Path">
            <Link href={view.path} class="font-mono text-xs">{view.path}</Link>
          </td>
          <td data-label="Shown as">
            <Badge variant="secondary">{shownAs[view.display?.type ?? 'teasers']}</Badge>
          </td>
        </tr>
      {/each}
    </tbody>
  </TableCard>
{:else}
  <EmptyState
    icon={LayoutList}
    title="No views yet"
    description="Add one to list content at its own address, such as the latest news."
  />
{/if}
