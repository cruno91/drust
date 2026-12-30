<script lang="ts">
  import FileText from '@lucide/svelte/icons/file-text';
  import ImageIcon from '@lucide/svelte/icons/image';
  import SearchX from '@lucide/svelte/icons/search-x';
  import Upload from '@lucide/svelte/icons/upload';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import { NativeSelect } from '$lib/components/ui/native-select';
  import { Skeleton } from '$lib/components/ui/skeleton';
  import { EmptyState, Field, Notice } from '$lib/ui';
  import { cn } from '$lib/utils';
  import type { Errors, MediaItem } from './types';

  interface Props {
    imagesOnly?: boolean;
    onpick: (item: MediaItem) => void;
  }
  let { imagesOnly = false, onpick }: Props = $props();

  // This can be inside another form, so it has no form of its own.
  let text = $state('');
  /** Which files to show, when the place it is used in allows any. */
  let kind = $state<'all' | 'images'>('all');
  let page = $state(1);
  let items = $state<MediaItem[]>([]);
  let hasMore = $state(false);
  let canUpload = $state(false);
  let failed = $state(false);
  let loading = $state(true);
  /** Changed to load the same page again after a failure. */
  let attempt = $state(0);
  const images = $derived(imagesOnly || kind === 'images');

  $effect(() => {
    void attempt;
    const query = new URLSearchParams({ text, images: String(images), page: String(page) });
    const isFirst = page === 1;
    const request = new AbortController();
    loading = true;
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
      } finally {
        if (!request.signal.aborted) loading = false;
      }
    }, 200);
    return () => {
      clearTimeout(timer);
      request.abort();
    };
  });

  let fileInput = $state<HTMLInputElement | null>(null);
  let files = $state<FileList | null>();
  let alt = $state('');
  let errors = $state<Errors>({});
  let uploading = $state(false);
  let dragging = $state(false);
  const isImage = $derived(files?.[0]?.type.startsWith('image/') ?? false);

  async function upload() {
    if (!files?.[0]) {
      errors = { file: 'Choose a file.' };
      fileInput?.focus();
      return;
    }
    if (imagesOnly && !isImage) {
      errors = { file: 'Choose an image.' };
      fileInput?.focus();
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

  /** Dropping a file is only a shortcut for choosing it with the field. */
  function drop(event: DragEvent) {
    event.preventDefault();
    dragging = false;
    const dropped = event.dataTransfer?.files;
    if (!dropped?.length || !fileInput) return;
    fileInput.files = dropped;
    files = fileInput.files;
    errors = {};
  }

  function onEnter(event: KeyboardEvent, action?: () => void) {
    if (event.key !== 'Enter') return;
    event.preventDefault();
    action?.();
  }

  const extension = (item: MediaItem) => item.url.split('?')[0].split('.').pop()?.toUpperCase() ?? '';
  const isPicture = (item: MediaItem) => item.width !== null;
  const count = $derived(items.length === 1 ? '1 file' : `${items.length} files`);
</script>

<div class="grid gap-6">
  {#if canUpload}
    <section
      aria-label="Upload"
      class={cn(
        'bg-muted/30 grid gap-4 rounded-xl border border-dashed p-4 transition-colors sm:p-5',
        dragging && 'border-primary bg-primary/5',
      )}
      ondragover={(event) => {
        event.preventDefault();
        dragging = true;
      }}
      ondragleave={() => (dragging = false)}
      ondrop={drop}
    >
      <div class="flex items-start gap-3">
        <Upload class="text-muted-foreground mt-0.5 size-5 shrink-0" aria-hidden="true" />
        <p class="text-muted-foreground m-0 text-sm">
          {imagesOnly ? 'Add a new image to the library.' : 'Add a new file to the library.'}
          You can also drop a file here.
        </p>
      </div>
      <div class="grid gap-4 md:grid-cols-2 md:items-start">
        <Field label="Upload a file" error={errors.file}>
          {#snippet children(props)}
            <Input
              {...props}
              type="file"
              accept={imagesOnly ? 'image/*' : undefined}
              bind:ref={fileInput}
              onchange={(event) => {
                files = event.currentTarget.files;
                errors = {};
              }}
            />
          {/snippet}
        </Field>
        {#if isImage}
          <Field
            label="Describe the image for people who cannot see it"
            description="Say what matters in the picture, in a sentence."
            error={errors.alt}
          >
            {#snippet children(props)}
              <Input {...props} type="text" bind:value={alt} onkeydown={(event) => onEnter(event, upload)} />
            {/snippet}
          </Field>
        {/if}
      </div>
      <div>
        <Button type="button" variant="secondary" disabled={uploading} onclick={upload}>
          <Upload aria-hidden="true" />{uploading ? 'Uploading' : 'Upload'}
        </Button>
      </div>
    </section>
  {/if}

  <div class="grid gap-4">
    <div role="search" aria-label="Find files" class="flex flex-wrap items-end gap-3">
      <Field label="Search the library" class="min-w-0 flex-1 basis-56">
        {#snippet children(props)}
          <Input
            {...props}
            type="search"
            placeholder="Words in the name"
            bind:value={text}
            oninput={() => (page = 1)}
            onkeydown={(event) => onEnter(event)}
          />
        {/snippet}
      </Field>
      {#if !imagesOnly}
        <Field label="Type" class="w-full sm:w-44">
          {#snippet children(props)}
            <NativeSelect {...props} class="w-full" bind:value={kind} onchange={() => (page = 1)}>
              <option value="all">All files</option>
              <option value="images">Images</option>
            </NativeSelect>
          {/snippet}
        </Field>
      {/if}
    </div>

    <!-- Says what the search found, without moving focus. -->
    <p role="status" class="text-muted-foreground m-0 text-sm">
      {#if loading && !items.length}Loading the library…{:else if !failed}{count}{hasMore ? ' shown' : ''}{/if}
    </p>

    {#if failed}
      <Notice variant="error" class="my-0">
        <p>The library could not be loaded.</p>
        <div>
          <Button variant="outline" size="sm" onclick={() => attempt++}>Try again</Button>
        </div>
      </Notice>
    {/if}

    {#if items.length}
      <ul class="m-0 grid list-none grid-cols-[repeat(auto-fill,minmax(9rem,1fr))] gap-3 p-0">
        {#each items as item (item.id)}
          <li class="min-w-0">
            <button
              type="button"
              data-slot="media-card"
              class="group bg-card text-card-foreground hover:border-primary focus-visible:ring-ring flex h-full w-full flex-col overflow-hidden rounded-xl border text-left shadow-xs transition-colors focus-visible:ring-2 focus-visible:ring-offset-2 focus-visible:outline-none"
              onclick={() => onpick(item)}
            >
              <span class="bg-muted flex aspect-[4/3] w-full items-center justify-center overflow-hidden">
                {#if item.thumbnail}
                  <!-- The name is next to it, so the picture needs no text of its own. -->
                  <img
                    src={item.thumbnail}
                    alt=""
                    loading="lazy"
                    class="size-full object-cover transition-transform group-hover:scale-[1.03] motion-reduce:transition-none motion-reduce:group-hover:scale-100"
                  />
                {:else}
                  <span class="text-muted-foreground grid justify-items-center gap-1">
                    <FileText class="size-8" aria-hidden="true" />
                    <span class="text-xs font-semibold">{extension(item)}</span>
                  </span>
                {/if}
              </span>
              <span class="grid gap-1.5 p-3">
                <span class="line-clamp-2 text-sm font-medium break-words">{item.name}</span>
                <Badge variant="outline" class="max-w-full">
                  {#if isPicture(item)}
                    <ImageIcon aria-hidden="true" />Image, {extension(item)}
                  {:else}
                    <FileText aria-hidden="true" />Document, {extension(item)}
                  {/if}
                </Badge>
              </span>
            </button>
          </li>
        {/each}
      </ul>
      {#if hasMore}
        <div>
          <Button variant="outline" disabled={loading} onclick={() => page++}>Show more</Button>
        </div>
      {/if}
    {:else if loading}
      <ul class="m-0 grid list-none grid-cols-[repeat(auto-fill,minmax(9rem,1fr))] gap-3 p-0" aria-hidden="true">
        {#each [1, 2, 3, 4] as placeholder (placeholder)}
          <li class="grid gap-2 rounded-xl border p-0">
            <Skeleton class="aspect-[4/3] w-full rounded-b-none" />
            <Skeleton class="mx-3 mb-3 h-4 w-2/3" />
          </li>
        {/each}
      </ul>
    {:else if !failed && text}
      <EmptyState
        title="Nothing matches"
        description="Try other words{imagesOnly || kind === 'all' ? '' : ', or show all types'}."
        icon={SearchX}
      />
    {:else if !failed}
      <EmptyState
        title={images ? 'There are no images yet' : 'The library is empty'}
        description={canUpload
          ? `Upload ${images ? 'an image' : 'a file'} above, and it can be used on any page.`
          : 'Files that people upload appear here.'}
        icon={images ? ImageIcon : FileText}
      />
    {/if}
  </div>
</div>
