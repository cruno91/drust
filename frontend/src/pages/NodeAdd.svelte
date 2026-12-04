<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link } from '@inertiajs/svelte';

  let { types }: { types: { id: string; label: string }[] } = $props();
</script>

<Title text="Add content" />

<h1>Add content</h1>
<ul>
  {#each types as type (type.id)}
    <li><Link href={`/node/add/${type.id}`}>{type.label}</Link></li>
  {/each}
</ul>
