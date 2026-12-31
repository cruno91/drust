<script lang="ts">
  import type { Snippet } from 'svelte';
  import { cn } from '$lib/utils';

  /** A group of radios or checkboxes, with a legend that names them all. */
  interface Props {
    legend: string;
    description?: string;
    error?: string;
    class?: string;
    children: Snippet;
  }
  let { legend, description, error, class: className, children }: Props = $props();
  const id = $props.id();
  const describedBy = $derived(
    [description && `${id}-help`, error && `${id}-error`].filter(Boolean).join(' ') || undefined,
  );
</script>

<fieldset
  class={cn('field m-0 grid min-w-0 gap-2 border-0 p-0', className)}
  aria-describedby={describedBy}
  data-invalid={error ? true : undefined}
>
  <legend class="mb-1 p-0 text-sm font-medium">{legend}</legend>
  {#if description}<p id="{id}-help" class="text-muted-foreground m-0 text-sm">{description}</p>{/if}
  {@render children()}
  {#if error}<p id="{id}-error" class="text-destructive m-0 text-sm font-medium">{error}</p>{/if}
</fieldset>
