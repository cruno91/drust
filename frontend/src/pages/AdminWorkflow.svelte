<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link, router } from '@inertiajs/svelte';
  import { untrack } from 'svelte';
  import WorkflowForm from '../lib/WorkflowForm.svelte';
  import type { Errors, Workflow } from '../lib/types';

  let { workflow, errors }: { workflow: Workflow; errors: Errors } = $props();

  // Kept as it was when the form opened, so that the server can tell whether
  // someone else has changed it since.
  const original = untrack(() => $state.snapshot(workflow));

  function save(changed: Workflow) {
    router.post(`/admin/workflows/${original.id}`, { original, changed } as any);
  }
</script>

<Title text={`Edit ${workflow.label}`} />

<p><Link href="/admin/workflows">Workflows</Link></p>
<h1>Edit {workflow.label.toLowerCase()}</h1>
<WorkflowForm workflow={original} {errors} onsave={save} />
