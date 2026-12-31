<script lang="ts">
  import { router } from '@inertiajs/svelte';
  import { untrack } from 'svelte';
  import CalendarClock from '@lucide/svelte/icons/calendar-clock';
  import Copy from '@lucide/svelte/icons/copy';
  import ExternalLink from '@lucide/svelte/icons/external-link';
  import Link2 from '@lucide/svelte/icons/link-2';
  import { Badge, type BadgeVariant } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Input } from '$lib/components/ui/input';
  import { NativeSelect } from '$lib/components/ui/native-select';
  import { ConfirmDialog, EmptyState, Field, Fieldset, Notice, PageHeader, TableCard } from '$lib/ui';
  import type { Errors, NodeSummary } from '../lib/types';

  interface Schedule {
    id: number;
    label: string;
    runAt: number;
    by: string | null;
    state: 'waiting' | 'done' | 'failed';
    outcome: string | null;
    waiting: boolean;
  }
  interface PreviewLink {
    id: number;
    by: string | null;
    created: number;
    expires: number;
    headless: boolean;
  }
  interface Props {
    node: NodeSummary;
    revision: number | null;
    revisionTitle: string;
    changes: { id: string; label: string }[];
    schedules: Schedule[];
    links: PreviewLink[];
    newLink: string | null;
    canOpenPreview: boolean;
    errors: Errors;
  }
  let { node, revision, revisionTitle, changes, schedules, links, newLink, canOpenPreview, errors }: Props =
    $props();

  let transition = $state(untrack(() => changes[0]?.id ?? ''));
  let day = $state('');
  let hour = $state('');
  let days = $state(7);
  let copied = $state(false);
  // Administration pages are only drawn in the browser, which knows its time zone.
  const zone = Intl.DateTimeFormat().resolvedOptions().timeZone;
  const format = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' });
  const time = (seconds: number) => format.format(seconds * 1000);
  const states: Record<Schedule['state'], { label: string; variant: BadgeVariant }> = {
    waiting: { label: 'Waiting', variant: 'secondary' },
    done: { label: 'Done', variant: 'default' },
    failed: { label: 'Did not happen', variant: 'destructive' },
  };
  const someone = 'Someone who is gone';

  function schedule(event: SubmitEvent) {
    event.preventDefault();
    // A date and a time in the editor's own time zone.
    const runAt = Math.floor(new Date(`${day}T${hour || '00:00'}`).getTime() / 1000);
    router.post(`/node/${node.id}/schedule`, {
      revision,
      transition: transition || changes[0]?.id,
      runAt: Number.isNaN(runAt) ? 0 : runAt,
    });
  }

  function share(event: SubmitEvent) {
    event.preventDefault();
    router.post(`/node/${node.id}/preview-links`, { days });
  }

  async function copy(text: string) {
    await navigator.clipboard.writeText(text);
    copied = true;
  }
</script>

<PageHeader
  title="Schedule and share"
  documentTitle={`Schedule and share ${node.title}`}
  breadcrumbs={[
    { label: 'Content', href: '/admin/content' },
    { label: node.title, href: node.url },
  ]}
/>

