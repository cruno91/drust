<script lang="ts">
  import { Link, router } from '@inertiajs/svelte';
  import SearchIcon from '@lucide/svelte/icons/search';
  import SearchX from '@lucide/svelte/icons/search-x';
  import { Button, buttonVariants } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import { NativeSelect, NativeSelectOption } from '$lib/components/ui/native-select';
  import { EmptyState, Field, PageHeader, Pager } from '$lib/ui';
  import { formatDate } from '../lib/date';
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

  const labelOf = (id: string) => types.find((option) => option.id === id)?.label ?? id;

  /** What the search found, read out when it changes. */
  const summary = $derived(
    !searched || nothing_to_search
      ? ''
      : total === 0
        ? `Nothing found for “${q}”.`
        : `${total === 1 ? '1 result' : `${total} results`} for “${q}”${type ? ` in ${labelOf(type)}` : ''}.`,
  );

  // An ordinary form, so that it works before the script has loaded too.
  function search(event: SubmitEvent) {
    event.preventDefault();
    const form = new FormData(event.currentTarget as HTMLFormElement);
    const kind = String(form.get('type') ?? '');
    router.get('/search', { q: String(form.get('q') ?? ''), ...(kind ? { type: kind } : {}) });
  }

  function pageUrl(number: number) {
    const query = new URLSearchParams({ q });
    if (type) query.set('type', type);
    query.set('page', String(number));
    return `/search?${query}`;
  }
</script>

<PageHeader title="Search" documentTitle={q ? `Search: ${q}` : 'Search'} />

<form
  method="get"
  action="/search"
  onsubmit={search}
  role="search"
  class="bg-card text-card-foreground mb-6 grid max-w-none items-end gap-4 rounded-xl border p-4 shadow-xs sm:p-5"
  class:sm:grid-cols-[minmax(0,1fr)_12rem_auto]={types.length > 1}
  class:sm:grid-cols-[minmax(0,1fr)_auto]={types.length <= 1}
>
  <Field label="Words to look for">
    {#snippet children(props)}
      <Input {...props} type="search" name="q" value={q} enterkeyhint="search" class="h-10" />
    {/snippet}
  </Field>
  {#if types.length > 1}
    <Field label="Type of content">
      {#snippet children(props)}
        <NativeSelect {...props} name="type" value={type ?? ''} class="w-full [&_select]:h-10">
          <NativeSelectOption value="">All</NativeSelectOption>
          {#each types as option (option.id)}
            <NativeSelectOption value={option.id}>{option.label}</NativeSelectOption>
          {/each}
        </NativeSelect>
      {/snippet}
    </Field>
  {/if}
  <Button type="submit" size="lg" class="px-4"><SearchIcon aria-hidden="true" />Search</Button>
</form>

<!-- Always there, so that screen readers notice when its words change. -->
<p role="status" class="text-muted-foreground mt-0 mb-4 text-sm" class:sr-only={!summary || total === 0}>{summary}</p>

{#if searched}
  {#if nothing_to_search}
    <EmptyState
      icon={SearchX}
      title="There is nothing to look for."
      description="These words are too common, or only signs, so there is nothing to look for. Try other words."
    />
  {:else if total === 0}
    <EmptyState
      icon={SearchX}
      title={`Nothing found for “${q}”.`}
      description="Check the spelling, or try fewer or more general words."
    >
      {#if type}
        <Link href={`/search?${new URLSearchParams({ q })}`} data-slot="button" class={buttonVariants({ variant: 'outline' })}
          >Search all types of content</Link
        >
      {/if}
      <Link href="/" data-slot="button" class={buttonVariants({ variant: 'ghost' })}>Go to the front page</Link>
    </EmptyState>
  {:else}
    <ol class="m-0 grid list-none divide-y p-0">
      {#each results as result (result.id)}
        <li class="group relative py-5">
          <article class="grid gap-1.5">
            <h2 class="m-0 text-lg leading-snug sm:text-xl">
              <Link
                href={result.url}
                class="text-foreground decoration-primary no-underline decoration-2 underline-offset-4 group-hover:underline after:absolute after:inset-0"
                >{result.title}</Link
              >
            </h2>
            {#if result.snippet}
              <!-- eslint-disable-next-line svelte/no-at-html-tags -->
              <p class="m-0 max-w-prose [&_mark]:bg-warning/20 [&_mark]:text-foreground [&_mark]:rounded-sm [&_mark]:px-0.5 [&_mark]:font-medium">
                {@html result.snippet}
              </p>
            {/if}
            <p class="text-muted-foreground m-0 flex flex-wrap items-center gap-x-2 text-sm">
              <span>{labelOf(result.type)}</span>
              <span aria-hidden="true">·</span>
              <time datetime={new Date(result.created * 1000).toISOString()}>{formatDate(result.created)}</time>
            </p>
          </article>
        </li>
      {/each}
    </ol>
    <Pager {page} {pages} href={pageUrl} />
  {/if}
{/if}
