<script lang="ts">
  import { router } from '@inertiajs/svelte';
  import { untrack } from 'svelte';
  import TypeForm from '../lib/TypeForm.svelte';
  import type { ContentType, Errors, Vocabulary } from '../lib/types';

  interface Props {
    type: ContentType;
    fieldTypes: { id: string; label: string }[];
    vocabularies: Vocabulary[];
    errors: Errors;
  }
  let { type, fieldTypes, vocabularies, errors }: Props = $props();

  // Kept as it was when the form opened, so that the server can tell whether
  // someone else has changed it since.
  const original = untrack(() => $state.snapshot(type));

  function save(changed: ContentType) {
    router.post(`/admin/types/${original.id}`, { original, changed } as any);
  }
</script>

<svelte:head><title>Edit {type.label} | Rustpal</title></svelte:head>

<h1>Edit {type.label.toLowerCase()}</h1>
<TypeForm type={original} {fieldTypes} {vocabularies} {errors} onsave={save} />
