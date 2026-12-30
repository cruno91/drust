<script lang="ts">
  import { Link, router, useForm } from '@inertiajs/svelte';
  import Tags from '@lucide/svelte/icons/tags';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import * as Dialog from '$lib/components/ui/dialog';
  import { Input } from '$lib/components/ui/input';
  import { ConfirmDialog, EmptyState, Field, Notice, PageHeader, TableCard } from '$lib/ui';
  import type { Errors, Vocabulary } from '../lib/types';

  interface Term {
    id: number;
    name: string;
    url: string;
  }
  let {
    vocabulary,
    terms,
    canDelete = false,
    errors,
  }: { vocabulary: Vocabulary; terms: Term[]; canDelete?: boolean; errors: Errors } = $props();
  const form = useForm({ name: '' });

  /** Which form the server's error about a name is for. */
  let named = $state<'add' | 'rename'>('add');

  function add(event: SubmitEvent) {
    event.preventDefault();
    named = 'add';
    form.post(`/admin/taxonomy/${vocabulary.id}`, { onSuccess: () => form.reset() });
  }

  // Renaming happens in a dialog, which stays open if the new name is refused.
  let renaming = $state<Term | null>(null);
  let newName = $state('');
  let renameOpen = $state(false);
  let sending = $state(false);

  function startRename(term: Term) {
    renaming = term;
    newName = term.name;
    renameOpen = true;
  }

  function rename(event: SubmitEvent) {
    event.preventDefault();
    if (!renaming) return;
    named = 'rename';
    sending = true;
    router.post(
      `/admin/terms/${renaming.id}`,
      { name: newName },
      {
        preserveState: true,
        onSuccess: () => {
          renameOpen = false;
          renaming = null;
        },
        onFinish: () => (sending = false),
      },
    );
  }

  const addError = $derived(named === 'add' ? errors.name : undefined);
</script>

<PageHeader
  title={vocabulary.label}
  description="The terms of this vocabulary, which content can be tagged with."
  breadcrumbs={[{ label: 'Taxonomy', href: '/admin/taxonomy' }]}
/>

<div class="grid gap-6">
  <Card.Root>
    <Card.Content>
      <form onsubmit={add} class="flex max-w-none flex-wrap items-start gap-3" novalidate>
        <Field label="New term" error={addError} class="min-w-0 flex-1 basis-60">
          {#snippet children(props)}
            <Input {...props} type="text" bind:value={form.name} />
          {/snippet}
        </Field>
        <Button type="submit" class="sm:mt-7" disabled={form.processing}>Add term</Button>
      </form>
    </Card.Content>
  </Card.Root>

  {#if terms.length}
    <TableCard caption={`Terms in ${vocabulary.label}`} hideCaption>
      <thead>
        <tr><th scope="col">Term</th><th scope="col"><span class="sr-only">Actions</span></th></tr>
      </thead>
      <tbody>
        {#each terms as term (term.id)}
          <tr>
            <td class="align-middle whitespace-normal"><Link href={term.url}>{term.name}</Link></td>
            <td class="text-right align-middle">
              <span class="inline-flex flex-wrap justify-end gap-1">
                <Button variant="ghost" size="sm" onclick={() => startRename(term)}>
                  Rename<span class="sr-only"> {term.name}</span>
                </Button>
                <ConfirmDialog
                  title={`Delete “${term.name}”?`}
                  description="It will disappear from all content."
                  confirmLabel="Delete"
                  destructive
                  onconfirm={() => router.post(`/admin/terms/${term.id}/delete`)}
                >
                  {#snippet trigger(props)}
                    <Button {...props} variant="ghost" size="sm" class="text-destructive">
                      Delete<span class="sr-only"> {term.name}</span>
                    </Button>
                  {/snippet}
                </ConfirmDialog>
              </span>
            </td>
          </tr>
        {/each}
      </tbody>
    </TableCard>
  {:else}
    <EmptyState icon={Tags} title="No terms yet" description="Add the first one above." />
  {/if}

  {#if canDelete}
    <Card.Root class="ring-destructive/30">
      <Card.Header>
        <h2 class="m-0 text-lg font-semibold">Delete this vocabulary</h2>
        <Card.Description>A vocabulary can only be deleted when it has no terms and no field uses it.</Card.Description>
      </Card.Header>
      <Card.Content class="grid gap-3">
        {#if errors.form}<Notice variant="error" class="my-0">{errors.form}</Notice>{/if}
        <div>
          <ConfirmDialog
            triggerLabel="Delete vocabulary"
            title={`Delete the vocabulary “${vocabulary.label}”?`}
            description="Who may manage its terms is removed too."
            confirmLabel="Delete"
            destructive
            onconfirm={() => router.post(`/admin/taxonomy/${vocabulary.id}/delete`)}
          />
        </div>
      </Card.Content>
    </Card.Root>
  {/if}
</div>

<Dialog.Root bind:open={renameOpen}>
  <Dialog.Content>
    <Dialog.Header>
      <Dialog.Title>Rename “{renaming?.name}”</Dialog.Title>
      <Dialog.Description>The new name shows wherever the term is used.</Dialog.Description>
    </Dialog.Header>
    <form id="rename-term" onsubmit={rename} class="grid max-w-none gap-4" novalidate>
      <Field label="New name" error={named === 'rename' ? errors.name : undefined}>
        {#snippet children(props)}
          <Input {...props} type="text" bind:value={newName} />
        {/snippet}
      </Field>
    </form>
    <Dialog.Footer>
      <Button variant="outline" onclick={() => (renameOpen = false)}>Cancel</Button>
      <Button type="submit" form="rename-term" disabled={sending}>Rename</Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>
