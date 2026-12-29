<script lang="ts">
  import { Link, router } from '@inertiajs/svelte';
  import { untrack } from 'svelte';
  import { stateName } from '../lib/states';
  import Title from '../lib/Title.svelte';
  import type { NodeSummary, State } from '../lib/types';

  interface Item extends NodeSummary {
    /** State of a newer version that is waiting. */
    draft: State | null;
    /** The newest version, which the list was made from. */
    revision: number;
    canEdit: boolean;
    canDelete: boolean;
    /** When the next scheduled change is due, in seconds since 1970. */
    scheduled: number | null;
    transitions: { state: State; label: string }[];
  }
  interface Report {
    done: number;
    action: string;
    refused: { id: number; title: string; reason: string }[];
  }
  /**
   * `state`, `q` and `type` are what the list is limited to, if anything.
   * `states` and `types` are all that exist.
   */
  interface Props {
    nodes: Item[];
    state: State | null;
    states: { id: State; label: string }[];
    q: string | null;
    type: string | null;
    types: { id: string; label: string }[];
    total: number;
    page: number;
    pages: number;
    report: Report | null;
    notice: string | null;
    errors?: { form?: string };
  }
  let {
    nodes,
    state: current,
    states,
    q,
    type: currentType,
    types,
    total,
    page,
    pages,
    report,
    notice,
    errors
  }: Props = $props();
  const label = (id: State) => states.find((known) => known.id === id)?.label ?? stateName(id);

  let search = $state(untrack(() => q ?? ''));
  let kind = $state(untrack(() => currentType ?? ''));
  let selected = $state<number[]>([]);

  function address(extra: Record<string, string | number | null>) {
    const params = new URLSearchParams();
    const all = { state: current, q, type: currentType, ...extra };
    for (const [key, value] of Object.entries(all)) {
      if (value !== null && value !== '' && value !== undefined) params.set(key, String(value));
    }
    const text = params.toString();
    return text ? `/admin/content?${text}` : '/admin/content';
  }

  function filter(event: SubmitEvent) {
    event.preventDefault();
    router.get(address({ q: search.trim(), type: kind, page: null }));
  }

  const chosen = $derived(nodes.filter((node) => selected.includes(node.id as number)));
  /** The changes that every chosen item can have. */
  const common = $derived(
    chosen.length
      ? chosen[0].transitions.filter((first) =>
          chosen.every((node) => node.transitions.some((one) => one.state === first.state))
        )
      : []
  );
  const allChosen = $derived(nodes.length > 0 && selected.length === nodes.length);

  function toggleAll() {
    selected = allChosen ? [] : nodes.map((node) => node.id as number);
  }

  function items() {
    return chosen.map((node) => ({ id: node.id, revision: node.revision }));
  }

  function change(newState: State) {
    router.post(
      '/admin/content/bulk',
      { action: 'transition', state: newState, items: items() } as any,
      { onSuccess: () => (selected = []) }
    );
  }

  function remove() {
    if (confirm(`Delete ${chosen.length} ${chosen.length === 1 ? 'item' : 'items'} for good?`)) {
      router.post('/admin/content/bulk', { action: 'delete', items: items() } as any, {
        onSuccess: () => (selected = [])
      });
    }
  }
</script>

<Title text="Content" />

{#if notice}<p class="moderation" role="status">{notice}</p>{/if}

<div class="row">
  <h1>Content</h1>
  <span class="spacer"></span>
  <Link href="/node/add" class="button">Add content</Link>
</div>

{#if report}
  <div class="card" role="status">
    <p>
      {report.done}
      {report.done === 1 ? 'item was' : 'items were'}
      {report.action}.
    </p>
    {#if report.refused.length}
      <p>{report.refused.length === 1 ? '1 item was' : `${report.refused.length} items were`} left as {report.refused.length === 1 ? 'it was' : 'they were'}:</p>
      <ul>
        {#each report.refused as item (item.id)}
          <li><strong>{item.title || `Item ${item.id}`}</strong>: {item.reason}</li>
        {/each}
      </ul>
    {/if}
  </div>
{/if}
{#if errors?.form}<p class="error" role="alert">{errors.form}</p>{/if}

<form class="row filters" role="search" onsubmit={filter}>
  <label>
    Title
    <input type="search" bind:value={search} />
  </label>
  <label>
    Type
    <select bind:value={kind}>
      <option value="">All types</option>
      {#each types as known (known.id)}
        <option value={known.id}>{known.label}</option>
      {/each}
    </select>
  </label>
  <button>Search</button>
</form>
<nav class="row" aria-label="Show">
  <Link href={address({ state: null, page: null })} aria-current={current ? undefined : 'page'}>
    All
  </Link>
  {#each states as known (known.id)}
    {#if known.id !== 'published'}
      <Link
        href={address({ state: known.id, page: null })}
        aria-current={current === known.id ? 'page' : undefined}
      >
        {known.label}
      </Link>
    {/if}
  {/each}
</nav>
<p class="muted">{total} {total === 1 ? 'item' : 'items'}</p>

{#if chosen.length}
  <div class="row" role="group" aria-label="Actions for the chosen items">
    <span>{chosen.length} chosen</span>
    {#each common as one (one.state)}
      <button class="secondary" onclick={() => change(one.state)}>
        Move to {one.label}
      </button>
    {/each}
    {#if chosen.every((node) => node.canDelete)}
      <button class="danger" onclick={remove}>Delete</button>
    {/if}
  </div>
{/if}

{#if nodes.length}
  <div class="scroll">
    <table class="stacked">
      <thead>
        <tr>
          <th>
            <input
              type="checkbox"
              aria-label="Choose all on this page"
              checked={allChosen}
              onchange={toggleAll}
            />
          </th>
          <th>Title</th><th>Status</th><th>Scheduled</th><th></th>
        </tr>
      </thead>
      <tbody>
        {#each nodes as node (node.id)}
          <tr>
            <td>
              <input
                type="checkbox"
                aria-label={`Choose ${node.title}`}
                value={node.id}
                bind:group={selected}
              />
            </td>
            <td>
              <Link href={node.draft ? `/node/${node.id}/draft` : node.url}>{node.title}</Link>
              <br /><span class="muted">{node.type}</span>
            </td>
            <td data-label="Status">
              {label(node.state)}{node.draft
                ? `, newer version: ${label(node.draft).toLowerCase()}`
                : ''}
            </td>
            <td data-label="Scheduled" class:none={!node.scheduled}>
              {#if node.scheduled}
                <Link href={`/node/${node.id}/schedule`}>
                  {new Date(node.scheduled * 1000).toLocaleString()}
                </Link>
              {/if}
            </td>
            <td>{#if node.canEdit}<Link href={`/node/${node.id}/edit`}>Edit</Link>{/if}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
  {#if pages > 1}
    <nav class="pager" aria-label="Pages">
      {#if page > 1}<Link href={address({ page: page - 1 })}>Previous</Link>{/if}
      <span>Page {page} of {pages}</span>
      {#if page < pages}<Link href={address({ page: page + 1 })}>Next</Link>{/if}
    </nav>
  {/if}
{:else}
  <p class="muted">
    {#if q || currentType || current}
      Nothing matches. Try a different search or filter.
    {:else}
      There is no content you can edit yet.
    {/if}
  </p>
{/if}

<style>
  /* Labels above their boxes, and the button level with the boxes. */
  .filters {
    align-items: flex-end;
  }
  .filters label {
    display: flex;
    flex-direction: column;
  }
</style>
