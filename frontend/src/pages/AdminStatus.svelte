<script lang="ts">
  import { router } from '@inertiajs/svelte';
  import CircleAlert from '@lucide/svelte/icons/circle-exclamation-point';
  import CircleCheck from '@lucide/svelte/icons/circle-check';
  import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
  import TriangleAlert from '@lucide/svelte/icons/triangle-exclamation-point';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { ConfirmDialog, Notice, PageHeader } from '$lib/ui';
  import { cn } from '$lib/utils';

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

  const levels = {
    fine: {
      word: 'Fine',
      icon: CircleCheck,
      tone: 'text-success',
      border: 'border-l-success',
      badge: 'bg-success text-success-foreground',
    },
    warning: {
      word: 'Warning',
      icon: TriangleAlert,
      tone: 'text-warning',
      border: 'border-l-warning',
      badge: 'bg-warning text-warning-foreground',
    },
    problem: {
      word: 'Problem',
      icon: CircleAlert,
      tone: 'text-destructive',
      border: 'border-l-destructive',
      badge: 'bg-destructive text-destructive-foreground',
    },
  };

  // The worst first, so that what needs doing is at the top.
  const order = { problem: 0, warning: 1, fine: 2 };
  const sorted = $derived([...checks].sort((a, b) => order[a.severity] - order[b.severity]));
  const problems = $derived(checks.filter((check) => check.severity === 'problem').length);
  const warnings = $derived(checks.filter((check) => check.severity === 'warning').length);
  const count = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;
  const summary = $derived(
    [problems && count(problems, 'problem', 'problems'), warnings && count(warnings, 'warning', 'warnings')]
      .filter(Boolean)
      .join(' and '),
  );

  function act(job: FailedJob, action: 'retry' | 'delete') {
    router.post(`/admin/reports/jobs/${job.id}/${action}`, {}, { preserveScroll: true });
  }
</script>

<PageHeader title="Status" description="Whether the site is set up well, and the jobs that failed." />

{#if problems}
  <Notice variant="error" title="{summary}.">
    <p>The checks below say what is wrong and how to put it right.</p>
  </Notice>
{:else if warnings}
  <Notice variant="warning" title="No problems, {count(warnings, 'warning', 'warnings')}.">
    <p>The site works, but look at what the checks below say.</p>
  </Notice>
{:else}
  <Notice variant="success" title="Everything is fine.">
    <p>All {checks.length} checks passed.</p>
  </Notice>
{/if}

<section aria-labelledby="checks">
  <h2 id="checks" class="sr-only">Checks</h2>
  <Card.Root class="gap-0 py-0">
    <ul class="plain m-0 list-none divide-y p-0">
      {#each sorted as check, index (index)}
        {const level = $derived(levels[check.severity])}
        <li class={cn('grid grid-cols-[auto_1fr] items-start gap-x-3 border-l-4 px-4 py-3', level.border)}>
          <level.icon class={cn('mt-0.5 size-5', level.tone)} aria-hidden="true" />
          <div class="grid gap-0.5">
            <h3 class="m-0 flex flex-wrap items-center gap-x-2 gap-y-1 text-sm font-semibold">
              {check.title}
              <Badge class={level.badge}>{level.word}</Badge>
            </h3>
            <p class="text-muted-foreground m-0 text-sm">{check.message}</p>
          </div>
        </li>
      {/each}
    </ul>
  </Card.Root>
</section>

{#if failedJobs.length > 0}
  <section aria-labelledby="failed" class="mt-10 grid gap-3">
    <h2 id="failed" class="m-0 text-lg font-semibold">Failed jobs</h2>
    <p class="text-muted-foreground m-0 text-sm">
      Work that the site does in the background, such as sending email, that kept failing.
    </p>
    <ul class="plain m-0 grid list-none gap-3 p-0">
      {#each failedJobs as job (job.id)}
        <li>
          <Card.Root size="sm">
            <Card.Header>
              <Card.Title><h3 class="m-0 text-sm font-semibold">{job.label}</h3></Card.Title>
              <Card.Description>
                Tried {job.attempts} {job.attempts === 1 ? 'time' : 'times'}.
              </Card.Description>
            </Card.Header>
            <Card.Content class="grid gap-2">
              {#each job.details as line, index (index)}<p class="m-0">{line}</p>{/each}
              {#if job.last_error}
                <p class="bg-muted m-0 rounded-md px-3 py-2 font-mono text-xs break-all">{job.last_error}</p>
              {/if}
              {#if !job.retryable}
                <p class="text-muted-foreground m-0">
                  This cannot be tried again. To send it, repeat what caused it, such as asking for a
                  new link.
                </p>
              {/if}
            </Card.Content>
            <Card.Footer class="flex-wrap gap-2">
              {#if job.retryable}
                <Button variant="outline" onclick={() => act(job, 'retry')}>
                  <RotateCcw aria-hidden="true" />Retry<span class="sr-only"> {job.label}</span>
                </Button>
              {/if}
              <ConfirmDialog
                title="Delete this job?"
                description="“{job.label}” is not tried again."
                confirmLabel="Delete job"
                destructive
                onconfirm={() => act(job, 'delete')}
              >
                {#snippet trigger(props)}
                  <Button {...props} variant="destructive">Delete<span class="sr-only"> {job.label}</span></Button>
                {/snippet}
              </ConfirmDialog>
            </Card.Footer>
          </Card.Root>
        </li>
      {/each}
    </ul>
  </section>
{/if}
