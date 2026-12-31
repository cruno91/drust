<script lang="ts">
  import type { Snippet } from 'svelte';
  import { cn } from '$lib/utils';

  /**
   * A table in a card. A wide table scrolls inside the card, not the page
   * (WCAG 1.4.10). With `stacked`, each row becomes a small block on a phone:
   * give every cell `data-label` with its column's heading.
   */
  interface Props {
    /** Names the table for screen readers; visible unless `hideCaption`. */
    caption: string;
    hideCaption?: boolean;
    stacked?: boolean;
    class?: string;
    children: Snippet;
  }
  let { caption, hideCaption = false, stacked = false, class: className, children }: Props = $props();
</script>

<div class={cn('bg-card text-card-foreground overflow-x-auto rounded-xl border shadow-xs', className)}>
  <table data-slot="table" class={cn('w-full caption-bottom border-collapse text-sm', stacked && 'stacked')}>
    <caption class={hideCaption ? 'sr-only' : 'text-muted-foreground py-3 text-sm'}>{caption}</caption>
    {@render children()}
  </table>
</div>
