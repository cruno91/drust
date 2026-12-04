<script lang="ts">
  import { Link } from '@inertiajs/svelte';
  import type { BlockLink, Region, ShownBlock } from './blocks';

  let { blocks, region }: { blocks: ShownBlock[]; region: Region } = $props();
</script>

{#snippet list(links: BlockLink[])}
  <ul>
    {#each links as link}
      <li>
        {#if link.url.startsWith('/')}
          <Link href={link.url}>{link.label}</Link>
        {:else}
          <a href={link.url}>{link.label}</a>
        {/if}
        {#if link.children?.length}{@render list(link.children)}{/if}
      </li>
    {/each}
  </ul>
{/snippet}

{#each blocks.filter((block) => block.region === region) as { title, component, props }}
  <section class="block">
    {#if title}<h2>{title}</h2>{/if}
    {#if component === 'Menu'}
      <nav aria-label={title || 'Menu'}>{@render list(props.links ?? [])}</nav>
    {:else if component === 'View'}
      {@render list(props.links ?? [])}
      {#if props.more}<p><Link href={props.more}>More</Link></p>{/if}
    {:else if component === 'Text'}
      <!-- The server only sends HTML that it has cleaned. -->
      <div class="prose">{@html props.html}</div>
    {/if}
  </section>
{/each}
