<script lang="ts">
  import { Link, router } from '@inertiajs/svelte';
  import Field from '../lib/Field.svelte';
  import Title from '../lib/Title.svelte';
  import type { NodeSummary } from '../lib/types';

  interface Result extends NodeSummary {
    /** Escaped by the server, with the words found in <mark>. */
    snippet: string;
  }
  interface Props {
    q: string;
    type: string | null;
    types: { id: string; label: string }[];
    searched: boolean;
    nothing_to_search: boolean;
    results: Result[];
    total: number;
    page: number;
    pages: number;
  }
  let { q, type, types, searched, nothing_to_search, results, total, page, pages }: Props = $props();

  let text = $state('');
  let kind = $state('');
  $effect(() => {
    text = q;
    kind = type ?? '';
  });

  const labelOf = (id: string) => types.find((option) => option.id === id)?.label ?? id;

  function search(event: SubmitEvent) {
    event.preventDefault();
    router.get('/search', { q: text, ...(kind ? { type: kind } : {}) });
  }

  function pageUrl(number: number) {
    const query = new URLSearchParams({ q });
    if (type) query.set('type', type);
    query.set('page', String(number));
    return `/search?${query}`;
  }
</script>

<Title text={q ? `Search: ${q}` : 'Search'} />

<h1>Search</h1>
<form onsubmit={search} role="search">
  <Field label="Words to look for">
    <input type="search" bind:value={text} />
  </Field>
  {#if types.length > 1}
    <Field label="Type of content">
      <select bind:value={kind}>
        <option value="">All</option>
        {#each types as option (option.id)}<option value={option.id}>{option.label}</option>{/each}
      </select>
    </Field>
  {/if}
  <button>Search</button>
</form>

{#if searched}
  <p class="muted" role="status">
    {nothing_to_search
      ? 'These words are too common, or only signs, so there is nothing to look for. Try other words.'
      : total === 0 ? 'Nothing found.' : total === 1 ? '1 result.' : `${total} results.`}
  </p>
  {#each results as result (result.id)}
    <article class="teaser">
      <h2><Link href={result.url}>{result.title}</Link></h2>
      {#if result.snippet}
        <!-- eslint-disable-next-line svelte/no-at-html-tags -->
        <p>{@html result.snippet}</p>
      {/if}
      <p class="muted">{labelOf(result.type)}</p>
    </article>
  {/each}
  {#if pages > 1}
    <nav class="pager" aria-label="Pages">
      {#if page > 1}<Link href={pageUrl(page - 1)}>Previous</Link>{/if}
      <span>Page {page} of {pages}</span>
      {#if page < pages}<Link href={pageUrl(page + 1)}>Next</Link>{/if}
    </nav>
  {/if}
{/if}
