<script lang="ts" module>
  export interface Crumb {
    label: string;
    href?: string;
  }
</script>

<script lang="ts">
  import { Link } from '@inertiajs/svelte';
  import type { Snippet } from 'svelte';
  import Title from '$lib/Title.svelte';
  import { cn } from '$lib/utils';

  /**
   * The top of a page: where it is, its heading and what can be done on it.
   * The heading is where focus goes after moving to the page.
   */
  interface Props {
    title: string;
    /** For the browser tab, if it should differ from the heading. */
    documentTitle?: string;
    description?: string;
    /** The pages above this one, from the top. */
    breadcrumbs?: Crumb[];
    actions?: Snippet;
    class?: string;
    children?: Snippet;
  }
  let { title, documentTitle, description, breadcrumbs = [], actions, class: className, children }: Props =
    $props();
</script>

<Title text={documentTitle ?? title} />

<div class={cn('mb-6 grid gap-3', className)}>
  {#if breadcrumbs.length}
    <nav aria-label="Breadcrumb">
      <ol class="text-muted-foreground m-0 flex list-none flex-wrap items-center gap-1.5 p-0 text-sm">
        {#each breadcrumbs as crumb, index (index)}
          <li class="inline-flex items-center gap-1.5">
            {#if crumb.href}
              <Link
                href={crumb.href}
                data-slot="breadcrumb-link"
                class="hover:text-foreground underline-offset-3 hover:underline">{crumb.label}</Link
              >
            {:else}
              <span>{crumb.label}</span>
            {/if}
            <span aria-hidden="true">/</span>
          </li>
        {/each}
      </ol>
    </nav>
  {/if}
  <div class="flex flex-wrap items-start justify-between gap-x-6 gap-y-3">
    <div class="grid min-w-0 gap-1">
      <h1 tabindex="-1" data-route-focus class="m-0 text-2xl font-semibold tracking-tight sm:text-3xl">
        {title}
      </h1>
      {#if description}<p class="text-muted-foreground m-0 max-w-prose">{description}</p>{/if}
    </div>
    {#if actions}<div class="flex flex-wrap items-center gap-2">{@render actions()}</div>{/if}
  </div>
  {@render children?.()}
</div>
