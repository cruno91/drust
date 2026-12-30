<script lang="ts">
  import { Link, router } from '@inertiajs/svelte';
  import GitCompare from '@lucide/svelte/icons/git-compare';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import { PageHeader, Pager, TableCard } from '$lib/ui';
  import type { NodeSummary, RevisionSummary } from '../lib/types';

  let {
    node,
    revisions,
    page,
    pages,
  }: { node: NodeSummary; revisions: RevisionSummary[]; page: number; pages: number } = $props();

  // By default the newest version is compared with the one before it.
  let to = $state<number | undefined>(undefined);
  let from = $state<number | undefined>(undefined);
  const newer = $derived(to ?? revisions[0]?.id);
  const older = $derived(from ?? revisions[1]?.id);
  const ready = $derived(older !== undefined && newer !== undefined && older !== newer);

  const format = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' });
  const saved = (revision: RevisionSummary) => format.format(revision.created * 1000);

  function compare(event: SubmitEvent) {
    event.preventDefault();
    router.get(`/node/${node.id}/compare`, { from: older, to: newer });
  }
</script>

<PageHeader
  title="History"
  documentTitle={`History of ${node.title}`}
  description="Every saved version, newest first. Choose two to see what changed between them."
  breadcrumbs={[
    { label: 'Content', href: '/admin/content' },
    { label: node.title, href: node.url },
  ]}
/>

<form class="grid max-w-none gap-4" onsubmit={compare}>
  {#if revisions.length > 1}
    <div class="flex flex-wrap items-center gap-3">
      <Button type="submit" disabled={!ready}><GitCompare aria-hidden="true" />Compare versions</Button>
      <p class="text-muted-foreground m-0 text-sm">
        {ready ? 'Compares the versions chosen under “Older” and “Newer”.' : 'Choose two different versions.'}
      </p>
    </div>
  {/if}
  <TableCard caption={`Versions of ${node.title}`} hideCaption stacked>
    <thead>
      <tr class="bg-muted/40">
        <th scope="col" class="w-16 text-center">Older</th>
        <th scope="col" class="w-16 text-center">Newer</th>
        <th scope="col">Saved</th>
        <th scope="col">By</th>
        <th scope="col">Title</th>
        <th scope="col">Status</th>
        <th scope="col">Note</th>
      </tr>
    </thead>
    <tbody>
      {#each revisions as revision (revision.id)}
        <tr class="hover:bg-muted/40 last:*:border-b-0">
          <td data-label="Older" class="max-[32rem]:inline-block max-[32rem]:w-1/2 sm:text-center">
            <label class="inline-flex size-8 cursor-pointer items-center justify-center rounded-md hover:bg-muted">
              <input
                type="radio"
                name="older"
                class="accent-primary size-5"
                aria-label={`Compare from the version saved ${saved(revision)}`}
                checked={older === revision.id}
                onchange={() => (from = revision.id)}
              />
            </label>
          </td>
          <td data-label="Newer" class="max-[32rem]:inline-block max-[32rem]:w-1/2 sm:text-center">
            <label class="inline-flex size-8 cursor-pointer items-center justify-center rounded-md hover:bg-muted">
              <input
                type="radio"
                name="newer"
                class="accent-primary size-5"
                aria-label={`Compare to the version saved ${saved(revision)}`}
                checked={newer === revision.id}
                onchange={() => (to = revision.id)}
              />
            </label>
          </td>
          <td data-label="Saved">
            <Link href={`/node/${node.id}/history/${revision.id}`} class="font-medium whitespace-nowrap">
              <span class="sr-only">Version saved </span>{saved(revision)}
            </Link>
          </td>
          <td data-label="By">{revision.author ?? 'Unknown'}</td>
          <td data-label="Title">{revision.title}</td>
          <td data-label="Status">
            <span class="flex flex-wrap gap-1.5">
              <Badge variant={revision.state === 'published' ? 'default' : 'secondary'}>{revision.stateLabel}</Badge>
              {#if revision.isCurrent}<Badge variant="outline">Current version</Badge>{/if}
            </span>
          </td>
          <td data-label="Note" class={revision.note ? 'text-muted-foreground' : 'none'}>{revision.note}</td>
        </tr>
      {/each}
    </tbody>
  </TableCard>
</form>
<Pager {page} {pages} href={(n) => `/node/${node.id}/history?page=${n}`} label="Pages of versions" />
