<script lang="ts">
  import { page } from '@inertiajs/svelte';

  /** Leave out the text for the front page. */
  let { text }: { text?: string } = $props();
  const site = $derived(page.props.site.name);
</script>

<svelte:head><title>{text ? `${text} | ${site}` : site}</title></svelte:head>
