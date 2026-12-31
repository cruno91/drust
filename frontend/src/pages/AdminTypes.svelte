<script lang="ts">
  import { Link, router } from '@inertiajs/svelte';
  import Plus from '@lucide/svelte/icons/plus';
  import Shapes from '@lucide/svelte/icons/shapes';
  import { tick, untrack } from 'svelte';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import { EmptyState, PageHeader, TableCard } from '$lib/ui';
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

  // The form for a new type opens on demand, and stays open while it has errors.
  let adding = $state(untrack(() => Object.keys(errors).length > 0));
  $effect(() => {
    if (Object.keys(errors).length) adding = true;
  });
  let section = $state<HTMLElement | null>(null);

  async function add() {
    adding = true;
    await tick();
    section?.scrollIntoView({ block: 'start' });
    section?.querySelector<HTMLElement>('input')?.focus({ preventScroll: true });
  }

  const workflowName = (id?: string | null) => workflows.find((workflow) => workflow.id === id)?.label;
</script>

{#snippet addButton()}
  <Button onclick={add} aria-expanded={adding}>
    <Plus aria-hidden="true" />Add content type
  </Button>
{/snippet}

<PageHeader
  title="Content types"
  description="Each kind of content, such as an article or an event, with the fields that editors fill in."
  actions={addButton}
/>

{#if types.length}
  <TableCard caption="Content types" hideCaption stacked>
    <thead>
      <tr>
        <th scope="col">Name</th>
        <th scope="col">Fields</th>
        <th scope="col">Workflow</th>
      </tr>
    </thead>
    <tbody>
      {#each types as type (type.id)}
        {const workflow = $derived(workflowName(type.workflow))}
        <tr>
          <th scope="row" data-label="Name" class="font-normal">
            <Link href={`/admin/types/${type.id}`} class="font-medium">{type.label}</Link>
            <span class="text-muted-foreground block font-mono text-xs">{type.id}</span>
          </th>
          <td data-label="Fields" class="text-muted-foreground">
            {type.fields.map((field) => field.label).join(', ') || 'No fields'}
          </td>
          <td data-label="Workflow">
            {#if workflow}<Badge variant="secondary">{workflow}</Badge>{:else}<span class="text-muted-foreground">None</span>{/if}
          </td>
        </tr>
      {/each}
    </tbody>
  </TableCard>
{:else}
  <EmptyState
    icon={Shapes}
    title="No content types yet"
    description="Add one for each kind of content the site has, such as articles or events."
  />
{/if}

{#if adding}
  <section id="add-type" bind:this={section} aria-labelledby="add-type-heading" class="mt-10 grid gap-4">
    <div class="flex flex-wrap items-center justify-between gap-3">
      <h2 id="add-type-heading" class="m-0 text-xl font-semibold">Add a content type</h2>
      <Button variant="ghost" onclick={() => (adding = false)}>Cancel</Button>
    </div>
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
  </section>
{/if}
