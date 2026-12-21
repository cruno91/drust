<script lang="ts">
  import { Link } from '@inertiajs/svelte';
  import { formatDay } from './date';
  import Moment from './Moment.svelte';
  import type { Cell } from './views';
  import ViewCell from './ViewCell.svelte';

  let { cell }: { cell: Cell } = $props();
</script>

{#if cell.kind === 'text'}
  {cell.text}
{:else if cell.kind === 'link'}
  <Link href={cell.url}>{cell.text}</Link>
{:else if cell.kind === 'url'}
  <!-- Not a page of this site, so the browser opens it itself. -->
  <a href={cell.url} rel={cell.url.startsWith('/') ? undefined : 'noopener'}>{cell.text}</a>
{:else if cell.kind === 'image'}
  <img src={cell.src} alt={cell.alt} width="75" loading="lazy" />
{:else if cell.kind === 'date'}
  {formatDay(cell.value)}
{:else if cell.kind === 'date_time'}
  <Moment value={cell.value} />
{:else if cell.kind === 'list'}
  {#each cell.cells as part, index}{#if index > 0}, {/if}<ViewCell cell={part} />{/each}
{/if}
