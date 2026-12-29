<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link } from '@inertiajs/svelte';
  import type { Webhook, WebhookDelivery } from '../lib/types';

  let {
    webhooks,
    off,
  }: { webhooks: { webhook: Webhook; last: WebhookDelivery | null }[]; off: string | null } =
    $props();
</script>

<Title text="Webhooks" />

<h1>Webhooks</h1>
<p class="muted">
  A webhook tells another website, with a signed request, when content changes. The request does
  not hold the content itself.
</p>
{#if off}<p class="error" role="alert">{off}</p>{/if}

{#if webhooks.length === 0}
  <p>There are no webhooks yet.</p>
{:else}
  <ul class="cards">
    {#each webhooks as { webhook, last } (webhook.id)}
      <li class="card">
        <strong><Link href={`/admin/config/webhooks/${webhook.id}`}>{webhook.label}</Link></strong>
        {#if !webhook.active}<span class="muted"> (paused)</span>{/if}
        <p class="muted">{webhook.url}</p>
        <p>
          {#if !last}
            Nothing sent yet.
          {:else if last.status && last.status < 300}
            Last request worked ({last.status}, {last.at}).
          {:else}
            <span class="error">Last request failed: {last.error ?? last.status} ({last.at})</span>
          {/if}
        </p>
      </li>
    {/each}
  </ul>
{/if}

<p><Link href="/admin/config/add-webhook">Add a webhook</Link></p>
