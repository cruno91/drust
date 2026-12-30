<script lang="ts">
  import { Link, router } from '@inertiajs/svelte';
  import Check from '@lucide/svelte/icons/check';
  import Copy from '@lucide/svelte/icons/copy';
  import { onMount } from 'svelte';
  import { Button, buttonVariants } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Input } from '$lib/components/ui/input';
  import { Field, Notice, PageHeader } from '$lib/ui';
  import type { Webhook } from '../lib/types';

  let { webhook, secret }: { webhook: Webhook; secret: string } = $props();

  // The secret is shown once, so it must not be kept in the browser's history.
  onMount(() => router.clearHistory());

  let input = $state<HTMLInputElement | null>(null);
  /** What the last copy did, said politely to screen readers. */
  let copied = $state<'' | 'done' | 'failed'>('');

  async function copy() {
    copied = '';
    try {
      if (navigator.clipboard) {
        await navigator.clipboard.writeText(secret);
      } else {
        // Pages served over plain HTTP have no clipboard API.
        input?.select();
        if (!document.execCommand('copy')) throw new Error('copy refused');
      }
      copied = 'done';
    } catch {
      input?.select();
      copied = 'failed';
    }
  }
</script>

<PageHeader
  title="Secret of “{webhook.label}”"
  documentTitle="Secret of the webhook"
  breadcrumbs={[
    { label: 'Webhooks', href: '/admin/config/webhooks' },
    { label: webhook.label, href: `/admin/config/webhooks/${webhook.id}` },
  ]}
/>

<Notice variant="warning" title="It is not shown again." class="max-w-2xl">
  <p>Copy the secret now. If you lose it, make a new one.</p>
</Notice>

<Card.Root class="max-w-2xl">
  <Card.Content class="grid gap-4">
    <p class="m-0">
      Give the secret to the website that receives the requests. It checks with it that a request
      comes from this site.
    </p>
    <div class="flex flex-wrap items-end gap-2">
      <Field label="Secret" class="min-w-0 flex-1 basis-64">
        {#snippet children(props)}
          <Input
            {...props}
            bind:ref={input}
            readonly
            value={secret}
            class="font-mono"
            autocomplete="off"
            spellcheck="false"
            onfocus={(event) => event.currentTarget.select()}
          />
        {/snippet}
      </Field>
      <Button variant="outline" onclick={copy}>
        {#if copied === 'done'}<Check aria-hidden="true" />{:else}<Copy aria-hidden="true" />{/if}
        Copy secret
      </Button>
    </div>
    <p role="status" class="text-muted-foreground m-0 min-h-5 text-sm">
      {#if copied === 'done'}Copied{:else if copied === 'failed'}Could not copy. The secret is selected: copy it
        yourself.{/if}
    </p>
  </Card.Content>
  <Card.Footer>
    <Link
      href={`/admin/config/webhooks/${webhook.id}`}
      data-slot="button"
      class={buttonVariants({ variant: 'secondary' })}>Go to the webhook</Link
    >
  </Card.Footer>
</Card.Root>
