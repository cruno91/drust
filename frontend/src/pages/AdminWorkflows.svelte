<script lang="ts">
  import { Link, router } from '@inertiajs/svelte';
  import GitBranch from '@lucide/svelte/icons/git-branch';
  import Plus from '@lucide/svelte/icons/plus';
  import { tick, untrack } from 'svelte';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import { ConfirmDialog, EmptyState, Notice, PageHeader, TableCard } from '$lib/ui';
  import WorkflowForm from '../lib/WorkflowForm.svelte';
  import type { Errors, Workflow } from '../lib/types';

  interface Entry {
    workflow: Workflow;
    /** Labels of the content types that use it. */
    usedBy: string[];
  }
  let { workflows, errors }: { workflows: Entry[]; errors: Errors } = $props();

  /** Errors about one workflow in the list, such as why it could not be deleted. */
  const listErrors = $derived(
    workflows.flatMap(({ workflow }) => (errors[`${workflow.id}.form`] ? [errors[`${workflow.id}.form`]] : [])),
  );
  const formErrors = $derived(Object.keys(errors).filter((key) => !key.endsWith('.form')));

  // The form for a new workflow opens on demand, and stays open while it has errors.
  let adding = $state(untrack(() => formErrors.length > 0));
  $effect(() => {
    if (formErrors.length) adding = true;
  });
  let section = $state<HTMLElement | null>(null);

  async function add() {
    adding = true;
    await tick();
    section?.scrollIntoView({ block: 'start' });
    section?.querySelector<HTMLElement>('input')?.focus({ preventScroll: true });
  }
</script>

{#snippet addButton()}
  <Button onclick={add} aria-expanded={adding}><Plus aria-hidden="true" />Add workflow</Button>
{/snippet}

<PageHeader
  title="Workflows"
  description="A workflow is the states that content goes through, such as draft, review and published, and the ways to move between them. Choose one on a content type."
  actions={addButton}
/>

{#each listErrors as message, index (index)}<Notice variant="error">{message}</Notice>{/each}

{#if workflows.length}
  <TableCard caption="Workflows" hideCaption stacked>
    <thead>
      <tr>
        <th scope="col">Name</th>
        <th scope="col">States</th>
        <th scope="col">Used by</th>
        <th scope="col"><span class="sr-only">Actions</span></th>
      </tr>
    </thead>
    <tbody>
      {#each workflows as entry (entry.workflow.id)}
        {const id = $derived(entry.workflow.id)}
        <tr>
          <th scope="row" data-label="Name" class="font-normal">
            <Link href={`/admin/workflows/${id}`} class="font-medium">{entry.workflow.label}</Link>
            <span class="text-muted-foreground block font-mono text-xs">{id}</span>
          </th>
          <td data-label="States">
            <span class="flex flex-wrap gap-1.5">
              {#each entry.workflow.states as state (state.id)}
                <Badge variant={state.published ? 'default' : 'outline'}>{state.label}</Badge>
              {/each}
            </span>
          </td>
          <td data-label="Used by" class="text-muted-foreground">
            {entry.usedBy.length ? entry.usedBy.join(', ') : 'Not used yet'}
          </td>
          <td class={['text-right', entry.usedBy.length > 0 && 'none']} data-label="Actions">
            {#if entry.usedBy.length === 0}
              <ConfirmDialog
                title={`Delete the workflow “${entry.workflow.label}”?`}
                confirmLabel="Delete"
                destructive
                onconfirm={() => router.post(`/admin/workflows/${id}/delete`)}
              >
                {#snippet trigger(props)}
                  <Button {...props} variant="ghost" size="sm" class="text-destructive">
                    Delete<span class="sr-only"> {entry.workflow.label}</span>
                  </Button>
                {/snippet}
              </ConfirmDialog>
            {/if}
          </td>
        </tr>
      {/each}
    </tbody>
  </TableCard>
  <p class="text-muted-foreground mt-3 text-sm">States in a filled badge are published. A workflow in use cannot be deleted.</p>
{:else}
  <EmptyState
    icon={GitBranch}
    title="No workflows yet"
    description="Without one, content is either a draft or published."
  />
{/if}

{#if adding}
  <section bind:this={section} aria-labelledby="add-workflow-heading" class="mt-10 grid gap-4">
    <div class="flex flex-wrap items-center justify-between gap-3">
      <h2 id="add-workflow-heading" class="m-0 text-xl font-semibold">Add a workflow</h2>
      <Button variant="ghost" onclick={() => (adding = false)}>Cancel</Button>
    </div>
    {#key workflows.length}
      <WorkflowForm {errors} onsave={(workflow) => router.post('/admin/workflows', workflow as any)} />
    {/key}
  </section>
{/if}
