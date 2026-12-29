<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link, router } from '@inertiajs/svelte';
  import { onMount } from 'svelte';
  import type { Webhook } from '../lib/types';

  let { webhook, secret }: { webhook: Webhook; secret: string } = $props();

  // The secret is shown once, so it must not be kept in the browser's history.
  onMount(() => router.clearHistory());
</script>

<Title text="Secret of the webhook" />

<h1>Secret of “{webhook.label}”</h1>
<p>
  Copy the secret now and give it to the website that receives the requests. It is used to check
  that a request comes from this site. <strong>It is not shown again.</strong> If you lose it, make
  a new one.
</p>
<p><code>{secret}</code></p>
<p><Link href={`/admin/config/webhooks/${webhook.id}`}>Go to the webhook</Link></p>