<div class="grid gap-6">
  <Card.Root>
    <Card.Header>
      <h2 data-slot="card-title" class="m-0 flex items-center gap-2 text-lg font-semibold">
        <CalendarClock class="text-muted-foreground size-5" aria-hidden="true" />Schedule a change
      </h2>
      {#if changes.length}
        <Card.Description>
          This changes the newest version, “{revisionTitle}”. It happens within a minute of the time you
          choose.
        </Card.Description>
      {/if}
    </Card.Header>
    <Card.Content class="grid gap-6">
      {#if changes.length}
        <form class="grid max-w-2xl gap-5" onsubmit={schedule}>
          {#if errors.revision}<Notice variant="error" class="my-0">{errors.revision}</Notice>{/if}
          {#if errors.by}<Notice variant="error" class="my-0">{errors.by}</Notice>{/if}
          <Field label="Change" error={errors.transition} class="sm:max-w-sm">
            {#snippet children(props)}
              <NativeSelect {...props} class="w-full" bind:value={transition}>
                {#each changes as change (change.id)}
                  <option value={change.id}>{change.label}</option>
                {/each}
              </NativeSelect>
            {/snippet}
          </Field>
          <Fieldset legend="When" description={`Times are in your time zone, ${zone}.`}>
            <div class="flex flex-wrap items-start gap-3">
              <Field label="Date" error={errors.runAt} required>
                {#snippet children(props)}
                  <Input {...props} type="date" class="w-44" bind:value={day} />
                {/snippet}
              </Field>
              <Field label="Time" required>
                {#snippet children(props)}
                  <Input {...props} type="time" class="w-36" bind:value={hour} />
                {/snippet}
              </Field>
            </div>
          </Fieldset>
          <div><Button type="submit">Schedule</Button></div>
        </form>
      {:else}
        <p class="text-muted-foreground m-0">You cannot make a change to this version later.</p>
      {/if}

      {#if schedules.length}
        <section class="grid gap-3" aria-labelledby="scheduled-heading">
          <h3 id="scheduled-heading" class="m-0 text-base font-semibold">Scheduled changes</h3>
          <TableCard caption="Scheduled changes" hideCaption stacked class="shadow-none">
            <thead>
              <tr>
                <th scope="col">Change</th>
                <th scope="col">When</th>
                <th scope="col">Set by</th>
                <th scope="col">Status</th>
                <th scope="col"><span class="sr-only">Actions</span></th>
              </tr>
            </thead>
            <tbody>
              {#each schedules as item (item.id)}
                <tr class="last:*:border-b-0">
                  <td class="font-medium">{item.label}</td>
                  <td data-label="When">{time(item.runAt)}</td>
                  <td data-label="Set by">{item.by ?? someone}</td>
                  <td data-label="Status">
                    <Badge variant={states[item.state].variant}>{states[item.state].label}</Badge>
                    {#if item.outcome}<span class="text-muted-foreground mt-1 block text-xs">{item.outcome}</span>{/if}
                  </td>
                  <td class="text-right">
                    {#if item.waiting}
                      <Button
                        variant="outline"
                        size="sm"
                        onclick={() => router.post(`/node/${node.id}/schedule/${item.id}/cancel`)}
                      >
                        Cancel<span class="sr-only"> “{item.label}” at {time(item.runAt)}</span>
                      </Button>
                    {/if}
                  </td>
                </tr>
              {/each}
            </tbody>
          </TableCard>
        </section>
      {/if}
    </Card.Content>
  </Card.Root>

  {#if canOpenPreview}
    <Card.Root>
      <Card.Header>
        <h2 data-slot="card-title" class="m-0 flex items-center gap-2 text-lg font-semibold">
          <ExternalLink class="text-muted-foreground size-5" aria-hidden="true" />Open the preview
        </h2>
        <Card.Description>Shows the newest version on your website. The link works for one hour.</Card.Description>
      </Card.Header>
      <Card.Content>
        <form
          method="post"
          action={`/node/${node.id}/open-preview`}
          target="_blank"
          rel="noopener noreferrer"
          class="block"
        >
          <Button type="submit" variant="outline"><ExternalLink aria-hidden="true" />Open preview</Button>
        </form>
      </Card.Content>
    </Card.Root>
  {/if}

  <Card.Root>
    <Card.Header>
      <h2 data-slot="card-title" class="m-0 flex items-center gap-2 text-lg font-semibold">
        <Link2 class="text-muted-foreground size-5" aria-hidden="true" />Share a preview
      </h2>
      <Card.Description>
        Anyone with the link can see the newest version, even if it is not published. Search engines are
        told to leave it out.
      </Card.Description>
    </Card.Header>
    <Card.Content class="grid gap-6">
      {#if newLink}
        <Notice variant="success" title="Copy this link now. It will not be shown again." class="my-0">
          <div class="flex flex-wrap items-center gap-2">
            <code class="bg-muted min-w-0 rounded px-2 py-1 break-all">{newLink}</code>
            <Button variant="outline" size="sm" onclick={() => copy(newLink)}>
              <Copy aria-hidden="true" />{copied ? 'Copied' : 'Copy link'}
            </Button>
          </div>
        </Notice>
      {/if}
      <form class="flex flex-wrap items-end gap-3" onsubmit={share}>
        <Field label="Works for (days, 1 to 30)" error={errors.days}>
          {#snippet children(props)}
            <Input {...props} type="number" min="1" max="30" class="w-28" bind:value={days} />
          {/snippet}
        </Field>
        <Button type="submit">Make a link</Button>
      </form>

      <section class="grid gap-3" aria-labelledby="links-heading">
        <h3 id="links-heading" class="m-0 text-base font-semibold">Links that work</h3>
        {#if links.length}
          <TableCard caption="Links that work" hideCaption stacked class="shadow-none">
            <thead>
              <tr>
                <th scope="col">Made</th>
                <th scope="col">By</th>
                <th scope="col">Works until</th>
                <th scope="col"><span class="sr-only">Actions</span></th>
              </tr>
            </thead>
            <tbody>
              {#each links as link (link.id)}
                <tr class="last:*:border-b-0">
                  <td data-label="Made">{time(link.created)}</td>
                  <td data-label="By">{link.by ?? someone}</td>
                  <td data-label="Works until">{time(link.expires)}</td>
                  <td class="text-right">
                    <ConfirmDialog
                      title="Stop this link?"
                      description="Anyone who has it can no longer see the preview. This cannot be undone."
                      confirmLabel="Stop the link"
                      destructive
                      onconfirm={() => router.post(`/node/${node.id}/preview-links/${link.id}/revoke`)}
                    >
                      {#snippet trigger(props)}
                        <Button {...props} variant="destructive" size="sm">
                          Stop this link<span class="sr-only">, made {time(link.created)}</span>
                        </Button>
                      {/snippet}
                    </ConfirmDialog>
                  </td>
                </tr>
              {/each}
            </tbody>
          </TableCard>
        {:else}
          <EmptyState title="No links work at the moment" description="Links you make are listed here until they stop working." class="py-8" />
        {/if}
      </section>
    </Card.Content>
  </Card.Root>
</div>
