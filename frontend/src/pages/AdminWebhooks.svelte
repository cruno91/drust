<script lang="ts">
  import { Link } from '@inertiajs/svelte';
  import Plus from '@lucide/svelte/icons/plus';
  import WebhookIcon from '@lucide/svelte/icons/webhook';
  import { Badge } from '$lib/components/ui/badge';
  import { buttonVariants } from '$lib/components/ui/button';
  import { EmptyState, Notice, PageHeader, TableCard } from '$lib/ui';
  import type { Webhook, WebhookDelivery } from '../lib/types';

  let {
    webhooks,
    off,
  }: { webhooks: { webhook: Webhook; last: WebhookDelivery | null }[]; off: string | null } =
    $props();

  const worked = (last: WebhookDelivery) => !!last.status && last.status < 300;
</script>

<PageHeader
  title="Webhooks"
  description="A webhook tells another website, with a signed request, when content changes. The request does not hold the content itself."
>
  {#snippet actions()}
    <Link href="/admin/config/add-webhook" data-slot="button" class={buttonVariants()}>
      <Plus aria-hidden="true" />Add a webhook
    </Link>
  {/snippet}
</PageHeader>

{#if off}<Notice variant="error">{off}</Notice>{/if}

{#if webhooks.length === 0}
  <EmptyState
    icon={WebhookIcon}
    title="There are no webhooks yet."
    description="Add one to tell another website when content is added, changed or published."
  />
{:else}
  <TableCard caption="Webhooks" hideCaption stacked>
    <thead>
      <tr>
        <th scope="col">Name</th>
        <th scope="col">Address</th>
        <th scope="col">State</th>
        <th scope="col">Last request</th>
      </tr>
    </thead>
    <tbody>
      {#each webhooks as { webhook, last } (webhook.id)}
        <tr>
          <th scope="row">
            <Link href={`/admin/config/webhooks/${webhook.id}`}>{webhook.label}</Link>
          </th>
          <td data-label="Address" class="text-muted-foreground break-all">{webhook.url}</td>
          <td data-label="State">
            {#if webhook.active}
              <Badge variant="secondary">Sending</Badge>
            {:else}
              <Badge variant="outline">Paused</Badge>
            {/if}
          </td>
          <td data-label="Last request">
            {#if !last}
              <span class="text-muted-foreground">Nothing sent yet</span>
            {:else if worked(last)}
              <Badge class="bg-success text-success-foreground">Worked</Badge>
              <span class="text-muted-foreground">{last.status}, {last.at}</span>
            {:else}
              <Badge variant="destructive">Failed</Badge>
              <span>{last.error ?? last.status}</span>
              <span class="text-muted-foreground">({last.at})</span>
            {/if}
          </td>
        </tr>
      {/each}
    </tbody>
  </TableCard>
{/if}
