<script lang="ts">
  import { router } from '@inertiajs/svelte';
  import History from '@lucide/svelte/icons/history';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import { Notice, PageHeader } from '$lib/ui';
  import Fields from '../lib/Fields.svelte';
  import type { NodeSummary, RevisionSummary, ShownField } from '../lib/types';

  interface Props {
    node: NodeSummary;
    fields: ShownField[];
    revision: RevisionSummary;
    canRestore: boolean;
  }
  let { node, fields, revision, canRestore }: Props = $props();

  const format = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' });
  const saved = $derived(
    `${revision.isCurrent ? 'Current version, saved' : 'Saved'} ${format.format(revision.created * 1000)} by ${revision.author ?? 'unknown'}.`,
  );
</script>

<PageHeader
  title={revision.title}
  documentTitle={`Earlier version of ${node.title}`}
  description={saved}
  breadcrumbs={[
    { label: 'Content', href: '/admin/content' },
    { label: node.title, href: node.url },
    { label: 'History', href: `/node/${node.id}/history` },
  ]}
>
  {#snippet actions()}
    {#if canRestore && !revision.isCurrent}
      <Button onclick={() => router.post(`/node/${node.id}/history/${revision.id}/restore`)}>
        <History aria-hidden="true" />Restore this version
      </Button>
    {/if}
  {/snippet}
  <p class="m-0 flex flex-wrap gap-1.5">
    <Badge variant={revision.state === 'published' ? 'default' : 'secondary'}>{revision.stateLabel}</Badge>
    {#if revision.isCurrent}<Badge variant="outline">Current version</Badge>{/if}
  </p>
</PageHeader>

{#if revision.note}<Notice title="Note for the team">{revision.note}</Notice>{/if}

<article
  aria-label={`The version saved ${format.format(revision.created * 1000)}`}
  class="bg-card text-card-foreground rounded-xl border p-4 shadow-xs sm:p-6 [&>section:first-child>h2]:mt-0"
>
  <Fields {fields} />
  {#if !fields.length}<p class="text-muted-foreground m-0">This version has no fields.</p>{/if}
</article>
