<script lang="ts">
  import { Link, router, useForm } from '@inertiajs/svelte';
  import ExternalLink from '@lucide/svelte/icons/external-link';
  import FileText from '@lucide/svelte/icons/file-text';
  import Trash2 from '@lucide/svelte/icons/trash-2';
  import { untrack } from 'svelte';
  import { Badge } from '$lib/components/ui/badge';
  import { Button, buttonVariants } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Input } from '$lib/components/ui/input';
  import { ConfirmDialog, Field, FormActions, Notice, PageHeader } from '$lib/ui';
  import type { MediaItem, NodeSummary } from '../lib/types';

  interface Props {
    item: MediaItem;
    usedBy: NodeSummary[];
    /** Includes content that the visitor cannot see. */
    uses: number;
    inBlocks: boolean;
    canEdit: boolean;
    canDelete: boolean;
    /** The image in the thumbnail style, if that style exists. */
    preview: string | null;
    errors: Record<string, string>;
  }
  let { item, usedBy, uses, inBlocks, canEdit, canDelete, preview, errors }: Props = $props();
  const form = useForm(untrack(() => ({ name: item.name, alt: item.alt ?? '' })));
  // Percentages, which the picker, the arrow keys and the fields all change.
  const focal = useForm(
    untrack(() => ({
      x: Math.round((item.focalPoint?.[0] ?? 0.5) * 100),
      y: Math.round((item.focalPoint?.[1] ?? 0.5) * 100),
    })),
  );
  const isImage = $derived(item.alt !== null);
  const places = $derived(uses === 1 ? '1 place' : `${uses} places`);
  const kind = $derived(item.url.split('?')[0].split('.').pop()?.toUpperCase() ?? '');
  const percent = (value: unknown) => Math.min(100, Math.max(0, Math.round(Number(value) || 0)));
  const x = $derived(percent(focal.x));
  const y = $derived(percent(focal.y));

  function size(bytes: number) {
    if (bytes < 1024) return `${bytes} bytes`;
    if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
    return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  }
  const facts = $derived(
    [
      isImage ? `Image, ${kind}` : `Document, ${kind}`,
      item.width && item.height ? `${item.width} × ${item.height} pixels` : null,
      size(item.bytes),
    ].filter(Boolean),
  );

  function save(event: SubmitEvent) {
    event.preventDefault();
    form.post(`/admin/media/${item.id}`);
  }

  function point(event: MouseEvent) {
    // A click from the keyboard has no position: the arrow keys are for that.
    if (event.detail === 0) return;
    const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
    if (!box.width || !box.height) return;
    focal.x = percent(((event.clientX - box.left) / box.width) * 100);
    focal.y = percent(((event.clientY - box.top) / box.height) * 100);
  }

  /** Moves the point with the arrow keys, by 1%, or 10% with Shift. */
  function nudge(event: KeyboardEvent) {
    const step = event.shiftKey ? 10 : 1;
    const moves: Record<string, [number, number]> = {
      ArrowLeft: [-step, 0],
      ArrowRight: [step, 0],
      ArrowUp: [0, -step],
      ArrowDown: [0, step],
    };
    const move = moves[event.key];
    if (!move) return;
    event.preventDefault();
    focal.x = percent(x + move[0]);
    focal.y = percent(y + move[1]);
  }

  function saveFocalPoint(event: SubmitEvent) {
    event.preventDefault();
    focal
      .transform((data) => ({ x: percent(data.x) / 100, y: percent(data.y) / 100 }))
      .post(`/admin/media/${item.id}/focal-point`, { preserveScroll: true });
  }

  function remove() {
    router.post(`/admin/media/${item.id}/delete`);
  }
</script>

<PageHeader
  title={item.name}
  description={facts.join(' · ')}
  breadcrumbs={[{ label: 'Media', href: '/admin/media' }]}
