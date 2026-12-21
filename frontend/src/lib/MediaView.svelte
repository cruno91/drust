<script lang="ts">
  import type { MediaItem } from './types';

  let { item }: { item: MediaItem } = $props();
</script>

{#if item.thumbnail}
  <p>
    <img
      class="preview"
      src={item.url}
      srcset={item.srcset || undefined}
      sizes="(max-width: 42rem) 100vw, 42rem"
      alt={item.alt}
      width={item.width}
      height={item.height}
      loading="lazy"
    />
  </p>
{:else}
  <p>
    <a href={item.url}>{item.name}</a>
    <span class="muted">
      {item.url.split('.').pop()?.toUpperCase()}, {Math.ceil(item.bytes / 1024)} KB
    </span>
  </p>
{/if}
