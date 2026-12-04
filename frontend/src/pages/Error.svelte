<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link, page } from '@inertiajs/svelte';

  let { status, message }: { status: number; message: string } = $props();
</script>

<Title text={`${message}`} />

<h1>{message}</h1>
{#if status === 403 && !page.props.user}
  <p><Link href="/user/login">Log in</Link> to continue.</p>
{:else}
  <p><Link href="/">Go to the front page</Link></p>
{/if}
