<script lang="ts">
  import type { Snippet } from 'svelte';
  import { cn } from '$lib/utils';

  /** The buttons at the end of a form, the main one first. */
  let { class: className, children }: { class?: string; children: Snippet } = $props();
</script>

<div class={cn('flex flex-wrap items-center gap-3 border-t pt-5', className)}>
  {@render children()}
</div>
