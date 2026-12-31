<script lang="ts">
  import * as Dialog from '$lib/components/ui/dialog';
  import MediaBrowser from './MediaBrowser.svelte';
  import type { MediaItem } from './types';

  /**
   * The media library in a dialog, for choosing a file from a field or the
   * editor. Call `open()` from the button that opens it: focus goes into the
   * dialog, Escape closes it, and focus comes back to that button.
   */
  let {
    imagesOnly = false,
    onpick,
  }: { imagesOnly?: boolean; onpick: (item: MediaItem) => void } = $props();

  // The library loads only while the dialog is open.
  let isOpen = $state(false);
  let opener: HTMLElement | null = null;
  let chosen: MediaItem | undefined;
  let content = $state<HTMLElement | null>(null);

  export function open() {
    opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    chosen = undefined;
    isOpen = true;
  }

  function pick(item: MediaItem) {
    chosen = item;
    isOpen = false;
  }

  function opened(event: Event) {
    // The search is what people most often want first.
    const search = content?.querySelector<HTMLElement>('input[type="search"]');
    if (search) {
      event.preventDefault();
      search.focus();
    }
  }

  function closed(event: Event) {
    // Back to the button that opened it, and only then the choice, so that
    // whoever gets it can move focus on, as the editor does.
    event.preventDefault();
    opener?.focus();
    const item = chosen;
    chosen = undefined;
    if (item) onpick(item);
  }
</script>

<Dialog.Root bind:open={isOpen}>
  <Dialog.Content
    bind:ref={content}
    class="flex max-h-[min(48rem,calc(100dvh-2rem))] flex-col gap-4 overflow-hidden p-0 sm:max-w-4xl"
    onOpenAutoFocus={opened}
    onCloseAutoFocus={closed}
  >
    <Dialog.Header class="border-b px-6 pt-6 pr-14 pb-4">
      <Dialog.Title class="text-lg font-semibold">Media library</Dialog.Title>
      <Dialog.Description>
        {imagesOnly ? 'Choose an image, or upload a new one.' : 'Choose a file, or upload a new one.'}
      </Dialog.Description>
    </Dialog.Header>
    <div class="min-h-0 flex-1 overflow-y-auto px-6 pb-6">
      {#if isOpen}<MediaBrowser {imagesOnly} onpick={pick} />{/if}
    </div>
  </Dialog.Content>
</Dialog.Root>
