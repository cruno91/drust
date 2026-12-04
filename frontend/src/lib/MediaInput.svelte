<script lang="ts">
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
  let picked = $state<MediaItem>();
  const item = $derived([picked, ...media].find((known) => known?.id === value));

  function pick(choice: MediaItem) {
    picked = choice;
    value = choice.id;
  }
</script>

<div class="row">
  {#if item}
    {#if item.thumbnail}<img src={item.thumbnail} alt={item.alt} width="120" />{/if}
    <span>{item.name}</span>
    <button type="button" class="plain" onclick={() => (value = null)}>Clear</button>
  {/if}
  <button type="button" class="secondary" aria-label={`Choose ${label}`} onclick={() => dialog.open()}>
    {item ? 'Change' : 'Choose'}
  </button>
</div>
<MediaDialog bind:this={dialog} onpick={pick} />
