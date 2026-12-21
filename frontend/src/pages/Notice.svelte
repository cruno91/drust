<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link } from '@inertiajs/svelte';

  interface Props {
    heading: string;
    message: string;
    link: { url: string; label: string } | null;
  }
  let { heading, message, link }: Props = $props();
</script>

<Title text={heading} />

<h1>{heading}</h1>
<p>{message}</p>
{#if link}<p><Link href={link.url}>{link.label}</Link></p>{/if}
