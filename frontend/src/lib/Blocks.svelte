<script lang="ts">
  import { Link, page } from '@inertiajs/svelte';
  import ChevronDown from '@lucide/svelte/icons/chevron-down';
  import * as DropdownMenu from '$lib/components/ui/dropdown-menu';
  import { cn } from '$lib/utils';
  import type { BlockLink, Region, ShownBlock } from './blocks';

  /**
   * The blocks of one region. In the header, menus are a row of links, and
   * links with links under them open a small menu. Elsewhere, and with
   * `stacked` (as in a menu that slides in on phones), they are lists.
   */
  interface Props {
    blocks: ShownBlock[];
    region: Region;
    stacked?: boolean;
  }
  let { blocks, region, stacked = false }: Props = $props();

  const inline = $derived(region === 'header' && !stacked);
  const path = $derived(page.url.split(/[?#]/)[0]);
  const current = (url: string) => (url === path ? ('page' as const) : undefined);
  const local = (url: string) => url.startsWith('/');

  const rowLink =
    'text-foreground/80 hover:text-foreground hover:bg-muted aria-[current=page]:bg-muted aria-[current=page]:text-foreground inline-flex min-h-9 items-center rounded-md px-3 text-sm font-medium no-underline';
  const listLink =
    'hover:text-foreground aria-[current=page]:text-foreground inline-flex min-h-8 items-center py-1 no-underline hover:underline aria-[current=page]:font-semibold';
</script>

{#snippet anchor(link: BlockLink, className: string)}
  {#if local(link.url)}
    <Link href={link.url} class={className} aria-current={current(link.url)}>{link.label}</Link>
  {:else}
    <a href={link.url} class={className}>{link.label}</a>
  {/if}
{/snippet}

{#snippet list(links: BlockLink[], nested = false)}
  <ul class={cn('m-0 grid list-none p-0', nested && 'border-l pl-3')}>
    {#each links as link, index (index)}
      <li>
        {@render anchor(link, cn(listLink, region === 'footer' ? 'text-muted-foreground' : 'text-foreground/85'))}
        {#if link.children?.length}{@render list(link.children, true)}{/if}
      </li>
    {/each}
  </ul>
{/snippet}

{#snippet row(links: BlockLink[])}
  <ul class="m-0 flex list-none flex-wrap items-center gap-1 p-0">
    {#each links as link, index (index)}
      <li class="flex items-center">
        {@render anchor(link, rowLink)}
        {#if link.children?.length}
          <DropdownMenu.Root>
            <DropdownMenu.Trigger
              class="text-foreground/80 hover:bg-muted hover:text-foreground data-open:bg-muted -ml-1 inline-flex size-9 items-center justify-center rounded-md"
              aria-label={`More links under ${link.label}`}
            >
              <ChevronDown class="size-4" aria-hidden="true" />
            </DropdownMenu.Trigger>
            <DropdownMenu.Content align="start" class="min-w-48">
              {#each link.children as under, number (number)}
                <DropdownMenu.Item>
                  {#snippet child({ props })}
                    {#if local(under.url)}
                      <Link {...props} href={under.url} aria-current={current(under.url)}>{under.label}</Link>
                    {:else}
                      <a {...props} href={under.url}>{under.label}</a>
                    {/if}
                  {/snippet}
                </DropdownMenu.Item>
              {/each}
            </DropdownMenu.Content>
          </DropdownMenu.Root>
        {/if}
      </li>
    {/each}
  </ul>
{/snippet}

{#each blocks.filter((block) => block.region === region) as { title, component, props }, index (index)}
  <section
    class={cn(
      'block min-w-0',
      region === 'sidebar' && !stacked && 'bg-card text-card-foreground rounded-xl border p-5 shadow-xs',
      region === 'footer' && 'min-w-40',
    )}
    data-region={region}
  >
    {#if title}
      <!-- In a row of links the menu's name is only read out. -->
      <h2 class={inline ? 'sr-only' : 'mt-0 mb-2 font-sans text-sm font-semibold tracking-tight'}>{title}</h2>
    {/if}
    {#if component === 'Menu'}
      <nav aria-label={title || 'Menu'}>
        {#if inline}{@render row(props.links ?? [])}{:else}{@render list(props.links ?? [])}{/if}
      </nav>
    {:else if component === 'View'}
      {#if inline}{@render row(props.links ?? [])}{:else}{@render list(props.links ?? [])}{/if}
      {#if props.more}
        <p class="mt-2 mb-0"><Link href={props.more} class="text-sm font-medium">More{#if title}<span class="sr-only"> {title}</span>{/if}</Link></p>
      {/if}
    {:else if component === 'Text'}
      <!-- The server only sends HTML that it has cleaned. -->
      <!-- eslint-disable-next-line svelte/no-at-html-tags -->
      <div class={cn('prose prose-sm', region === 'footer' && 'text-muted-foreground')}>{@html props.html}</div>
    {/if}
  </section>
{/each}
