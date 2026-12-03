<script lang="ts">
  import { Link, page } from '@inertiajs/svelte';

  let { status, message }: { status: number; message: string } = $props();
</script>

<svelte:head><title>{message} | Rustpal</title></svelte:head>

<h1>{message}</h1>
{#if status === 403 && !page.props.user}
  <p><Link href="/user/login">Log in</Link> to continue.</p>
{:else}
  <p><Link href="/">Go to the front page</Link></p>
{/if}
