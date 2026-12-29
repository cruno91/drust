<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { router } from '@inertiajs/svelte';

  interface Check {
    title: string;
    severity: 'fine' | 'warning' | 'problem';
    message: string;
  }
  interface FailedJob {
    id: number;
    label: string;
    details: string[];
    retryable: boolean;
    attempts: number;
    last_error: string | null;
  }
  interface Props {
    checks: Check[];
    failedJobs: FailedJob[];
  }
  let { checks, failedJobs }: Props = $props();
  const words = { fine: 'Fine', warning: 'Warning', problem: 'Problem' };

  function act(job: FailedJob, action: 'retry' | 'delete') {
    router.post(`/admin/reports/jobs/${job.id}/${action}`, {}, { preserveScroll: true });
  }
</script>

<Title text="Status" />

<h1>Status</h1>

<ul class="cards plain">
  {#each checks as check, index (index)}
    <li class="card is-{check.severity}">
      <strong>{check.title}: {words[check.severity]}</strong>
      <p class:error={check.severity === 'problem'}>{check.message}</p>
    </li>
  {/each}
</ul>

{#if failedJobs.length > 0}
  <h2>Failed jobs</h2>
  <ul class="cards plain">
    {#each failedJobs as job (job.id)}
      <li class="card">
        <strong>{job.label}</strong>
        {#each job.details as line (line)}
          <p>{line}</p>
        {/each}
        <p class="muted">Tried {job.attempts} times. {job.last_error ?? ''}</p>
        {#if !job.retryable}
          <p class="muted">
            This cannot be tried again. To send it, repeat what caused it, such as asking for a new
            link.
          </p>
        {/if}
        <div class="row">
          {#if job.retryable}
            <button class="secondary" onclick={() => act(job, 'retry')}>Retry</button>
          {/if}
          <button class="danger" onclick={() => act(job, 'delete')}>Delete</button>
        </div>
      </li>
    {/each}
  </ul>
{/if}

<style>
  .cards {
    display: grid;
    gap: 0.75rem;
    margin: 0 0 1rem;
  }

  .card {
    gap: 0.5rem;
  }

  .card.is-warning {
    border-left: 0.3rem solid var(--accent);
  }

  .card.is-problem {
    border-left: 0.3rem solid var(--danger);
  }

  .card p {
    margin: 0;
  }
</style>
