<script lang="ts">
  import FileText from '@lucide/svelte/icons/file-text';
  import ImagePlus from '@lucide/svelte/icons/image-plus';
  import X from '@lucide/svelte/icons/x';
  import { Button } from '$lib/components/ui/button';
  import MediaDialog from './MediaDialog.svelte';
  import type { MediaItem } from './types';

  interface Props {
    label: string;
    value: number | null;
    /** Details of the files chosen before. */
    media: MediaItem[];
  }
  let { label, value = $bindable(), media }: Props = $props();

  let dialog: MediaDialog;
  let chooser = $state<HTMLButtonElement | null>(null);
  let picked = $state<MediaItem>();
  const item = $derived([picked, ...media].find((known) => known?.id === value));

  function pick(choice: MediaItem) {
    picked = choice;
    value = choice.id;
  }

  function clear() {
    value = null;
    // The button that was pressed is gone, so focus goes to the one that stays.
    chooser?.focus();
  }
</script>

<div class="bg-background flex flex-wrap items-center gap-3 rounded-lg border p-2">
  {#if item}
    <span class="bg-muted flex size-16 shrink-0 items-center justify-center overflow-hidden rounded-md">
      {#if item.thumbnail}
        <!-- The name is next to it. -->
        <img src={item.thumbnail} alt="" class="size-full object-cover" />
      {:else}
        <FileText class="text-muted-foreground size-6" aria-hidden="true" />
      {/if}
    </span>
    <span class="min-w-0 flex-1 basis-32 text-sm font-medium break-words">{item.name}</span>
  {:else}
    <span class="text-muted-foreground min-w-0 flex-1 basis-32 px-1 text-sm">Nothing chosen</span>
  {/if}
  <div class="flex flex-wrap gap-2">
    <Button bind:ref={chooser} variant="outline" size="sm" onclick={() => dialog.open()}>
      <ImagePlus aria-hidden="true" />{item ? 'Change' : 'Choose'}<span class="sr-only"> {label}</span>
    </Button>
    {#if item}
      <Button variant="ghost" size="sm" onclick={clear}>
        <X aria-hidden="true" />Clear<span class="sr-only"> {label}</span>
      </Button>
    {/if}
  </div>
</div>
<MediaDialog bind:this={dialog} onpick={pick} />
