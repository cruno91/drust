<script lang="ts">
  import { Link, router } from '@inertiajs/svelte';
  import TypeForm from '../lib/TypeForm.svelte';
  import type { ContentType, Errors, Vocabulary } from '../lib/types';

  interface Props {
    types: ContentType[];
    fieldTypes: { id: string; label: string }[];
    vocabularies: Vocabulary[];
    errors: Errors;
  }
  let { types, fieldTypes, vocabularies, errors }: Props = $props();
</script>

<svelte:head><title>Content types | Rustpal</title></svelte:head>

<h1>Content types</h1>
<ul>
  {#each types as type (type.id)}
    <li>
      <Link href={`/admin/types/${type.id}`}>{type.label}</Link>
      <span class="muted">{type.fields.map((field) => field.label).join(', ') || 'No fields'}</span>
    </li>
  {/each}
</ul>

<h2>Add a content type</h2>
{#key types.length}
  <TypeForm
    {fieldTypes}
    {vocabularies}
    {errors}
    onsave={(type) => router.post('/admin/types', type as any)}
  />
{/key}
