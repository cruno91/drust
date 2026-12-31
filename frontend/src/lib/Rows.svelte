<script lang="ts">
  import ListX from '@lucide/svelte/icons/list-x';
  import { EmptyState, TableCard } from '$lib/ui';
  import ViewCell from './ViewCell.svelte';
  import type { Cell, Row } from './views';

  /**
   * The results of a view as a list of cards or as a table. On a phone, each
   * row of a table becomes a small block, with the column's heading by each value.
   */
  interface Props {
    display: 'list' | 'table';
    headings: string[];
    rows: Row[];
    grouped: boolean;
    /** Names the tables for screen readers, such as the view's label. */
    caption?: string;
    /** The level of the group headings: 3 when the results are under a heading of their own. */
    level?: 2 | 3;
    emptyTitle?: string;
    emptyDescription?: string;
  }
  let {
    display,
    headings,
    rows,
    grouped,
    caption = 'Results',
    level = 2,
    emptyTitle = 'Nothing has been published yet.',
    emptyDescription = 'When there is something to show, it is listed here.',
  }: Props = $props();

  /** Results with the same heading next to each other belong together. */
  const groups = $derived(
    rows.reduce<{ heading: Cell | null; rows: Row[] }[]>((groups, row) => {
      const last = groups.at(-1);
      if (last && JSON.stringify(last.heading) === JSON.stringify(row.group)) last.rows.push(row);
      else groups.push({ heading: row.group, rows: [row] });
      return groups;
    }, []),
  );

  /** A cell as plain words, for a table's caption. */
  function words(cell: Cell | null): string {
    if (!cell) return 'Other';
    switch (cell.kind) {
      case 'text':
      case 'link':
      case 'url':
        return cell.text;
      case 'image':
        return cell.alt || 'Image';
      case 'date':
      case 'date_time':
        return cell.value;
      case 'list':
        return cell.cells.map(words).join(', ');
      default:
        return 'Other';
    }
  }
  const shown = (cell: Cell | null) => !!cell && cell.kind !== 'empty';
</script>

{#snippet results(group: { heading: Cell | null; rows: Row[] })}
  {#if display === 'table'}
    <TableCard
      caption={grouped ? `${caption}: ${shown(group.heading) ? words(group.heading) : 'Other'}` : caption}
      hideCaption
      stacked
    >
      <thead>
        <tr class="bg-muted/50">
          {#each headings as heading, index (index)}
            <th scope="col" class="text-muted-foreground px-4 py-3 text-left font-medium whitespace-nowrap"
              >{heading}</th
            >
          {/each}
        </tr>
      </thead>
      <tbody>
        {#each group.rows as row (row.node)}
          <tr class="hover:bg-muted/30 border-b last:border-b-0 max-[32rem]:py-2">
            {#each row.cells as cell, index (index)}
              {#if index === 0}
                <th scope="row" data-label={headings[index]} class="px-4 py-3 text-left align-top font-medium max-[32rem]:py-1">
                  <ViewCell {cell} />
                </th>
              {:else}
                <td data-label={headings[index]} class="px-4 py-3 align-top max-[32rem]:py-1"><ViewCell {cell} /></td>
              {/if}
            {/each}
          </tr>
        {/each}
      </tbody>
    </TableCard>
  {:else}
    <ul class="m-0 grid list-none grid-cols-[repeat(auto-fill,minmax(min(100%,15rem),1fr))] gap-4 p-0">
      {#each group.rows as row (row.node)}
        <li class="bg-card text-card-foreground rounded-xl border p-4 shadow-xs">
          <dl class="m-0 grid gap-3">
            {#each row.cells as cell, index (index)}
              <div class="grid gap-0.5">
                <!-- The first value, usually the title, leads the card; its heading is only read out. -->
                <dt class={index === 0 ? 'sr-only' : 'text-muted-foreground text-xs font-medium tracking-wide uppercase'}>
                  {headings[index]}
                </dt>
                <dd class={index === 0 ? 'm-0 text-base font-semibold' : 'm-0 text-sm'}>
                  <ViewCell {cell} large />
                </dd>
              </div>
            {/each}
          </dl>
        </li>
      {/each}
    </ul>
  {/if}
{/snippet}

{#if !rows.length}
  <EmptyState icon={ListX} title={emptyTitle} description={emptyDescription} />
{:else if grouped}
  <div class="grid gap-10">
    {#each groups as group, index (index)}
      <section class="grid gap-4">
        <svelte:element this={`h${level}`} class="m-0 text-lg sm:text-xl">
          {#if shown(group.heading)}<ViewCell cell={group.heading!} />{:else}Other{/if}
        </svelte:element>
        {@render results(group)}
      </section>
    {/each}
  </div>
{:else}
  {@render results({ heading: null, rows })}
{/if}
