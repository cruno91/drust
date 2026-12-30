<script lang="ts">
  import type { Component, Snippet } from 'svelte';
  import { cn } from '$lib/utils';

  /** What a list shows when it has nothing in it, and what to do about that. */
  interface Props {
    title: string;
    description?: string;
    icon?: Component<{ class?: string; 'aria-hidden'?: 'true' }>;
    class?: string;
    children?: Snippet;
  }
  let { title, description, icon: Icon, class: className, children }: Props = $props();
</script>

<div class={cn('grid justify-items-center gap-2 rounded-xl border border-dashed px-6 py-12 text-center', className)}>
  {#if Icon}<Icon class="text-muted-foreground size-8" aria-hidden="true" />{/if}
  <p class="m-0 font-semibold">{title}</p>
  {#if description}<p class="text-muted-foreground m-0 max-w-md text-sm">{description}</p>{/if}
  {#if children}<div class="mt-2 flex flex-wrap justify-center gap-2">{@render children()}</div>{/if}
</div>