>
  {#snippet actions()}
    <a href={item.url} target="_blank" rel="noopener" data-slot="button" class={buttonVariants({ variant: 'outline' })}>
      <ExternalLink aria-hidden="true" />Open the file<span class="sr-only"> (in a new tab)</span>
    </a>
    {#if canDelete && !uses}
      <ConfirmDialog
        title={`Delete “${item.name}”?`}
        description="The file is removed from the library for good. This cannot be undone."
        confirmLabel="Delete"
        destructive
        onconfirm={remove}
      >
        {#snippet trigger(props)}
          <Button {...props} variant="destructive"><Trash2 aria-hidden="true" />Delete</Button>
        {/snippet}
      </ConfirmDialog>
    {/if}
  {/snippet}
</PageHeader>

{#if errors.form}<Notice variant="error">{errors.form}</Notice>{/if}

<div class="grid items-start gap-6 lg:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
  <div class="grid gap-6">
    {#if isImage && canEdit}
      <Card.Root>
        <Card.Header>
          <h2 data-slot="card-title" class="m-0 text-lg font-semibold">Focal point</h2>
          <Card.Description>
            The most important part of the image. Crops keep it in view. Click it on the image, or
            move the point with the arrow keys or the fields below.
          </Card.Description>
        </Card.Header>
        <Card.Content>
          <form class="grid gap-5" onsubmit={saveFocalPoint}>
            <button
              type="button"
              data-slot="focal-picker"
              class="focus-visible:ring-ring relative block w-full cursor-crosshair overflow-hidden rounded-lg border p-0 focus-visible:ring-2 focus-visible:ring-offset-2 focus-visible:outline-none"
              aria-label="Focal point picker"
              aria-describedby="focal-help focal-where"
              onclick={point}
              onkeydown={nudge}
            >
              <img src={item.url} alt={item.alt} width={item.width} height={item.height} class="block h-auto w-full" />
              <span
                class="pointer-events-none absolute size-6 -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-white shadow-[0_0_0_2px_rgb(0_0_0/0.75)]"
                style:left="{x}%"
                style:top="{y}%"
                aria-hidden="true"
              >
                <span class="absolute inset-0 m-auto size-1.5 rounded-full bg-white"></span>
              </span>
            </button>
            <p id="focal-help" class="sr-only">Arrow keys move the point by 1%, or by 10% with Shift.</p>
            <p id="focal-where" class="m-0 text-sm" aria-live="polite">
              The focal point is <strong>{x}%</strong> from the left and <strong>{y}%</strong> from the top.
            </p>
            <div class="flex flex-wrap items-start gap-3">
              <Field
                label="Left, in percent"
                error={(focal.errors as Record<string, string>).focal_point ?? errors.focal_point}
                class="w-40"
              >
                {#snippet children(props)}
                  <Input {...props} type="number" min="0" max="100" inputmode="numeric" bind:value={focal.x} />
                {/snippet}
              </Field>
              <Field label="Top, in percent" class="w-40">
                {#snippet children(props)}
                  <Input {...props} type="number" min="0" max="100" inputmode="numeric" bind:value={focal.y} />
                {/snippet}
              </Field>
            </div>
            <FormActions>
              <Button type="submit" disabled={focal.processing}>Save focal point</Button>
            </FormActions>
          </form>
        </Card.Content>
      </Card.Root>
      {#if preview}
        <Card.Root size="sm">
          <Card.Header>
            <h2 data-slot="card-title" class="m-0 text-base font-semibold">Thumbnail</h2>
            <Card.Description>How the thumbnail style crops it, around the saved focal point.</Card.Description>
          </Card.Header>
          <Card.Content>
            <img src={preview} alt="" class="h-auto max-w-full self-start rounded-md border" />
          </Card.Content>
        </Card.Root>
      {/if}
    {:else if isImage}
      <Card.Root class="py-0">
        <img src={item.thumbnail ?? item.url} alt={item.alt} class="block h-auto w-full" />
      </Card.Root>
    {:else}
      <Card.Root>
        <Card.Content class="grid justify-items-center gap-3 py-6 text-center">
          <FileText class="text-muted-foreground size-12" aria-hidden="true" />
          <Badge variant="outline">Document, {kind}</Badge>
          <p class="text-muted-foreground m-0">This file is not shown here. Open it to see what is in it.</p>
        </Card.Content>
      </Card.Root>
    {/if}
  </div>

  <div class="grid gap-6">
    {#if canEdit}
      <Card.Root>
        <Card.Header>
          <h2 data-slot="card-title" class="m-0 text-lg font-semibold">Details</h2>
        </Card.Header>
        <Card.Content>
          <form class="grid gap-5" onsubmit={save}>
            <Field label="Name" error={form.errors.name} required>
              {#snippet children(props)}
                <Input {...props} type="text" autocomplete="off" bind:value={form.name} />
              {/snippet}
            </Field>
            {#if item.alt !== null}
              <Field
                label="Description for people who cannot see it"
                description="Screen readers read it out, and browsers show it when the image cannot load."
                error={form.errors.alt}
              >
                {#snippet children(props)}
                  <Input {...props} type="text" autocomplete="off" bind:value={form.alt} />
                {/snippet}
              </Field>
            {/if}
            <FormActions>
              <Button type="submit" disabled={form.processing}>Save</Button>
            </FormActions>
          </form>
        </Card.Content>
      </Card.Root>
    {/if}

    <Card.Root size="sm">
      <Card.Header>
        <h2 data-slot="card-title" class="m-0 text-base font-semibold">Used in {places}</h2>
      </Card.Header>
      <Card.Content class="grid gap-3">
        {#if usedBy.length || inBlocks}
          <ul class="m-0 grid gap-1.5 pl-5">
            {#each usedBy as node (node.id)}<li><Link href={node.url}>{node.title}</Link></li>{/each}
            {#if inBlocks}<li>Blocks around pages</li>{/if}
          </ul>
        {/if}
        {#if uses > usedBy.length + (inBlocks ? 1 : 0)}
          <p class="text-muted-foreground m-0">Some of the content that uses it is hidden from you.</p>
        {:else if !uses}
          <p class="text-muted-foreground m-0">Nothing uses this file yet.</p>
        {/if}
        {#if canDelete && uses}
          <p class="text-muted-foreground m-0">
            A file that is used cannot be deleted. Remove it from the places above first.
          </p>
        {/if}
      </Card.Content>
    </Card.Root>
  </div>
</div>
