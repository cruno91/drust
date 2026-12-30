<script lang="ts">
  import { Badge } from '$lib/components/ui/badge';
  import * as Card from '$lib/components/ui/card';
  import { Label } from '$lib/components/ui/label';
  import { Switch } from '$lib/components/ui/switch';
  import { EmptyState, PageHeader } from '$lib/ui';
  import { cn } from '$lib/utils';
  import type { NodeSummary, RevisionSummary } from '../lib/types';

  interface Line {
    kind: 'same' | 'added' | 'removed';
    text: string;
  }
  interface Difference {
    name: string;
    label: string;
    changed: boolean;
    lines: Line[];
  }
  interface Props {
    node: NodeSummary;
    from: RevisionSummary;
    to: RevisionSummary;
    diffs: Difference[];
  }
  let { node, from, to, diffs }: Props = $props();

  const format = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' });
  const changed = $derived(diffs.filter((diff) => diff.changed));
  let all = $state(false);
  const shown = $derived(all ? diffs : changed);
  const id = $props.id();

  // Added and removed lines differ by a sign and a word too, never by colour alone (WCAG 1.4.1).
  const marks = { same: ' ', added: '+', removed: '−' };
  const words = { same: '', added: 'Added: ', removed: 'Removed: ' };
  const tones = {
    same: '',
    added: 'bg-success/10 border-success',
    removed: 'bg-destructive/10 border-destructive',
  };
</script>

{#snippet version(heading: string, revision: RevisionSummary)}
  <div class="bg-card grid gap-1 rounded-xl border p-4 shadow-xs">
    <p class="text-muted-foreground m-0 text-xs font-medium tracking-wide uppercase">{heading}</p>
    <p class="m-0 font-medium">{revision.title}</p>
    <p class="text-muted-foreground m-0 text-sm">
      {format.format(revision.created * 1000)} by {revision.author ?? 'unknown'}
    </p>
    <p class="m-0 flex flex-wrap gap-1.5">
      <Badge variant="secondary">{revision.stateLabel}</Badge>
      {#if revision.isCurrent}<Badge variant="outline">Current version</Badge>{/if}
    </p>
  </div>
{/snippet}

<PageHeader
  title="Compare versions"
  documentTitle={`Compare versions of ${node.title}`}
  breadcrumbs={[
    { label: 'Content', href: '/admin/content' },
    { label: node.title, href: node.url },
    { label: 'History', href: `/node/${node.id}/history` },
  ]}
/>

<div class="mb-6 grid gap-3 sm:grid-cols-2">
  {@render version('Older', from)}
  {@render version('Newer', to)}
</div>

<div class="mb-4 flex flex-wrap items-center justify-between gap-3">
  <p class="text-muted-foreground m-0 flex flex-wrap items-center gap-x-4 gap-y-1 text-sm" aria-hidden="true">
    <span class="inline-flex items-center gap-1.5">
      <span class="bg-success/10 border-success inline-flex size-5 items-center justify-center rounded border-l-4 font-mono font-bold text-foreground">+</span>
      Added
    </span>
    <span class="inline-flex items-center gap-1.5">
      <span class="bg-destructive/10 border-destructive inline-flex size-5 items-center justify-center rounded border-l-4 font-mono font-bold text-foreground">−</span>
      Removed, struck through
    </span>
  </p>
  <div class="flex items-center gap-3">
    <Switch id="{id}-all" bind:checked={all} />
    <Label for="{id}-all" class="font-normal">Show what did not change too</Label>
  </div>
</div>

{#if !changed.length}
  <EmptyState
    title="Nothing changed"
    description="These two versions have the same title, path and content."
    class="mb-6"
  />
{/if}

<div class="grid gap-4">
  {#each shown as diff (diff.name)}
    <Card.Root size="sm">
      <Card.Header class="flex flex-wrap items-center gap-2">
        <h2 data-slot="card-title" class="m-0 text-base font-semibold">{diff.label}</h2>
        <Badge variant={diff.changed ? 'default' : 'outline'}>{diff.changed ? 'Changed' : 'Not changed'}</Badge>
      </Card.Header>
      <Card.Content>
        {#if diff.lines.length === 0}
          <p class="text-muted-foreground m-0">Empty in both versions.</p>
        {:else}
          <ul class="m-0 grid list-none gap-px p-0 overflow-hidden rounded-md border font-mono text-[0.8125rem] leading-relaxed">
            {#each diff.lines as line, index (index)}
              <li class={cn('flex gap-3 border-l-4 border-transparent px-2 py-0.5', tones[line.kind])}>
                <span class="w-3 shrink-0 font-bold select-none" aria-hidden="true">{marks[line.kind]}</span>
                {#if line.kind === 'added'}
                  <ins class="min-w-0 flex-1 whitespace-pre-wrap no-underline"
                    ><span class="sr-only">{words.added}</span>{line.text}</ins
                  >
                {:else if line.kind === 'removed'}
                  <del class="decoration-destructive min-w-0 flex-1 whitespace-pre-wrap line-through"
                    ><span class="sr-only">{words.removed}</span>{line.text}</del
                  >
                {:else}
                  <span class="text-muted-foreground min-w-0 flex-1 whitespace-pre-wrap">{line.text}</span>
                {/if}
              </li>
            {/each}
          </ul>
        {/if}
      </Card.Content>
    </Card.Root>
  {/each}
</div>
