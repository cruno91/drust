<script lang="ts">
  interface Item {
    id: number;
    title: string;
  }
  /** `known` has the title of the content chosen before. */
  let { value = $bindable(), known }: { value: number | null; known: Item[] } = $props();

  let picked = $state<Item>();
  let text = $state('');
  let results = $state<Item[]>([]);
  const current = $derived([picked, ...known].find((item) => item?.id === value));

  $effect(() => {
    const query = new URLSearchParams({ text });
    if (current) return;
    const request = new AbortController();
    const timer = setTimeout(async () => {
      try {
        const response = await fetch(`/admin/content-search?${query}`, { signal: request.signal });
        results = response.ok ? await response.json() : [];
      } catch {
        if (!request.signal.aborted) results = [];
      }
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

{#if current}
  <div class="row">
    <span>{current.title}</span>
    <button type="button" class="plain" onclick={() => (value = null)}>Change</button>
  </div>
{:else}
  <input
    type="search"
    aria-label="Search content"
    placeholder="Search by title"
    bind:value={text}
    onkeydown={(event) => event.key === 'Enter' && event.preventDefault()}
  />
  <div class="row">
    {#each results.slice(0, 8) as item (item.id)}
      <button type="button" class="plain" onclick={() => pick(item)}>{item.title}</button>
    {:else}
      <span class="muted">No content found.</span>
    {/each}
  </div>
{/if}
