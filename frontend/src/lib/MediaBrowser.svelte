<script lang="ts">
  import Field from './Field.svelte';
  import type { Errors, MediaItem } from './types';

  interface Props {
    imagesOnly?: boolean;
    onpick: (item: MediaItem) => void;
  }
  let { imagesOnly = false, onpick }: Props = $props();

  // This can be inside another form, so it has no form of its own.
  let text = $state('');
  let page = $state(1);
  let items = $state<MediaItem[]>([]);
  let hasMore = $state(false);
  let canUpload = $state(false);
  let failed = $state(false);

  $effect(() => {
    const query = new URLSearchParams({ text, images: String(imagesOnly), page: String(page) });
    const isFirst = page === 1;
    const request = new AbortController();
    const timer = setTimeout(async () => {
      try {
        const response = await fetch(`/admin/media/items?${query}`, { signal: request.signal });
        if (!response.ok) throw new Error(response.statusText);
        const found = await response.json();
        items = isFirst ? found.items : [...items, ...found.items];
        hasMore = found.hasMore;
        canUpload = found.canUpload;
        failed = false;
      } catch {
        if (!request.signal.aborted) failed = true;
      }
    }, 200);
    return () => {
      clearTimeout(timer);
      request.abort();
    };
  });

  let files = $state<FileList>();
  let alt = $state('');
  let errors = $state<Errors>({});
  let uploading = $state(false);
  const isImage = $derived(files?.[0]?.type.startsWith('image/') ?? false);

  async function upload() {
    if (!files?.[0]) {
      errors = { file: 'Choose a file.' };
      return;
    }
    if (imagesOnly && !isImage) {
      errors = { file: 'Choose an image.' };
      return;
    }
    const body = new FormData();
    body.append('alt', alt);
    body.append('file', files[0]);
    uploading = true;
    try {
      const response = await fetch('/admin/media/items', { method: 'POST', body });
      const result = response.ok || response.status === 422 ? await response.json() : undefined;
      errors = result ? (result.errors ?? {}) : { file: 'The upload failed. Try again.' };
      if (response.ok) onpick(result);
    } catch {
      errors = { file: 'The upload failed. Try again.' };
    } finally {
      uploading = false;
    }
  }

  function onEnter(event: KeyboardEvent, action?: () => void) {
    if (event.key !== 'Enter') return;
    event.preventDefault();
    action?.();
  }
</script>

{#if canUpload}
  <div class="upload">
    <Field label="Upload a file" error={errors.file}>
      <input type="file" accept={imagesOnly ? 'image/*' : undefined} bind:files />
    </Field>
    {#if isImage}
      <Field label="Describe the image for people who cannot see it" error={errors.alt}>
        <input type="text" bind:value={alt} onkeydown={(event) => onEnter(event, upload)} />
      </Field>
    {/if}
    <button type="button" disabled={uploading} onclick={upload}>
      {uploading ? 'Uploading' : 'Upload'}
    </button>
  </div>
{/if}

<Field label="Search the library">
  <input
    type="search"
    bind:value={text}
    oninput={() => (page = 1)}
    onkeydown={(event) => onEnter(event)}
  />
</Field>
{#if failed}<p class="error" role="alert">The library could not be loaded.</p>{/if}
<ul class="media-grid">
  {#each items as item (item.id)}
    <li>
      <button type="button" onclick={() => onpick(item)}>
        {#if item.thumbnail}
          <img src={item.thumbnail} alt="" loading="lazy" />
        {:else}
          <span class="document">{item.url.split('.').pop()?.toUpperCase()}</span>
        {/if}
        {item.name}
      </button>
    </li>
  {/each}
</ul>
{#if hasMore}
  <button type="button" class="secondary" onclick={() => page++}>Show more</button>
{/if}
