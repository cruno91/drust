<script lang="ts">
  import { untrack } from 'svelte';
  import Title from '../lib/Title.svelte';
  import { Link, router } from '@inertiajs/svelte';
  import Field from '../lib/Field.svelte';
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

  const address = $derived(
    webhook ? `/admin/config/webhooks/${webhook.id}` : '/admin/config/add-webhook'
  );

  function save(event: SubmitEvent) {
    event.preventDefault();
    router.post(address, {
      label,
      url,
      events: chosenEvents,
      content_types: chosenTypes,
      active,
    });
  }

  function act(action: 'secret' | 'test') {
    if (!webhook) return;
    if (
      action === 'secret' &&
      !confirm('Make a new secret? The old one stops working at once.')
    ) {
      return;
    }
    router.post(`${address}/${action}`, {});
  }

  function remove() {
    if (webhook && confirm(`Delete “${webhook.label}”?`)) {
      router.post(`${address}/delete`, {});
    }
  }
</script>

<Title text={webhook ? webhook.label : 'Add a webhook'} />

<h1>{webhook ? webhook.label : 'Add a webhook'}</h1>
{#if off}<p class="error" role="alert">{off}</p>{/if}
{#if errors.form}<p class="error" role="alert">{errors.form}</p>{/if}
{#if tested}<p role="status">A test request was queued. It is sent in a moment.</p>{/if}

<form onsubmit={save}>
  <Field label="Name" error={errors.label}><input type="text" bind:value={label} /></Field>
  <Field label="Address" error={errors.url}>
    <input type="url" placeholder="https://example.com/hooks/rustpal" bind:value={url} />
  </Field>
  <fieldset>
    <legend>Send a request when</legend>
    {#each events as event (event.name)}
      <label class="check">
        <input type="checkbox" value={event.name} bind:group={chosenEvents} />
        {event.label}
      </label>
    {/each}
    {#if errors.events}<span class="error" role="alert">{errors.events}</span>{/if}
  </fieldset>
  <fieldset>
    <legend>Only for these kinds of content (none chosen means all)</legend>
    {#each types as kind (kind.id)}
      <label class="check">
        <input type="checkbox" value={kind.id} bind:group={chosenTypes} />
        {kind.label}
      </label>
    {/each}
  </fieldset>
  <label class="check"><input type="checkbox" bind:checked={active} /> Send requests</label>
  <button disabled={off !== null}>{webhook ? 'Save' : 'Add webhook'}</button>
</form>

{#if webhook}
  <h2>Actions</h2>
  <div class="row">
    <button class="secondary" type="button" onclick={() => act('test')}>Send a test</button>
    <button class="secondary" type="button" onclick={() => act('secret')}>Make a new secret</button>
    <button class="danger" type="button" onclick={remove}>Delete</button>
  </div>

  <h2>Recent requests</h2>
  {#if deliveries.length === 0}
    <p class="muted">Nothing has been sent yet.</p>
  {:else}
    <div class="scroll">
      <table>
        <thead>
          <tr><th>When (UTC)</th><th>Event</th><th>Result</th></tr>
        </thead>
        <tbody>
          {#each deliveries as delivery (delivery.id)}
            <tr>
              <td>{delivery.at}</td>
              <td>{delivery.event.type ?? ''}</td>
              <td>
                {#if delivery.error}<span class="error">{delivery.error}</span>{:else}Worked ({delivery.status}){/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
  <p><Link href="/admin/config/webhooks">All webhooks</Link></p>
{/if}
