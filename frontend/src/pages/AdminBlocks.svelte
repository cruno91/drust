<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { router } from '@inertiajs/svelte';
  import { untrack } from 'svelte';
  import type { BlockOptions, Option, PlacedBlock } from '../lib/blocks';
  import Field from '../lib/Field.svelte';
  import { moveUp } from '../lib/menus';
  import RichText from '../lib/RichText.svelte';
  import type { Errors, MediaItem } from '../lib/types';

  interface Props {
    placed: PlacedBlock[];
    options: BlockOptions;
    media: MediaItem[];
    errors: Errors;
  }
  let { placed, options, media, errors }: Props = $props();

  // Kept as it was when the form opened, so that the server can tell whether
  // someone else has changed it since.
  let original = untrack(() => $state.snapshot(placed));
  let blocks = $state(structuredClone(original));
  let newType = $state('text');

  const name = (from: Option[], id: string) => from.find((option) => option.id === id)?.name ?? id;

  function add() {
    const settings = { menu: { menu: null }, view: { view: null, limit: 5 }, text: { text: '' } };
    blocks.push({
      title: '',
      region: 'sidebar',
      block_type: newType,
      settings: settings[newType as keyof typeof settings] ?? {},
      show: { paths: [], content_types: [], roles: [] },
    });
  }

  function toggle(list: string[], id: string, on: boolean) {
    if (on) list.push(id);
    else list.splice(list.indexOf(id), 1);
  }

  const toPaths = (text: string) =>
    text
      .split('\n')
      .map((path) => path.trim())
      .filter(Boolean);

  function save(event: SubmitEvent) {
    event.preventDefault();
    router.post('/admin/blocks', { original, changed: $state.snapshot(blocks) } as any, {
      onSuccess: () => {
        original = $state.snapshot(placed);
        blocks = structuredClone(original);
      },
    });
  }
</script>

<Title text="Blocks" />

{#snippet choices(label: string, from: Option[], chosen: string[])}
  <fieldset class="field">
    <legend>{label}</legend>
    {#each from as option (option.id)}
      <label class="check">
        <input
          type="checkbox"
          checked={chosen.includes(option.id)}
          onchange={(event) => toggle(chosen, option.id, event.currentTarget.checked)}
        />
        {option.name}
      </label>
    {/each}
  </fieldset>
{/snippet}

<h1>Blocks</h1>
<p class="muted">Blocks appear around public pages, in this order within each region.</p>
<form onsubmit={save}>
  {#if errors.form}<p class="error" role="alert">{errors.form}</p>{/if}
  {#each blocks as block, index (block)}
    <fieldset class="card">
      <legend>{block.title || name(options.blockTypes, block.block_type)}</legend>
      <Field label="Title (optional)"><input type="text" bind:value={block.title} /></Field>
      <Field label="Region">
        <select bind:value={block.region}>
          <option value="header">Header</option>
          <option value="sidebar">Sidebar</option>
          <option value="footer">Footer</option>
        </select>
      </Field>
      {#if block.block_type === 'menu'}
        <Field label="Menu">
          <select bind:value={block.settings.menu}>
            {#each options.menus as menu (menu.id)}<option value={menu.id}>{menu.name}</option>{/each}
          </select>
        </Field>
      {:else if block.block_type === 'view'}
        <Field label="View">
          <select bind:value={block.settings.view}>
            {#each options.views as view (view.id)}<option value={view.id}>{view.name}</option>{/each}
          </select>
        </Field>
        <Field label="Number of results">
          <input type="number" min="1" max="20" bind:value={block.settings.limit} />
        </Field>
      {:else if block.block_type === 'text'}
        <RichText label="Text" {media} bind:value={block.settings.text} />
      {/if}
      {#if errors[`blocks.${index}.settings`]}
        <p class="error" role="alert">{errors[`blocks.${index}.settings`]}</p>
      {/if}
      <details open={!!errors[`blocks.${index}.paths`]}>
        <summary>Where it appears</summary>
        <p class="muted">Leave these empty to show it everywhere.</p>
        <Field label="Paths, one per line" error={errors[`blocks.${index}.paths`]}>
          <textarea
            rows="3"
            placeholder="/news/*"
            value={block.show.paths.join('\n')}
            onchange={(event) => (block.show.paths = toPaths(event.currentTarget.value))}
          ></textarea>
        </Field>
        {@render choices('Content types', options.contentTypes, block.show.content_types)}
        {@render choices('Roles', options.roles, block.show.roles)}
      </details>
      <div class="row">
        {#if index > 0}
          <button type="button" class="plain" onclick={() => moveUp(blocks, index)}>Move up</button>
        {/if}
        <button type="button" class="plain" onclick={() => blocks.splice(index, 1)}>Remove</button>
      </div>
    </fieldset>
  {/each}
  <div class="row">
    <select aria-label="Type of block" bind:value={newType} style="width: auto">
      {#each options.blockTypes as type (type.id)}<option value={type.id}>{type.name}</option>{/each}
    </select>
    <button type="button" class="secondary" onclick={add}>Add block</button>
    <span class="spacer"></span>
    <button>Save</button>
  </div>
</form>
