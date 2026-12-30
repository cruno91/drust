<script lang="ts">
  import { Link } from '@inertiajs/svelte';
  import { cn } from '$lib/utils';
  import { formatDay } from './date';
  import Moment from './Moment.svelte';
  import type { Cell } from './views';
  import ViewCell from './ViewCell.svelte';

  /** One value of one result of a view. `large` gives images more room, as in a list of cards. */
  let { cell, large = false }: { cell: Cell; large?: boolean } = $props();
</script>

{#if cell.kind === 'text'}
  {cell.text}
{:else if cell.kind === 'link'}
  <Link href={cell.url}>{cell.text}</Link>
{:else if cell.kind === 'url'}
  <!-- Not a page of this site, so the browser opens it itself. -->
  <a href={cell.url} rel={cell.url.startsWith('/') ? undefined : 'noopener'}>{cell.text}</a>
{:else if cell.kind === 'image'}
  <img
    src={cell.src}
    alt={cell.alt}
    width={large ? 320 : 75}
    loading="lazy"
    class={cn('bg-muted block h-auto max-w-full rounded-md object-cover', large && 'aspect-[4/3] w-full')}
  />
{:else if cell.kind === 'date'}
  <time datetime={cell.value}>{formatDay(cell.value)}</time>
{:else if cell.kind === 'date_time'}
  <Moment value={cell.value} />
{:else if cell.kind === 'list'}
  {#each cell.cells as part, index}{#if index > 0}, {/if}<ViewCell cell={part} {large} />{/each}
{/if}
