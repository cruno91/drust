<script lang="ts">
  import { Link, router } from '@inertiajs/svelte';
  import CalendarClock from '@lucide/svelte/icons/calendar-clock';
  import Ellipsis from '@lucide/svelte/icons/ellipsis';
  import FileText from '@lucide/svelte/icons/file-text';
  import Pencil from '@lucide/svelte/icons/pencil';
  import Plus from '@lucide/svelte/icons/plus';
  import Search from '@lucide/svelte/icons/search';
  import { untrack } from 'svelte';
  import { Badge } from '$lib/components/ui/badge';
  import { Button, buttonVariants } from '$lib/components/ui/button';
  import { Checkbox } from '$lib/components/ui/checkbox';
  import * as DropdownMenu from '$lib/components/ui/dropdown-menu';
  import { Input } from '$lib/components/ui/input';
  import { NativeSelect } from '$lib/components/ui/native-select';
  import { ConfirmDialog, EmptyState, Field, Notice, PageHeader, Pager, TableCard } from '$lib/ui';
  import { cn } from '$lib/utils';
  import { stateName } from '../lib/states';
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
    errors,
  }: Props = $props();
  const label = (id: State) => states.find((known) => known.id === id)?.label ?? stateName(id);
  const typeLabel = (id: string) => types.find((known) => known.id === id)?.label ?? id;
  const items = (count: number) => (count === 1 ? '1 item' : `${count} items`);

  let search = $state(untrack(() => q ?? ''));
  let kind = $state(untrack(() => currentType ?? ''));
  let status = $state(untrack(() => current ?? ''));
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
    router.get(address({ q: search.trim(), type: kind, state: status, page: null }));
  }

  const filtered = $derived(Boolean(q || currentType || current));
  const chosen = $derived(nodes.filter((node) => selected.includes(node.id as number)));
  /** The changes that every chosen item can have. */
  const common = $derived(
    chosen.length
      ? chosen[0].transitions.filter((first) =>
          chosen.every((node) => node.transitions.some((one) => one.state === first.state)),
        )
      : [],
  );
  const allChosen = $derived(nodes.length > 0 && chosen.length === nodes.length);
  const someChosen = $derived(chosen.length > 0 && !allChosen);

  function toggleAll(checked: boolean) {
    selected = checked ? nodes.map((node) => node.id as number) : [];
  }

  function toggle(id: number, checked: boolean) {
    selected = checked ? [...selected, id] : selected.filter((one) => one !== id);
  }

  function bulkItems() {
    return chosen.map((node) => ({ id: node.id, revision: node.revision }));
  }

  function change(newState: State) {
    router.post(
      '/admin/content/bulk',
      { action: 'transition', state: newState, items: bulkItems() } as never,
      { onSuccess: () => (selected = []) },
    );
  }

  function remove() {
    router.post('/admin/content/bulk', { action: 'delete', items: bulkItems() } as never, {
      onSuccess: () => (selected = []),
    });
  }

  const when = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' });
  const link = (node: Item) => (node.draft ? `/node/${node.id}/draft` : node.url);
</script>

