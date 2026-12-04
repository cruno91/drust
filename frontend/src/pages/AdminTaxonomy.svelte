<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link, useForm } from '@inertiajs/svelte';
  import Field from '../lib/Field.svelte';
  import type { Vocabulary } from '../lib/types';

  let { vocabularies, canCreate }: { vocabularies: Vocabulary[]; canCreate: boolean } = $props();
  const form = useForm({ id: '', label: '' });

  function create(event: SubmitEvent) {
    event.preventDefault();
    form.post('/admin/taxonomy', { onSuccess: () => form.reset() });
  }
</script>

<Title text="Taxonomy" />

<h1>Taxonomy</h1>
<ul>
  {#each vocabularies as vocabulary (vocabulary.id)}
    <li><Link href={`/admin/taxonomy/${vocabulary.id}`}>{vocabulary.label}</Link></li>
  {/each}
</ul>

{#if canCreate}
  <h2>Add a vocabulary</h2>
  <form onsubmit={create}>
    <Field label="Name" error={form.errors.label}>
      <input type="text" bind:value={form.label} />
    </Field>
    <Field label="ID" error={form.errors.id}>
      <input type="text" placeholder="topics" bind:value={form.id} />
    </Field>
    <button disabled={form.processing}>Add vocabulary</button>
  </form>
{/if}
