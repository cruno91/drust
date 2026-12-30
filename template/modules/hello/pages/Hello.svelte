<script lang="ts">
  import Title from '$lib/Title.svelte';

  let { greeting }: { greeting: string } = $props();
</script>

<Title text="Hello" />
<h1>{greeting}</h1>