<PageHeader title="Content" description="Everything on the site that you can edit or review.">
  {#snippet actions()}
    <Link href="/node/add" data-slot="button" class={buttonVariants()}>
      <Plus aria-hidden="true" />Add content
    </Link>
  {/snippet}
</PageHeader>

{#if notice}<Notice>{notice}</Notice>{/if}
{#if report}
  <Notice
    variant={report.refused.length ? 'warning' : 'success'}
    title={`${items(report.done)} ${report.done === 1 ? 'was' : 'were'} ${report.action}.`}
    dismissible
  >
    {#if report.refused.length}
      <p>
        {report.refused.length === 1 ? '1 item was' : `${report.refused.length} items were`} left as
        {report.refused.length === 1 ? 'it was' : 'they were'}:
      </p>
      <ul class="m-0 grid gap-1 pl-5">
        {#each report.refused as item (item.id)}
          <li><strong>{item.title || `Item ${item.id}`}</strong>: {item.reason}</li>
        {/each}
      </ul>
    {/if}
  </Notice>
{/if}
{#if errors?.form}<Notice variant="error">{errors.form}</Notice>{/if}

<form
  role="search"
  aria-label="Filter the content"
  class="mb-4 grid max-w-none gap-3 sm:grid-cols-2 lg:flex lg:flex-wrap lg:items-end"
  onsubmit={filter}
>
  <Field label="Title" class="sm:col-span-2 lg:w-72">
    {#snippet children(props)}
      <Input {...props} type="search" placeholder="Words in the title" bind:value={search} />
    {/snippet}
  </Field>
  <Field label="Type" class="lg:w-48">
    {#snippet children(props)}
      <NativeSelect {...props} class="w-full" bind:value={kind}>
        <option value="">All types</option>
        {#each types as known (known.id)}
          <option value={known.id}>{known.label}</option>
        {/each}
      </NativeSelect>
    {/snippet}
  </Field>
  <Field label="Status" class="lg:w-48">
    {#snippet children(props)}
      <NativeSelect {...props} class="w-full" bind:value={status}>
        <option value="">Any status</option>
        {#each states as known (known.id)}
          {#if known.id !== 'published'}<option value={known.id}>{known.label}</option>{/if}
        {/each}
      </NativeSelect>
    {/snippet}
  </Field>
  <div class="flex items-center gap-2 sm:col-span-2 lg:col-auto">
    <Button type="submit" variant="secondary"><Search aria-hidden="true" />Search</Button>
    {#if filtered}
      <Link href="/admin/content" data-slot="button" class={buttonVariants({ variant: 'ghost' })}>Clear</Link>
    {/if}
  </div>
</form>

<div class="mb-3 flex min-h-10 flex-wrap items-center gap-x-4 gap-y-2">
  <p class="text-muted-foreground m-0 text-sm">{items(total)}</p>
  <!-- Always there, so that screen readers hear the count change. -->
  <div
    class={cn(
      'flex flex-wrap items-center gap-2',
      chosen.length && 'bg-muted/60 ml-auto rounded-lg border px-3 py-1.5',
    )}
  >
    <p role="status" class={chosen.length ? 'm-0 text-sm font-medium' : 'sr-only'}>
      {chosen.length ? `${items(chosen.length)} chosen` : ''}
    </p>
    {#if chosen.length}
      <div class="flex flex-wrap gap-2" role="group" aria-label="Actions for the chosen items">
        {#each common as one (one.state)}
          <Button variant="outline" size="sm" onclick={() => change(one.state)}>Move to {one.label}</Button>
        {/each}
        {#if chosen.every((node) => node.canDelete)}
          <ConfirmDialog
            triggerLabel="Delete"
            title={`Delete ${items(chosen.length)}?`}
            description={`${chosen.length === 1 ? 'It is' : 'They are'} deleted for good, with every version. This cannot be undone.`}
            confirmLabel={`Delete ${items(chosen.length)}`}
            destructive
            onconfirm={remove}
          >
            {#snippet trigger(props)}
              <Button {...props} variant="destructive" size="sm">Delete</Button>
            {/snippet}
          </ConfirmDialog>
        {/if}
        <Button variant="ghost" size="sm" onclick={() => (selected = [])}>Clear choice</Button>
      </div>
    {/if}
  </div>
</div>

{#if nodes.length}
  <TableCard caption="Content" hideCaption stacked>
    <thead>
      <tr class="bg-muted/40">
        <th scope="col" class="w-10">
          <Checkbox
            aria-label={`Choose all on this page, ${chosen.length} of ${nodes.length} chosen`}
            checked={allChosen}
            indeterminate={someChosen}
            onCheckedChange={toggleAll}
          />
        </th>
        <th scope="col">Title</th>
        <th scope="col">Status</th>
        <th scope="col">Scheduled</th>
        <th scope="col"><span class="sr-only">Actions</span></th>
      </tr>
    </thead>
    <tbody>
      {#each nodes as node (node.id)}
        {const isChosen = $derived(selected.includes(node.id as number))}
        <tr class={cn('hover:bg-muted/40 last:*:border-b-0', isChosen && 'bg-muted/60')}>
          <td>
            <Checkbox
              aria-label={`Choose ${node.title}`}
              checked={isChosen}
              onCheckedChange={(checked) => toggle(node.id as number, checked)}
            />
          </td>
          <td>
            <Link href={link(node)} class="font-medium">{node.title}</Link>
            <span class="text-muted-foreground block text-xs">{typeLabel(node.type)}</span>
          </td>
          <td data-label="Status">
            <span class="flex flex-wrap gap-1.5">
              <Badge variant={node.published ? 'default' : 'secondary'}>{label(node.state)}</Badge>
              {#if node.draft}
                <Badge variant="outline">Newer version: {label(node.draft).toLowerCase()}</Badge>
              {/if}
            </span>
          </td>
          <td data-label="Scheduled" class={node.scheduled ? undefined : 'none'}>
            {#if node.scheduled}
              <Link href={`/node/${node.id}/schedule`} class="inline-flex items-center gap-1.5">
                <CalendarClock class="size-4 shrink-0" aria-hidden="true" />
                <span><span class="sr-only">Change scheduled for </span>{when.format(node.scheduled * 1000)}</span>
              </Link>
            {:else}
              <span class="text-muted-foreground" aria-hidden="true">—</span><span class="sr-only">Nothing scheduled</span>
            {/if}
          </td>
          <td class="text-right">
            <DropdownMenu.Root>
              <DropdownMenu.Trigger>
                {#snippet child({ props })}
                  <Button {...props} variant="ghost" size="icon-sm" aria-label={`Actions for ${node.title}`}>
                    <Ellipsis aria-hidden="true" />
                  </Button>
                {/snippet}
              </DropdownMenu.Trigger>
              <DropdownMenu.Content align="end" class="w-48">
                <DropdownMenu.Item onSelect={() => router.visit(link(node))}>
                  <FileText aria-hidden="true" />View
                </DropdownMenu.Item>
                {#if node.canEdit}
                  <DropdownMenu.Item onSelect={() => router.visit(`/node/${node.id}/edit`)}>
                    <Pencil aria-hidden="true" />Edit
                  </DropdownMenu.Item>
                  <DropdownMenu.Item onSelect={() => router.visit(`/node/${node.id}/schedule`)}>
                    <CalendarClock aria-hidden="true" />Schedule and share
                  </DropdownMenu.Item>
                {/if}
              </DropdownMenu.Content>
            </DropdownMenu.Root>
          </td>
        </tr>
      {/each}
    </tbody>
  </TableCard>
  <Pager {page} {pages} href={(n) => address({ page: n })} label="Pages of content" />
{:else if filtered}
  <EmptyState title="Nothing matches" description="Try other words, or another type or status." icon={Search}>
    <Link href="/admin/content" data-slot="button" class={buttonVariants({ variant: 'outline' })}>Show all content</Link>
  </EmptyState>
{:else}
  <EmptyState title="There is no content you can edit yet" icon={FileText}>
    <Link href="/node/add" data-slot="button" class={buttonVariants()}><Plus aria-hidden="true" />Add content</Link>
  </EmptyState>
{/if}
