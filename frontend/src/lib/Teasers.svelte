<script lang="ts">
  import { Link } from '@inertiajs/svelte';
  import Newspaper from '@lucide/svelte/icons/newspaper';
  import type { Snippet } from 'svelte';
  import { Badge } from '$lib/components/ui/badge';
  import { EmptyState } from '$lib/ui';
  import { formatDate } from './date';
  import { stateName } from './states';
  import type { NodeSummary } from './types';

  /** Content as a list of titles with their dates, newest or best first. */
  interface Props {
    nodes: NodeSummary[];
    /** What to say when there is nothing to list. */
    emptyTitle?: string;
    emptyDescription?: string;
    /** Links under the empty message, such as one that clears filters. */
    emptyActions?: Snippet;
  }
  let {
    nodes,
    emptyTitle = 'Nothing has been published yet.',
    emptyDescription = 'When there is something to read, it is listed here.',
    emptyActions,
  }: Props = $props();

  /** The machine name of a type, as words: `basic_page` becomes "Basic page". */
  const typeName = (type: string) => stateName(type);
  const isoDate = (seconds: number) => new Date(seconds * 1000).toISOString();
</script>

{#if nodes.length}
  <ul class="m-0 grid list-none divide-y p-0" data-teasers>
    {#each nodes as node (node.id)}
      <li class="group relative py-5">
        <article class="grid gap-1.5">
          <h2 class="m-0 text-xl leading-snug sm:text-2xl">
            <!-- The link covers the whole item, so that all of it can be clicked. -->
            <Link
              href={node.url}
              class="text-foreground decoration-primary no-underline decoration-2 underline-offset-4 group-hover:underline after:absolute after:inset-0"
              >{node.title}</Link
            >
          </h2>
          <p class="text-muted-foreground m-0 flex flex-wrap items-center gap-x-2 gap-y-1 text-sm">
            <time datetime={isoDate(node.created)}>{formatDate(node.created)}</time>
            <span aria-hidden="true">·</span>
            <span>{typeName(node.type)}</span>
            {#if !node.published}<Badge variant="secondary">{stateName(node.state)}</Badge>{/if}
          </p>
        </article>
      </li>
    {/each}
  </ul>
{:else}
  <EmptyState icon={Newspaper} title={emptyTitle} description={emptyDescription} children={emptyActions} />
{/if}
