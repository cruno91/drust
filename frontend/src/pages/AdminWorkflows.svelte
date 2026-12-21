<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link, router } from '@inertiajs/svelte';
  import WorkflowForm from '../lib/WorkflowForm.svelte';
  import type { Errors, Workflow } from '../lib/types';

  interface Entry {
    workflow: Workflow;
    /** Labels of the content types that use it. */
    usedBy: string[];
  }
  let { workflows, errors }: { workflows: Entry[]; errors: Errors } = $props();

  function remove(entry: Entry) {
    if (confirm(`Delete the workflow “${entry.workflow.label}”?`)) {
      router.post(`/admin/workflows/${entry.workflow.id}/delete`);
    }
  }
</script>

<Title text="Workflows" />

<h1>Workflows</h1>
<p class="muted">
  A workflow is the states that content goes through, such as draft, review and published, and the
  ways to move between them. Choose one on a content type.
</p>
<ul>
  {#each workflows as entry (entry.workflow.id)}
    {@const id = entry.workflow.id}
    <li>
      <Link href={`/admin/workflows/${id}`}>{entry.workflow.label}</Link>
      <span class="muted">
        {entry.workflow.states.map((state) => state.label).join(', ')}.
        {entry.usedBy.length ? `Used by ${entry.usedBy.join(', ')}.` : 'Not used yet.'}
      </span>
      {#if entry.usedBy.length === 0}
        <button type="button" class="plain" onclick={() => remove(entry)}>Delete</button>
      {/if}
      {#if errors[`${id}.form`]}<span class="error" role="alert">{errors[`${id}.form`]}</span>{/if}
    </li>
  {/each}
</ul>

<h2>Add a workflow</h2>
{#key workflows.length}
  <WorkflowForm {errors} onsave={(workflow) => router.post('/admin/workflows', workflow as any)} />
{/key}
