<script lang="ts">
  import { router, useForm } from '@inertiajs/svelte';
  import Crop from '@lucide/svelte/icons/crop';
  import Plus from '@lucide/svelte/icons/plus';
  import Trash2 from '@lucide/svelte/icons/trash-2';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Checkbox } from '$lib/components/ui/checkbox';
  import { Input } from '$lib/components/ui/input';
  import { Label } from '$lib/components/ui/label';
  import { ConfirmDialog, EmptyState, Field, FormActions, Notice, PageHeader } from '$lib/ui';
  import type { Errors, ImageStyle } from '../lib/types';

  interface Entry {
    style: ImageStyle;
    /** Labels of the content types that show images in this style. */
    usedBy: string[];
  }
  let { styles, errors }: { styles: Entry[]; errors: Errors } = $props();
  const uid = $props.id();

  const add = useForm({ id: '', label: '', width: 400, height: null as number | null, crop: false });

  function create(event: SubmitEvent) {
    event.preventDefault();
    add
      .transform((data) => ({ ...data, height: data.height || null }))
      .post('/admin/media/styles', { onSuccess: () => add.reset() });
  }

  /** What each style was when the page opened, for finding other people's changes. */
  type Edit = Omit<ImageStyle, 'height'> & { height: number | '' | null };
  const edits: Record<string, Edit> = $state({});

  // Styles that were added after the page opened get their form before it is drawn.
  $effect.pre(() => {
    for (const { style } of styles) {
      edits[style.id] ??= { ...style, height: style.height ?? '' };
    }
  });

  function save(entry: Entry, event: SubmitEvent) {
    event.preventDefault();
    const edit = edits[entry.style.id];
    const changed = { ...$state.snapshot(edit), height: edit.height === '' || edit.height === null ? null : edit.height };
    router.post(`/admin/media/styles/${entry.style.id}`, { original: entry.style, changed } as never, {
      preserveScroll: true,
    });
  }

  function remove(entry: Entry) {
    router.post(`/admin/media/styles/${entry.style.id}/delete`, {}, { preserveScroll: true });
  }

  /** What the style does to an image, in words. */
  function summary(style: { width: number; height: number | null; crop: boolean }) {
    if (!style.height) return `${style.width} px wide, any height`;
    const box = `${style.width} × ${style.height} px`;
    return style.crop ? `${box}, cropped to fill` : `fits inside ${box}`;
  }

  const heightHelp = 'Leave it empty to keep the image’s proportions, so only the width is fixed.';
  const cropHelp =
    'Cuts the image to exactly this shape, keeping its focal point in view, instead of fitting all of it inside. It needs a height.';
</script>

<PageHeader
  title="Image styles"
  description="A style makes every image the same size or shape. Choose one on a media field of a content type. Images are never made larger than the original."
  breadcrumbs={[{ label: 'Media', href: '/admin/media' }]}
/>

