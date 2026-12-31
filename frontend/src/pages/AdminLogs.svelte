<script lang="ts">
  import { router } from '@inertiajs/svelte';
  import ChevronLeft from '@lucide/svelte/icons/chevron-left';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import Logs from '@lucide/svelte/icons/logs';
  import Search from '@lucide/svelte/icons/search';
  import { untrack } from 'svelte';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Input } from '$lib/components/ui/input';
  import { NativeSelect, NativeSelectOption } from '$lib/components/ui/native-select';
  import { EmptyState, Field, PageHeader, TableCard } from '$lib/ui';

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

  const kinds: Record<string, { label: string; class: string }> = {
    ERROR: { label: 'Error', class: 'bg-destructive text-destructive-foreground' },
    WARN: { label: 'Warning', class: 'bg-warning text-warning-foreground' },
    INFO: { label: 'Action', class: 'bg-secondary text-secondary-foreground' },
  };
  const kindOf = (entry: Entry) => kinds[entry.level] ?? { label: entry.level, class: '' };
  const details = (entry: Entry) =>
    Object.entries(entry.fields)
      .map(([key, value]) => `${key}: ${value}`)
      .join(', ');
</script>

<PageHeader title="Log" description="Warnings, errors and important actions such as logins. Times are UTC." />

<Card.Root class="mb-6" size="sm">
  <Card.Content>
    <form role="search" aria-label="Filter the log" onsubmit={filter} class="flex flex-wrap items-end gap-3 max-w-none">
      <Field label="Kind" class="w-full sm:w-44">
        {#snippet children(props)}
          <NativeSelect {...props} bind:value={chosenLevel} class="w-full">
            <NativeSelectOption value="">All</NativeSelectOption>
            <NativeSelectOption value="error">Errors</NativeSelectOption>
            <NativeSelectOption value="warn">Warnings</NativeSelectOption>
            <NativeSelectOption value="info">Actions</NativeSelectOption>
          </NativeSelect>
        {/snippet}
      </Field>
      <Field label="Search" class="min-w-0 flex-1 basis-56">
        {#snippet children(props)}<Input {...props} type="search" bind:value={words} />{/snippet}
      </Field>
      <Button type="submit" variant="secondary"><Search aria-hidden="true" />Filter</Button>
    </form>
  </Card.Content>
</Card.Root>

{#if entries.length === 0}
  <EmptyState
    icon={Logs}
    title={level || search ? 'Nothing in the log matches.' : 'Nothing has been logged.'}
    description={level || search ? 'Try another kind, or fewer words.' : undefined}
  />
{:else}
  <TableCard caption="Log entries, newest first" hideCaption stacked>
    <thead>
      <tr>
        <th scope="col">Kind</th>
        <th scope="col">Time</th>
        <th scope="col">Message</th>
      </tr>
    </thead>
    <tbody>
      {#each entries as entry (entry.id)}
        {const kind = $derived(kindOf(entry))}
        <tr>
          <!-- On a phone the kind and the time share a line, and need no labels. -->
          <td class="max-[32rem]:inline-block max-[32rem]:pt-2"><Badge class={kind.class}>{kind.label}</Badge></td>
          <td class="whitespace-nowrap tabular-nums max-[32rem]:inline-block max-[32rem]:pt-2 max-[32rem]:text-xs">
            {entry.at}
          </td>
          <td class="max-[32rem]:pb-2">
            <span class="block">{entry.message}</span>
            {#if Object.keys(entry.fields).length > 0}
              <span class="text-muted-foreground block text-xs break-all">{details(entry)}</span>
            {/if}
          </td>
        </tr>
      {/each}
    </tbody>
  </TableCard>
{/if}

{#if page > 1 || more}
  <nav aria-label="Pages of the log" class="mt-6 flex flex-wrap items-center gap-2">
    {#if page > 1}
      <Button variant="ghost" onclick={() => go(page - 1)}><ChevronLeft aria-hidden="true" />Newer</Button>
    {/if}
    <span class="text-muted-foreground text-sm">Page {page}</span>
    {#if more}
      <Button variant="ghost" onclick={() => go(page + 1)}>Older<ChevronRight aria-hidden="true" /></Button>
    {/if}
  </nav>
{/if}
