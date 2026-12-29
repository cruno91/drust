<script lang="ts">
  import { onMount } from 'svelte';

  let { value }: { value: string } = $props();

  // A time zone name cannot be combined with dateStyle or timeStyle.
  const parts = {
    year: 'numeric',
    month: 'long',
    day: 'numeric',
    hour: 'numeric',
    minute: '2-digit',
  } as const;
  const utc = new Intl.DateTimeFormat('en', { ...parts, timeZone: 'UTC' });
  const local = new Intl.DateTimeFormat('en', { ...parts, timeZoneName: 'short' });
  const date = $derived(new Date(value));
  const valid = $derived(!Number.isNaN(date.getTime()));
  // The server cannot know the viewer's time zone, so it writes UTC and the browser
  // replaces it.
  let here = $state(false);
  onMount(() => (here = true));
</script>

{#if valid}
  <time datetime={value}>{here ? local.format(date) : `${utc.format(date)} UTC`}</time>
{:else}
  {value}
{/if}
