<script lang="ts">
  import { Link, router } from '@inertiajs/svelte';
  import CalendarClock from '@lucide/svelte/icons/calendar-clock';
  import History from '@lucide/svelte/icons/rotate-ccw';
  import Trash from '@lucide/svelte/icons/trash';
  import Pencil from '@lucide/svelte/icons/pencil';
  import { Badge } from '$lib/components/ui/badge';
  import { Button, buttonVariants } from '$lib/components/ui/button';
  import { ConfirmDialog, Notice, PageHeader } from '$lib/ui';
  import { formatDate } from '../lib/date';
  import Fields from '../lib/Fields.svelte';
  import ModerationPanel from '../lib/Moderation.svelte';
  import { stateName, type Moderation } from '../lib/states';
  import type { NodeSummary, ShownField } from '../lib/types';

  interface Props {
    node: NodeSummary;
    fields: ShownField[];
    canEdit: boolean;
    canDelete: boolean;
    canViewHistory: boolean;
    moderation: Moderation | null;
    /** Set when this page is a preview and not the real page. */
    preview?: { notice: string; problems: string[] };
  }
  let { node, fields, canEdit, canDelete, canViewHistory, moderation, preview }: Props = $props();

  const quiet = buttonVariants({ variant: 'ghost', size: 'sm' });
</script>

{#if preview}
  <Notice variant="warning" title={preview.notice}>
    {#if preview.problems.length}
      <p>Saving would not work yet:</p>
      <ul class="m-0 list-disc pl-5">
        {#each preview.problems as problem (problem)}<li>{problem}</li>{/each}
      </ul>
    {/if}
  </Notice>
{/if}
{#if moderation}<ModerationPanel id={node.id} {moderation} />{/if}

<article class="max-w-[46rem]">
  <PageHeader title={node.title} class="mb-8 [&_h1]:leading-tight sm:[&_h1]:text-4xl">
    {#snippet actions()}
      {#if canEdit}
        <Link href={`/node/${node.id}/edit`} data-slot="button" class={buttonVariants({ size: 'sm' })}>
          <Pencil aria-hidden="true" />Edit
        </Link>
      {/if}
      {#if canViewHistory}
        <Link href={`/node/${node.id}/history`} data-slot="button" class={quiet}>
          <History aria-hidden="true" />History
        </Link>
      {/if}
      {#if canEdit}
        <Link href={`/node/${node.id}/schedule`} data-slot="button" class={quiet}>
          <CalendarClock aria-hidden="true" />Schedule and share
        </Link>
      {/if}
      {#if canDelete}
        <ConfirmDialog
          title={`Delete “${node.title}”?`}
          description="This cannot be undone."
          confirmLabel="Delete"
          destructive
          onconfirm={() => router.post(`/node/${node.id}/delete`)}
        >
          {#snippet trigger(props)}
            <Button {...props} variant="destructive" size="sm"><Trash aria-hidden="true" />Delete</Button>
          {/snippet}
        </ConfirmDialog>
      {/if}
    {/snippet}
    <p class="text-muted-foreground m-0 flex flex-wrap items-center gap-x-2 gap-y-1 text-sm">
      <time datetime={new Date(node.created * 1000).toISOString()}>{formatDate(node.created)}</time>
      {#if !node.published}
        <Badge variant="secondary">{moderation?.stateLabel ?? stateName(node.state)}</Badge>
      {/if}
    </p>
  </PageHeader>
  <Fields {fields} />
</article>