{#if errors.form}<Notice variant="error">{errors.form}</Notice>{/if}

<div class="grid gap-6">
  {#if styles.length}
    <ul class="m-0 grid list-none gap-6 p-0 xl:grid-cols-2">
      {#each styles as entry (entry.style.id)}
        {const id = $derived(entry.style.id)}
        {const edit = $derived(edits[id])}
        {#if edit}
          <li class="min-w-0">
            <Card.Root class="h-full">
              <Card.Header>
                <h2 data-slot="card-title" class="m-0 flex items-center gap-2 text-lg font-semibold">
                  <Crop class="text-muted-foreground size-5 shrink-0" aria-hidden="true" />{entry.style.label}
                </h2>
                <Card.Description class="flex flex-wrap items-center gap-2">
                  <Badge variant="secondary">{summary(entry.style)}</Badge>
                  <code class="text-xs">{id}</code>
                </Card.Description>
              </Card.Header>
              <Card.Content class="grid flex-1">
                <form class="grid gap-5" onsubmit={(event) => save(entry, event)}>
                  {#if errors[`${id}.form`]}<Notice variant="error" class="my-0">{errors[`${id}.form`]}</Notice>{/if}
                  <Field label="Name" error={errors[`${id}.label`]} required>
                    {#snippet children(props)}
                      <Input {...props} type="text" autocomplete="off" bind:value={edit.label} />
                    {/snippet}
                  </Field>
                  <div class="grid items-start gap-4 sm:grid-cols-2">
                    <Field label="Width in pixels" error={errors[`${id}.width`]} required>
                      {#snippet children(props)}
                        <Input {...props} type="number" min="16" max="4000" inputmode="numeric" bind:value={edit.width} />
                      {/snippet}
                    </Field>
                    <Field label="Height in pixels" description={heightHelp} error={errors[`${id}.height`]}>
                      {#snippet children(props)}
                        <Input {...props} type="number" min="16" max="4000" inputmode="numeric" bind:value={edit.height} />
                      {/snippet}
                    </Field>
                  </div>
                  <div class="flex items-start gap-3">
                    <Checkbox
                      id="{uid}-{id}-crop"
                      class="mt-0.5"
                      aria-describedby="{uid}-{id}-crop-help"
                      bind:checked={edit.crop}
                    />
                    <div class="grid gap-1">
                      <Label for="{uid}-{id}-crop" class="leading-snug">Crop to this shape, around the focal point</Label>
                      <p id="{uid}-{id}-crop-help" class="text-muted-foreground m-0 text-sm">{cropHelp}</p>
                    </div>
                  </div>
                  <p class="text-muted-foreground m-0 text-sm">
                    {#if entry.usedBy.length}
                      Used by {entry.usedBy.join(', ')}.
                    {:else}
                      No media field uses it yet.
                    {/if}
                  </p>
                  <FormActions class="mt-auto">
                    <Button type="submit">Save<span class="sr-only"> {entry.style.label}</span></Button>
                    <ConfirmDialog
                      title={`Delete the style “${entry.style.label}”?`}
                      description="Images in this style are removed. The originals stay in the library."
                      confirmLabel="Delete style"
                      destructive
                      onconfirm={() => remove(entry)}
                    >
                      {#snippet trigger(props)}
                        <Button {...props} variant="destructive">
                          <Trash2 aria-hidden="true" />Delete<span class="sr-only"> {entry.style.label}</span>
                        </Button>
                      {/snippet}
                    </ConfirmDialog>
                  </FormActions>
                </form>
              </Card.Content>
            </Card.Root>
          </li>
        {/if}
      {/each}
    </ul>
  {:else}
    <EmptyState
      title="There are no image styles yet"
      description="Add one below, then choose it on a media field of a content type."
      icon={Crop}
    />
  {/if}

  <Card.Root>
    <Card.Header>
      <h2 data-slot="card-title" class="m-0 flex items-center gap-2 text-lg font-semibold">
        <Plus class="text-muted-foreground size-5 shrink-0" aria-hidden="true" />Add a style
      </h2>
      <Card.Description>{summary({ width: add.width, height: add.height, crop: add.crop })}</Card.Description>
    </Card.Header>
    <Card.Content>
      <form class="grid max-w-3xl gap-5" onsubmit={create}>
        <div class="grid items-start gap-4 sm:grid-cols-2">
          <Field label="Name" error={errors.label} required>
            {#snippet children(props)}
              <Input {...props} type="text" autocomplete="off" bind:value={add.label} />
            {/snippet}
          </Field>
          <Field
            label="ID"
            description="Lowercase letters, digits and underscores. It cannot be changed later."
            error={errors.id}
            required
          >
            {#snippet children(props)}
              <Input {...props} type="text" autocomplete="off" placeholder="banner" bind:value={add.id} />
            {/snippet}
          </Field>
          <Field label="Width in pixels" error={errors.width} required>
            {#snippet children(props)}
              <Input {...props} type="number" min="16" max="4000" inputmode="numeric" bind:value={add.width} />
            {/snippet}
          </Field>
          <Field label="Height in pixels" description={heightHelp} error={errors.height}>
            {#snippet children(props)}
              <Input {...props} type="number" min="16" max="4000" inputmode="numeric" bind:value={add.height} />
            {/snippet}
          </Field>
        </div>
        <div class="flex items-start gap-3">
          <Checkbox id="{uid}-add-crop" class="mt-0.5" aria-describedby="{uid}-add-crop-help" bind:checked={add.crop} />
          <div class="grid gap-1">
            <Label for="{uid}-add-crop" class="leading-snug">Crop to this shape, around the focal point</Label>
            <p id="{uid}-add-crop-help" class="text-muted-foreground m-0 text-sm">{cropHelp}</p>
          </div>
        </div>
        <FormActions>
          <Button type="submit" disabled={add.processing}><Plus aria-hidden="true" />Add style</Button>
        </FormActions>
      </form>
    </Card.Content>
  </Card.Root>
</div>
