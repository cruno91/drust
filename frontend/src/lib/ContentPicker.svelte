<script lang="ts">
  import FileText from '@lucide/svelte/icons/file-text';
  import Search from '@lucide/svelte/icons/search';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';

  interface Item {
    id: number;
    title: string;
  }
  /** `known` has the title of the content chosen before. */
  let {
    value = $bindable(),
    known,
    label = 'Search content',
    types = [],
  }: {
    value: number | null;
    known: Item[];
    /** Names the search box, such as the label of the field. */
    label?: string;
    /** Content types to look in. Empty means any. */
    types?: string[];
  } = $props();

  let picked = $state<Item>();
  let text = $state('');
  let results = $state<Item[]>([]);
  let searched = $state(false);
  const current = $derived([picked, ...known].find((item) => item?.id === value));
  // Something is chosen, but the editor may not view it. It is kept as it is.
  const hidden = $derived(value !== null && !current);
  const shown = $derived(results.slice(0, 8));

  $effect(() => {
    const query = new URLSearchParams({ text, types: types.join(',') });
    if (current || hidden) return;
    const request = new AbortController();
    const timer = setTimeout(async () => {
      try {
        const response = await fetch(`/admin/content-search?${query}`, { signal: request.signal });
        results = response.ok ? await response.json() : [];
      } catch {
        if (!request.signal.aborted) results = [];
      }
      searched = true;
    }, 200);
    return () => {
      clearTimeout(timer);
      request.abort();
    };
  });

  function pick(item: Item) {
    picked = item;
    value = item.id;
  }
</script>

{#if current || hidden}
  <div class="bg-muted/40 flex min-h-11 items-center gap-3 rounded-md border px-3 py-1.5">
    <FileText class="text-muted-foreground size-4 shrink-0" aria-hidden="true" />
    {#if current}
      <span class="min-w-0 flex-1 font-medium">{current.title}</span>
    {:else}
      <span class="text-muted-foreground min-w-0 flex-1">Content you cannot see</span>
    {/if}
    <Button variant="outline" size="sm" onclick={() => (value = null)}>
      Change<span class="sr-only"> {label.replace(/^Search /, '')}</span>
    </Button>
  </div>
{:else}
  <div class="grid gap-2">
    <div class="relative">
      <Search
        class="text-muted-foreground pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2"
        aria-hidden="true"
      />
      <Input
        type="search"
        aria-label={label}
        placeholder="Search by title"
        class="pl-8"
        bind:value={text}
        onkeydown={(event) => event.key === 'Enter' && event.preventDefault()}
      />
    </div>
    <p class="sr-only" role="status">
      {#if searched}{shown.length === 1 ? '1 result' : `${shown.length} results`}{/if}
    </p>
    {#if shown.length}
      <ul class="m-0 flex list-none flex-wrap gap-2 p-0" aria-label="Results">
        {#each shown as item (item.id)}
          <li>
            <Button variant="outline" size="sm" class="h-auto min-h-8 py-1 whitespace-normal" onclick={() => pick(item)}>
              {item.title}
            </Button>
          </li>
        {/each}
      </ul>
    {:else if searched}
      <p class="text-muted-foreground m-0 text-sm">No content found.</p>
    {/if}
  </div>
{/if}
