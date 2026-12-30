<script lang="ts">
  import { router } from '@inertiajs/svelte';
  import { untrack } from 'svelte';
  import { PageHeader } from '$lib/ui';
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

<PageHeader
  title={`Edit ${workflow.label.toLowerCase()}`}
  documentTitle={`Edit ${workflow.label}`}
  breadcrumbs={[{ label: 'Workflows', href: '/admin/workflows' }]}
/>
<WorkflowForm workflow={original} {errors} onsave={save} />
