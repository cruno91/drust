<script lang="ts">
  import { Link, useForm } from '@inertiajs/svelte';
  import FolderTree from '@lucide/svelte/icons/folder-tree';
  import Plus from '@lucide/svelte/icons/plus';
  import { tick, untrack } from 'svelte';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Input } from '$lib/components/ui/input';
  import { EmptyState, Field, FormActions, PageHeader, TableCard } from '$lib/ui';
  import { followsName, machineName } from '../lib/structure';
  import type { Vocabulary } from '../lib/types';

  let { vocabularies, canCreate }: { vocabularies: Vocabulary[]; canCreate: boolean } = $props();
  const form = useForm({ id: '', label: '' });

  // The form opens on demand, and stays open while it has errors.
  let adding = $state(untrack(() => Object.keys(form.errors).length > 0));
  $effect(() => {
    if (Object.keys(form.errors).length) adding = true;
  });
  let section = $state<HTMLElement | null>(null);

  async function add() {
    adding = true;
    await tick();
    section?.scrollIntoView({ block: 'start' });
    section?.querySelector<HTMLElement>('input')?.focus({ preventScroll: true });
  }

  function rename(label: string) {
    if (followsName(form.id, form.label)) form.id = machineName(label);
    form.label = label;
  }

  function create(event: SubmitEvent) {
    event.preventDefault();
    form.post('/admin/taxonomy', {
      onSuccess: () => {
        form.reset();
        adding = false;
      },
    });
  }
</script>

{#snippet addButton()}
  {#if canCreate}
    <Button onclick={add} aria-expanded={adding}><Plus aria-hidden="true" />Add vocabulary</Button>
  {/if}
{/snippet}

<PageHeader
  title="Taxonomy"
  description="Vocabularies are lists of terms, such as topics or places, that content can be tagged with."
  actions={addButton}
/>

{#if vocabularies.length}
  <TableCard caption="Vocabularies" hideCaption stacked>
    <thead>
      <tr><th scope="col">Vocabulary</th><th scope="col">ID</th></tr>
    </thead>
    <tbody>
      {#each vocabularies as vocabulary (vocabulary.id)}
        <tr>
          <th scope="row" data-label="Vocabulary" class="font-normal">
            <Link href={`/admin/taxonomy/${vocabulary.id}`} class="font-medium">{vocabulary.label}</Link>
          </th>
          <td data-label="ID" class="text-muted-foreground font-mono text-xs">{vocabulary.id}</td>
        </tr>
      {/each}
    </tbody>
  </TableCard>
{:else}
  <EmptyState
    icon={FolderTree}
    title="No vocabularies yet"
    description={canCreate ? 'Add one to start tagging content.' : 'Someone who runs the site can add one.'}
  />
{/if}

{#if canCreate && adding}
  <section bind:this={section} aria-labelledby="add-vocabulary-heading" class="mt-10">
    <Card.Root>
      <Card.Header>
        <h2 id="add-vocabulary-heading" class="m-0 text-lg font-semibold">Add a vocabulary</h2>
        <Card.Description>Its terms are added on its own page.</Card.Description>
      </Card.Header>
      <Card.Content>
        <form onsubmit={create} class="grid max-w-none gap-5" novalidate>
          <div class="grid items-start gap-5 sm:grid-cols-2">
            <Field label="Name" error={form.errors.label} required>
              {#snippet children(props)}
                <Input {...props} type="text" bind:value={() => form.label, rename} />
              {/snippet}
            </Field>
            <Field label="ID" description="Made from the name until you change it." error={form.errors.id} required>
              {#snippet children(props)}
                <Input {...props} type="text" class="font-mono" placeholder="topics" bind:value={form.id} />
              {/snippet}
            </Field>
          </div>
          <FormActions>
            <Button type="submit" disabled={form.processing}>Add vocabulary</Button>
            <Button variant="ghost" onclick={() => (adding = false)}>Cancel</Button>
          </FormActions>
        </form>
      </Card.Content>
    </Card.Root>
  </section>
{/if}
