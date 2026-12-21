<script lang="ts">
  import ViewCell from './ViewCell.svelte';
  import type { Cell, Row } from './views';

  interface Props {
    display: 'list' | 'table';
    headings: string[];
    rows: Row[];
    grouped: boolean;
  }
  let { display, headings, rows, grouped }: Props = $props();

  /** Results with the same heading next to each other belong together. */
  const groups = $derived(
    rows.reduce<{ heading: Cell | null; rows: Row[] }[]>((groups, row) => {
      const last = groups.at(-1);
      if (last && JSON.stringify(last.heading) === JSON.stringify(row.group)) last.rows.push(row);
      else groups.push({ heading: row.group, rows: [row] });
      return groups;
    }, []),
  );
</script>

{#each groups as group}
  {#if grouped}<h2>
      {#if group.heading && group.heading.kind !== 'empty'}<ViewCell cell={group.heading} />{:else}Other{/if}
    </h2>{/if}
  {#if display === 'table'}
    <div class="scroll">
      <table>
        <thead>
          <tr>{#each headings as heading}<th scope="col">{heading}</th>{/each}</tr>
        </thead>
        <tbody>
          {#each group.rows as row (row.node)}
            <tr>
              {#each row.cells as cell}<td><ViewCell {cell} /></td>{/each}
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {:else}
    <ul class="plain">
      {#each group.rows as row (row.node)}
        <li>
          {#each row.cells as cell, index}
            <span><span class="muted">{headings[index]}:</span> <ViewCell {cell} /></span>{' '}
          {/each}
        </li>
      {/each}
    </ul>
  {/if}
{:else}
  <p class="muted">Nothing has been published yet.</p>
{/each}
