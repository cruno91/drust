<script lang="ts">
  import CircleAlert from '@lucide/svelte/icons/circle-exclamation-point';
  import CircleCheck from '@lucide/svelte/icons/circle-check';
  import Info from '@lucide/svelte/icons/info';
  import TriangleAlert from '@lucide/svelte/icons/triangle-exclamation-point';
  import X from '@lucide/svelte/icons/x';
  import type { Snippet } from 'svelte';
  import { cn } from '$lib/utils';

  /**
   * A message about the page. Errors interrupt screen readers (`role="alert"`),
   * everything else waits its turn (`role="status"`). Messages never disappear
   * by themselves; `dismissible` adds a button that hides one.
   */
  interface Props {
    variant?: 'info' | 'success' | 'warning' | 'error';
    title?: string;
    dismissible?: boolean;
    class?: string;
    children?: Snippet;
  }
  let { variant = 'info', title, dismissible = false, class: className, children }: Props = $props();
  let hidden = $state(false);

  const icons = { info: Info, success: CircleCheck, warning: TriangleAlert, error: CircleAlert };
  const Icon = $derived(icons[variant]);
  const tone = {
    info: 'border-border bg-card text-card-foreground [&>svg]:text-primary',
    success: 'border-success/50 bg-card text-card-foreground [&>svg]:text-success',
    warning: 'border-warning/60 bg-card text-card-foreground [&>svg]:text-warning',
    error: 'border-destructive/60 bg-card text-card-foreground [&>svg]:text-destructive',
  };
</script>

{#if !hidden}
  <div
    role={variant === 'error' ? 'alert' : 'status'}
    class={cn(
      'my-4 grid grid-cols-[auto_1fr_auto] items-start gap-x-3 rounded-lg border border-l-4 px-4 py-3 text-sm',
      tone[variant],
      className,
    )}
  >
    <Icon class="mt-0.5 size-4" aria-hidden="true" />
    <div class="grid gap-1 [&_p]:m-0">
      {#if title}<p class="font-semibold">{title}</p>{/if}
      {@render children?.()}
    </div>
    {#if dismissible}
      <button
        type="button"
        data-slot="notice-dismiss"
        class="hover:bg-accent -my-1 -mr-2 inline-flex size-8 items-center justify-center rounded-md"
        aria-label="Dismiss message"
        onclick={() => (hidden = true)}
      >
        <X class="size-4" aria-hidden="true" />
      </button>
    {/if}
  </div>
{/if}
