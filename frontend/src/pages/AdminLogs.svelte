<script lang="ts">
  import { untrack } from 'svelte';
  import Title from '../lib/Title.svelte';
  import { router } from '@inertiajs/svelte';
  import Field from '../lib/Field.svelte';

  interface Entry {
    id: number;
    at: string;
    level: string;
    target: string;
    message: string;
    fields: Record<string, unknown>;
  }
  interface Props {
    entries: Entry[];
    level: string | null;
    search: string | null;
    page: number;
    more: boolean;
  }
  let { entries, level, search, page, more }: Props = $props();
  let chosenLevel = $state(untrack(() => level ?? ''));
  let words = $state(untrack(() => search ?? ''));

  function go(number: number) {
    const query: Record<string, string | number> = {};
    if (chosenLevel) query.level = chosenLevel;
    if (words.trim()) query.search = words.trim();
    if (number > 1) query.page = number;
    router.get('/admin/reports/logs', query, { preserveState: true });
  }

  function filter(event: SubmitEvent) {
    event.preventDefault();
    go(1);
  }
</script>

<Title text="Log" />

<h1>Log</h1>
<p class="muted">Warnings, errors and important actions such as logins. Times are UTC.</p>

<form class="row" onsubmit={filter}>
  <Field label="Kind">
    <select bind:value={chosenLevel}>
      <option value="">All</option>
      <option value="error">Errors</option>
      <option value="warn">Warnings</option>
      <option value="info">Actions</option>
    </select>
  </Field>
  <Field label="Search">
    <input type="search" bind:value={words} />
  </Field>
  <button type="submit">Filter</button>
</form>

{#if entries.length === 0}
  <p class="muted">Nothing has been logged.</p>
{:else}
  <div class="scroll">
    <table>
      <thead>
        <tr><th>Time</th><th>Kind</th><th>Message</th></tr>
      </thead>
      <tbody>
        {#each entries as entry (entry.id)}
          <tr>
            <td>{entry.at}</td>
            <td>{entry.level === 'INFO' ? 'Action' : entry.level === 'WARN' ? 'Warning' : 'Error'}</td>
            <td>
              {entry.message}
              {#if Object.keys(entry.fields).length > 0}
                <span class="muted">
                  {Object.entries(entry.fields)
                    .map(([key, value]) => `${key}: ${value}`)
                    .join(', ')}
                </span>
              {/if}
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
{/if}

<div class="row">
  {#if page > 1}<button class="secondary" onclick={() => go(page - 1)}>Newer</button>{/if}
  {#if more}<button class="secondary" onclick={() => go(page + 1)}>Older</button>{/if}
</div>
