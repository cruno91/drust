<script lang="ts">
  import { Link } from '@inertiajs/svelte';

  let { types }: { types: { id: string; label: string }[] } = $props();
</script>

<svelte:head><title>Add content | Rustpal</title></svelte:head>

<h1>Add content</h1>
<ul>
  {#each types as type (type.id)}
    <li><Link href={`/node/add/${type.id}`}>{type.label}</Link></li>
  {/each}
</ul>
