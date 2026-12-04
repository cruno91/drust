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
  }
  let { item, usedBy, uses, inBlocks, canEdit, canDelete }: Props = $props();
  const form = useForm(untrack(() => ({ name: item.name, alt: item.alt ?? '' })));
  const places = $derived(uses === 1 ? '1 place' : `${uses} places`);

  function save(event: SubmitEvent) {
    event.preventDefault();
    form.post(`/admin/media/${item.id}`);
  }

  function remove() {
    const warning = uses ? ` It is used in ${places} and will disappear from there.` : '';
    if (confirm(`Delete “${item.name}”?${warning}`)) {
      router.post(`/admin/media/${item.id}/delete`);
    }
  }
</script>

<Title text={`${item.name}`} />

<p><Link href="/admin/media">Media</Link></p>
<h1>{item.name}</h1>
{#if item.thumbnail}
  <img class="preview" src={item.thumbnail} alt={item.alt} />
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
{#if canDelete}<button class="danger" onclick={remove}>Delete</button>{/if}
