<script lang="ts">
  import { router } from '@inertiajs/svelte';
  import MediaBrowser from '../lib/MediaBrowser.svelte';
</script>

<svelte:head><title>Media | Rustpal</title></svelte:head>

<h1>Media</h1>
<MediaBrowser onpick={(item) => router.visit(`/admin/media/${item.id}`)} />
