<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { router } from '@inertiajs/svelte';
  import MediaBrowser from '../lib/MediaBrowser.svelte';
</script>

<Title text="Media" />

<h1>Media</h1>
<MediaBrowser onpick={(item) => router.visit(`/admin/media/${item.id}`)} />
