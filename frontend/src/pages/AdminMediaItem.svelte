<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link, router, useForm } from '@inertiajs/svelte';
  import { untrack } from 'svelte';
  import Field from '../lib/Field.svelte';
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
  // Percentages, for people who cannot point at the image.
  const focal = useForm(
    untrack(() => ({
      x: Math.round((item.focalPoint?.[0] ?? 0.5) * 100),
      y: Math.round((item.focalPoint?.[1] ?? 0.5) * 100),
    })),
  );
  const marker = $derived(`left: ${focal.x}%; top: ${focal.y}%`);
  const places = $derived(uses === 1 ? '1 place' : `${uses} places`);

  function save(event: SubmitEvent) {
    event.preventDefault();
    form.post(`/admin/media/${item.id}`);
  }

  function point(event: MouseEvent) {
    // A click from the keyboard has no position. The percentages are for that.
    if (event.detail === 0) return;
    const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
    if (!box.width || !box.height) return;
    const percent = (value: number) => Math.min(100, Math.max(0, Math.round(value)));
    focal.x = percent(((event.clientX - box.left) / box.width) * 100);
    focal.y = percent(((event.clientY - box.top) / box.height) * 100);
  }

  function saveFocalPoint(event: SubmitEvent) {
    event.preventDefault();
    focal
      .transform((data) => ({ x: data.x / 100, y: data.y / 100 }))
      .post(`/admin/media/${item.id}/focal-point`);
  }

  function remove() {
    if (confirm(`Delete “${item.name}”?`)) {
      router.post(`/admin/media/${item.id}/delete`);
    }
  }
</script>

<Title text={`${item.name}`} />

<p><Link href="/admin/media">Media</Link></p>
<h1>{item.name}</h1>
{#if item.thumbnail && !canEdit}
  <img class="preview" src={item.thumbnail} alt={item.alt} />
{/if}
{#if item.focalPoint && canEdit}
  <h2>Focal point</h2>
  <p class="muted">Click the most important part of the image. Crops keep it in view.</p>
  <button type="button" class="focal" onclick={point} aria-label="Choose the focal point">
    <img src={item.url} alt={item.alt} width={item.width} height={item.height} />
    <span class="marker" style={marker}></span>
  </button>
  <form onsubmit={saveFocalPoint}>
    <div class="row">
      <Field label="Left, in percent" error={(focal.errors as Record<string, string>).focal_point}>
        <input type="number" min="0" max="100" bind:value={focal.x} />
      </Field>
      <Field label="Top, in percent">
        <input type="number" min="0" max="100" bind:value={focal.y} />
      </Field>
    </div>
    <button disabled={focal.processing}>Save focal point</button>
  </form>
  {#if preview}
    <h2>Thumbnail</h2>
    <img src={preview} alt="" />
  {/if}
{/if}
<p><a href={item.url} target="_blank" rel="noopener">Open the file</a></p>
{#if canEdit}
  <form onsubmit={save}>
    <Field label="Name" error={form.errors.name}>
      <input type="text" bind:value={form.name} />
    </Field>
    {#if item.alt !== null}
      <Field label="Description for people who cannot see it" error={form.errors.alt}>
        <input type="text" bind:value={form.alt} />
      </Field>
    {/if}
    <button disabled={form.processing}>Save</button>
  </form>
{/if}

<h2>Used in {places}</h2>
<ul>
  {#each usedBy as node (node.id)}<li><Link href={node.url}>{node.title}</Link></li>{/each}
  {#if inBlocks}<li>Blocks around pages</li>{/if}
</ul>
{#if errors.form}<p class="error" role="alert">{errors.form}</p>{/if}
{#if canDelete && uses}
  <p class="muted">A file that is used cannot be deleted. Remove it from the places above first.</p>
{:else if canDelete}
  <button class="danger" onclick={remove}>Delete</button>
{/if}
