<script lang="ts">
  import FileDown from '@lucide/svelte/icons/file-down';
  import type { MediaItem } from './types';

  /** An image from the media library, or a link to download a file. */
  let { item }: { item: MediaItem } = $props();
  const kind = $derived(item.url.split('.').pop()?.toUpperCase() ?? 'File');
  const size = $derived(
    item.bytes >= 1024 * 1024
      ? `${(item.bytes / 1024 / 1024).toFixed(1)} MB`
      : `${Math.max(1, Math.ceil(item.bytes / 1024))} KB`,
  );
</script>

{#if item.thumbnail}
  <img
    class="bg-muted my-2 block h-auto max-w-full rounded-lg"
    src={item.url}
    srcset={item.srcset || undefined}
    sizes="(max-width: 42rem) 100vw, 42rem"
    alt={item.alt}
    width={item.width}
    height={item.height}
    loading="lazy"
  />
{:else}
  <a
    href={item.url}
    class="group bg-card text-card-foreground hover:bg-muted/50 my-2 flex max-w-md items-center gap-3 rounded-lg border p-3 no-underline"
  >
    <FileDown class="text-primary size-5 shrink-0" aria-hidden="true" />
    <span class="grid min-w-0">
      <span class="font-medium underline-offset-4 group-hover:underline">{item.name}</span>
      <span class="text-muted-foreground text-sm">{kind}, {size}</span>
    </span>
  </a>
{/if}
