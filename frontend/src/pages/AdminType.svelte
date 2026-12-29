<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { page, router } from '@inertiajs/svelte';
  import { untrack } from 'svelte';
  import TypeForm from '../lib/TypeForm.svelte';
  import type { ContentType, Errors, ImageStyle, Vocabulary, Workflow } from '../lib/types';

  interface Props {
    type: ContentType;
    fieldTypes: { id: string; label: string }[];
    vocabularies: Vocabulary[];
    types: ContentType[];
    imageStyles: ImageStyle[];
    workflows: Workflow[];
    errors: Errors;
  }
  let { type, fieldTypes, vocabularies, types, imageStyles, workflows, errors }: Props = $props();

  // Kept as it was when the form opened, so that the server can tell whether
  // someone else has changed it since.
  const original = untrack(() => $state.snapshot(type));

  function save(changed: ContentType) {
    router.post(`/admin/types/${original.id}`, { original, changed } as any);
  }

  function remove() {
    if (
      confirm(
        `Delete the content type “${original.label}”? What people may do with it is removed from their roles.`
      )
    ) {
      router.post(`/admin/types/${original.id}/delete`);
    }
  }
</script>

<Title text={`Edit ${type.label}`} />

<h1>Edit {type.label.toLowerCase()}</h1>
{#if type.path_pattern}
  <div class="card">
    <h2>Paths of existing content</h2>
    <p class="muted">
      Gives content of this type the paths that the pattern makes. Old paths redirect to the new
      ones. Save the pattern first.
    </p>
    {#if errors.form}<p class="error" role="alert">{errors.form}</p>{/if}
    {#if page.url.includes('queued=1')}
      <p role="status">The paths are being updated. This can take a few minutes.</p>
    {/if}
    <div class="row">
      <button
        type="button"
        class="secondary"
        onclick={() => router.post(`/admin/types/${original.id}/paths`, { only_missing: true })}
      >
        Add paths to content that has none
      </button>
      <button
        type="button"
        class="secondary"
        onclick={() =>
          confirm('Change the path of all content of this type?') &&
          router.post(`/admin/types/${original.id}/paths`, { only_missing: false })}
      >
        Update all paths
      </button>
    </div>
  </div>
{/if}
<TypeForm
  type={original}
  {fieldTypes}
  {vocabularies}
  contentTypes={types}
  {imageStyles}
  {workflows}
  {errors}
  onsave={save}
/>

<h2>Delete this content type</h2>
<p class="muted">
  A content type can only be deleted when it has no content, and no field or view uses it.
</p>
{#if errors.delete}<p class="error" role="alert">{errors.delete}</p>{/if}
<button class="danger" onclick={remove}>Delete content type</button>
