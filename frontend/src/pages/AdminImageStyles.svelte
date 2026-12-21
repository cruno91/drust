<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link, router, useForm } from '@inertiajs/svelte';
  import Field from '../lib/Field.svelte';
  import type { Errors, ImageStyle } from '../lib/types';

  interface Entry {
    style: ImageStyle;
    /** Labels of the content types that show images in this style. */
    usedBy: string[];
  }
  let { styles, errors }: { styles: Entry[]; errors: Errors } = $props();

  const add = useForm({ id: '', label: '', width: 400, height: null as number | null, crop: false });

  function create(event: SubmitEvent) {
    event.preventDefault();
    add
      .transform((data) => ({ ...data, height: data.height || null }))
      .post('/admin/media/styles', { onSuccess: () => add.reset() });
  }

  /** What each style was when the page opened, for finding other people's changes. */
  type Edit = Omit<ImageStyle, 'height'> & { height: number | '' };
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
    const changed = { ...$state.snapshot(edit), height: edit.height === '' ? null : edit.height };
    router.post(`/admin/media/styles/${entry.style.id}`, { original: entry.style, changed } as any);
  }

  function remove(entry: Entry) {
    if (confirm(`Delete the style “${entry.style.label}”?`)) {
      router.post(`/admin/media/styles/${entry.style.id}/delete`);
    }
  }
</script>

<Title text="Image styles" />

<p><Link href="/admin/media">Media</Link></p>
<h1>Image styles</h1>
<p class="muted">
  A style makes every image the same size or shape. Choose one on a media field of a content type.
  Images are never made larger than the original.
</p>

{#each styles as entry (entry.style.id)}
  {@const id = entry.style.id}
  {@const edit = edits[id]}
  {#if edit}
  <form class="card" onsubmit={(event) => save(entry, event)}>
    <h2>{entry.style.label}</h2>
    {#if errors[`${id}.form`]}<p class="error" role="alert">{errors[`${id}.form`]}</p>{/if}
    <Field label="Name" error={errors[`${id}.label`]}>
      <input type="text" bind:value={edit.label} />
    </Field>
    <div class="row">
      <Field label="Width in pixels" error={errors[`${id}.width`]}>
        <input type="number" min="16" max="4000" bind:value={edit.width} />
      </Field>
      <Field label="Height in pixels" error={errors[`${id}.height`]}>
        <input type="number" min="16" max="4000" bind:value={edit.height} />
      </Field>
    </div>
    <label class="check">
      <input type="checkbox" bind:checked={edit.crop} /> Crop to this shape, around the focal point
    </label>
    {#if entry.usedBy.length}
      <p class="muted">Used by {entry.usedBy.join(', ')}.</p>
    {/if}
    <div class="row">
      <button>Save</button>
      <button type="button" class="danger" onclick={() => remove(entry)}>Delete</button>
    </div>
  </form>
  {/if}
{/each}

<h2>Add a style</h2>
<form onsubmit={create}>
  <Field label="Name" error={errors.label}>
    <input type="text" bind:value={add.label} />
  </Field>
  <Field label="ID" error={errors.id}>
    <input type="text" placeholder="banner" bind:value={add.id} />
  </Field>
  <div class="row">
    <Field label="Width in pixels" error={errors.width}>
      <input type="number" min="16" max="4000" bind:value={add.width} />
    </Field>
    <Field label="Height in pixels" error={errors.height}>
      <input type="number" min="16" max="4000" bind:value={add.height} />
    </Field>
  </div>
  <label class="check">
    <input type="checkbox" bind:checked={add.crop} /> Crop to this shape, around the focal point
  </label>
  <button disabled={add.processing}>Add style</button>
</form>
