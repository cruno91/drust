<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link, router, useForm } from '@inertiajs/svelte';
  import Field from '../lib/Field.svelte';
  import type { Errors, Vocabulary } from '../lib/types';

  interface Term {
    id: number;
    name: string;
    url: string;
  }
  let { vocabulary, terms, errors }: { vocabulary: Vocabulary; terms: Term[]; errors: Errors } =
    $props();
  const form = useForm({ name: '' });

  function add(event: SubmitEvent) {
    event.preventDefault();
    form.post(`/admin/taxonomy/${vocabulary.id}`, { onSuccess: () => form.reset() });
  }

  function rename(term: Term) {
    const name = prompt('New name', term.name);
    if (name !== null) router.post(`/admin/terms/${term.id}`, { name });
  }

  function remove(term: Term) {
    if (confirm(`Delete “${term.name}”? It will disappear from all content.`)) {
      router.post(`/admin/terms/${term.id}/delete`);
    }
  }
</script>

<Title text={`${vocabulary.label}`} />

<p><Link href="/admin/taxonomy">Taxonomy</Link></p>
<h1>{vocabulary.label}</h1>
<form onsubmit={add}>
  <Field label="New term" error={errors.name}>
    <input type="text" bind:value={form.name} />
  </Field>
  <button disabled={form.processing}>Add term</button>
</form>
{#if terms.length}
  <div class="scroll">
    <table>
      <thead><tr><th>Term</th><th>Actions</th></tr></thead>
      <tbody>
        {#each terms as term (term.id)}
          <tr>
            <td><Link href={term.url}>{term.name}</Link></td>
            <td class="row">
              <button class="plain" onclick={() => rename(term)}>Rename</button>
              <button class="plain" onclick={() => remove(term)}>Delete</button>
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
{/if}
