<script lang="ts">
  import { router } from '@inertiajs/svelte';
  import Send from '@lucide/svelte/icons/send';
  import { untrack } from 'svelte';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Checkbox } from '$lib/components/ui/checkbox';
  import { Input } from '$lib/components/ui/input';
  import { Switch } from '$lib/components/ui/switch';
  import { ConfirmDialog, EmptyState, Field, Fieldset, FormActions, Notice, PageHeader, TableCard } from '$lib/ui';
  import type { Errors, Webhook, WebhookDelivery } from '../lib/types';

  interface Props {
    webhook: Webhook | null;
    deliveries?: WebhookDelivery[];
    events: { name: string; label: string }[];
    types: { id: string; label: string }[];
    off: string | null;
    tested?: boolean;
    errors: Errors;
  }
  let { webhook, deliveries = [], events, types, off, tested = false, errors }: Props = $props();

  let label = $state(untrack(() => webhook?.label ?? ''));
  let url = $state(untrack(() => webhook?.url ?? ''));
  let chosenEvents = $state<string[]>(untrack(() => webhook?.events ?? ['content.published']));
  let chosenTypes = $state<string[]>(untrack(() => webhook?.content_types ?? []));
  let active = $state(untrack(() => webhook?.active ?? true));

  const address = $derived(webhook ? `/admin/config/webhooks/${webhook.id}` : '/admin/config/add-webhook');
  const title = $derived(webhook ? webhook.label : 'Add a webhook');

  /** Adds or takes out one value of a list of choices. */
  const toggle = (list: string[], value: string, on: boolean) =>
    on ? [...list.filter((other) => other !== value), value] : list.filter((other) => other !== value);

  function save(event: SubmitEvent) {
    event.preventDefault();
    router.post(address, { label, url, events: chosenEvents, content_types: chosenTypes, active });
  }

  function act(action: 'secret' | 'test' | 'delete') {
    if (webhook) router.post(`${address}/${action}`, {});
  }
</script>

<PageHeader
  {title}
  breadcrumbs={[{ label: 'Webhooks', href: '/admin/config/webhooks' }]}
  description={webhook ? webhook.url : 'Another website is told, with a signed request, when content changes.'}
>
  {#snippet actions()}
    {#if webhook}
      <Button variant="outline" onclick={() => act('test')} disabled={off !== null}>
        <Send aria-hidden="true" />Send a test
      </Button>
    {/if}
  {/snippet}
</PageHeader>

{#if off}<Notice variant="error">{off}</Notice>{/if}
{#if errors.form}<Notice variant="error">{errors.form}</Notice>{/if}
{#if tested}<Notice variant="success">A test request was queued. It is sent in a moment.</Notice>{/if}

<form onsubmit={save} class="grid max-w-3xl gap-6">
  <Card.Root>
    <Card.Header>
      <Card.Title><h2 class="m-0 text-base font-semibold">Where requests go</h2></Card.Title>
    </Card.Header>
    <Card.Content class="grid gap-5">
      <Field label="Name" error={errors.label}>
        {#snippet children(props)}<Input {...props} type="text" bind:value={label} />{/snippet}
      </Field>
      <Field label="Address" error={errors.url}>
        {#snippet children(props)}
          <Input {...props} type="url" placeholder="https://example.com/hooks/drust" bind:value={url} />
        {/snippet}
      </Field>
      <label class="flex items-center gap-3 text-sm font-medium">
        <Switch bind:checked={active} />
        Send requests
      </label>
    </Card.Content>
  </Card.Root>

  <Card.Root>
    <Card.Header>
      <Card.Title><h2 class="m-0 text-base font-semibold">When to send</h2></Card.Title>
    </Card.Header>
    <Card.Content class="grid items-start gap-6 sm:grid-cols-2">
      <Fieldset legend="Send a request when" error={errors.events}>
        {#each events as event (event.name)}
          <label class="flex items-center gap-3 text-sm">
            <Checkbox
              checked={chosenEvents.includes(event.name)}
              onCheckedChange={(on) => (chosenEvents = toggle(chosenEvents, event.name, on))}
            />
            {event.label}
          </label>
        {/each}
      </Fieldset>
      <Fieldset legend="Only for these kinds of content" description="None chosen means all.">
        {#each types as kind (kind.id)}
          <label class="flex items-center gap-3 text-sm">
            <Checkbox
              checked={chosenTypes.includes(kind.id)}
              onCheckedChange={(on) => (chosenTypes = toggle(chosenTypes, kind.id, on))}
            />
            {kind.label}
          </label>
        {/each}
      </Fieldset>
    </Card.Content>
  </Card.Root>

  <FormActions>
    <Button type="submit" disabled={off !== null}>{webhook ? 'Save' : 'Add webhook'}</Button>
  </FormActions>
</form>

{#if webhook}
  <section aria-labelledby="deliveries" class="mt-10 grid gap-3">
    <h2 id="deliveries" class="m-0 text-lg font-semibold">Recent requests</h2>
    {#if deliveries.length === 0}
      <EmptyState title="Nothing has been sent yet." description="Send a test to see whether the address answers." />
    {:else}
      <TableCard caption="The last 20 requests, newest first. Times are UTC." stacked>
        <thead>
          <tr>
            <th scope="col">When (UTC)</th>
            <th scope="col">Event</th>
            <th scope="col">Result</th>
          </tr>
        </thead>
        <tbody>
          {#each deliveries as delivery (delivery.id)}
            <tr>
              <td data-label="When (UTC)" class="whitespace-nowrap">{delivery.at}</td>
              <td data-label="Event">{delivery.event.type ?? ''}</td>
              <td data-label="Result">
                {#if delivery.error}
                  <Badge variant="destructive">Failed</Badge> <span>{delivery.error}</span>
                {:else}
                  <Badge class="bg-success text-success-foreground">Worked</Badge>
                  <span class="text-muted-foreground">{delivery.status}</span>
                {/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </TableCard>
    {/if}
  </section>

  <section aria-labelledby="danger" class="mt-10 grid max-w-3xl gap-3">
    <h2 id="danger" class="m-0 text-lg font-semibold">Secret and deleting</h2>
    <Card.Root>
      <Card.Content class="grid gap-4">
        <div class="flex flex-wrap items-center justify-between gap-3">
          <p class="m-0 max-w-prose">
            A new secret replaces the old one, which stops working at once. It is shown only once.
          </p>
          <ConfirmDialog
            triggerLabel="Make a new secret"
            title="Make a new secret?"
            description="The old secret stops working at once. The website that receives the requests needs the new one."
            confirmLabel="Make a new secret"
            disabled={off !== null}
            onconfirm={() => act('secret')}
          />
        </div>
        <div class="flex flex-wrap items-center justify-between gap-3 border-t pt-4">
          <p class="m-0 max-w-prose">Deleting the webhook stops its requests. This cannot be undone.</p>
          <ConfirmDialog
            triggerLabel="Delete webhook"
            title="Delete “{webhook.label}”?"
            description="No more requests are sent to {webhook.url}. This cannot be undone."
            confirmLabel="Delete webhook"
            destructive
            onconfirm={() => act('delete')}
          />
        </div>
      </Card.Content>
    </Card.Root>
  </section>
{/if}
