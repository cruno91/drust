<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link, router } from '@inertiajs/svelte';
  import TypeForm from '../lib/TypeForm.svelte';
  import type { ContentType, Errors, ImageStyle, Vocabulary, Workflow } from '../lib/types';

  interface Props {
    types: ContentType[];
    fieldTypes: { id: string; label: string }[];
    vocabularies: Vocabulary[];
    imageStyles: ImageStyle[];
    workflows: Workflow[];
    errors: Errors;
  }
  let { types, fieldTypes, vocabularies, imageStyles, workflows, errors }: Props = $props();
</script>

<Title text="Content types" />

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
    contentTypes={types}
    {imageStyles}
    {workflows}
    {errors}
    onsave={(type) => router.post('/admin/types', type as any)}
  />
{/key}
