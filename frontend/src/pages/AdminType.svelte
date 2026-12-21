<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { router } from '@inertiajs/svelte';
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
</script>

<Title text={`Edit ${type.label}`} />

<h1>Edit {type.label.toLowerCase()}</h1>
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
