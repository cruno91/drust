<script lang="ts">
  import { Link } from '@inertiajs/svelte';
  import ChevronLeft from '@lucide/svelte/icons/chevron-left';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import { buttonVariants } from '$lib/components/ui/button';
  import { cn } from '$lib/utils';

  /** Links to the pages of a long list. Pages count from 1. */
  interface Props {
    page: number;
    pages: number;
    /** The address of a page. */
    href: (page: number) => string;
    label?: string;
    class?: string;
  }
  let { page, pages, href, label = 'Pages', class: className }: Props = $props();

  /** The pages to link to: the first, the last, and two either side of this one. */
  const shown = $derived.by(() => {
    const near = new Set([1, pages, page - 2, page - 1, page, page + 1, page + 2]);
    const list = [...near].filter((n) => n >= 1 && n <= pages).sort((a, b) => a - b);
    const withGaps: (number | null)[] = [];
    for (const n of list) {
      const last = withGaps.at(-1);
      if (typeof last === 'number' && n - last > 1) withGaps.push(null);
      withGaps.push(n);
    }
    return withGaps;
  });
  const link = buttonVariants({ variant: 'ghost', size: 'icon' });
</script>

{#if pages > 1}
  <nav aria-label={label} class={cn('pager mt-8', className)}>
    <ul class="m-0 flex list-none flex-wrap items-center gap-1 p-0">
      <li>
        {#if page > 1}
          <Link href={href(page - 1)} data-slot="button" class={buttonVariants({ variant: 'ghost' })} rel="prev">
            <ChevronLeft aria-hidden="true" />Previous
          </Link>
        {/if}
      </li>
      {#each shown as n, index (n ?? `gap-${index}`)}
        <li>
          {#if n === null}
            <span class="text-muted-foreground inline-flex size-9 items-center justify-center" aria-hidden="true">…</span>
          {:else if n === page}
            <span
              aria-current="page"
              class={cn(link, 'border-input bg-background font-semibold')}
              ><span class="sr-only">Page </span>{n}</span
            >
          {:else}
            <Link href={href(n)} data-slot="button" class={link}><span class="sr-only">Page </span>{n}</Link>
          {/if}
        </li>
      {/each}
      <li>
        {#if page < pages}
          <Link href={href(page + 1)} data-slot="button" class={buttonVariants({ variant: 'ghost' })} rel="next">
            Next<ChevronRight aria-hidden="true" />
          </Link>
        {/if}
      </li>
    </ul>
    <p class="text-muted-foreground mt-2 mb-0 text-sm">Page {page} of {pages}</p>
  </nav>
{/if}
