<script lang="ts">
  import MediaBrowser from './MediaBrowser.svelte';
  import type { MediaItem } from './types';

  let {
    imagesOnly = false,
    onpick,
  }: { imagesOnly?: boolean; onpick: (item: MediaItem) => void } = $props();

  let dialog: HTMLDialogElement;
  // Loads the library only when it is needed.
  let isOpen = $state(false);

  export function open() {
    isOpen = true;
    dialog.showModal();
  }

  function pick(item: MediaItem) {
    dialog.close();
    onpick(item);
  }
</script>

<dialog bind:this={dialog} aria-label="Media library" onclose={() => (isOpen = false)}>
  <div class="row">
    <strong>Media library</strong>
    <span class="spacer"></span>
    <button type="button" class="plain" onclick={() => dialog.close()}>Close</button>
  </div>
  {#if isOpen}<MediaBrowser {imagesOnly} onpick={pick} />{/if}
</dialog>
