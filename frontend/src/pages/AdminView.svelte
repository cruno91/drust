<script lang="ts">
  import { router } from '@inertiajs/svelte';
  import Plus from '@lucide/svelte/icons/plus';
  import X from '@lucide/svelte/icons/x';
  import { untrack } from 'svelte';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Checkbox } from '$lib/components/ui/checkbox';
  import { Input } from '$lib/components/ui/input';
  import { NativeSelect } from '$lib/components/ui/native-select';
  import { ConfirmDialog, Field, Fieldset, FormActions, Notice, PageHeader } from '$lib/ui';
  import MoveButtons from '../lib/MoveButtons.svelte';
  import { followsName, machineName, move } from '../lib/structure';
  import type { ContentType, Errors, NodeSummary } from '../lib/types';
  import Rows from '../lib/Rows.svelte';
  import {
    filterKinds,
    isComplete,
    targetFields,
    toColumn,
    toColumnRow,
    toRow,
    type ColumnRow,
    type ExposedFilter,
    type FilterRow,
    type Row,
    type View,
  } from '../lib/views';

  interface Props {
    view: View | null;
    types: ContentType[];
    terms: { id: number; name: string }[];
    vocabularies: { id: string; label: string }[];
    permissions: { id: string; title: string }[];
    errors: Errors;
  }
  let { view, types, terms, vocabularies, permissions, errors }: Props = $props();

  // Kept as it was when the form opened, so that the server can tell whether
  // someone else has changed it since.
  const original = untrack(() => $state.snapshot(view));
  const by = original?.sort.by ?? 'created';
  let form = $state({
    id: original?.id ?? '',
    label: original?.label ?? '',
    path: original?.path ?? '',
    permission: original?.permission ?? null,
    content_type: original?.content_type ?? null,
    page_size: original?.page_size ?? 10,
    descending: original?.sort.descending ?? true,
    sortBy: typeof by === 'string' ? by : `field:${by.field}`,
    display: original?.display?.type ?? 'teasers',
    groupBy: original?.group_by ? toColumnRow(original.group_by).key : '',
  });
  const savedColumns = original?.display && 'columns' in original.display ? original.display.columns : [];
  let columns = $state<ColumnRow[]>(savedColumns.map(toColumnRow));
  let rows = $state<FilterRow[]>((original?.filters ?? []).map(toRow));
  let exposed = $state<ExposedFilter[]>(structuredClone(original?.exposed ?? []));
  let checked = $state(false);

  const type = $derived(types.find(({ id }) => id === form.content_type));
  const kinds = $derived(filterKinds(type));
  const sortable = $derived(
    (type?.fields ?? []).filter(({ field_type }) =>
      ['text', 'integer', 'boolean', 'date', 'date_time', 'decimal', 'list'].includes(field_type),
    ),
  );
  const complete = $derived(
    rows.every(isComplete) &&
      columns.every(({ key, target }) => !key.startsWith('via:') || target !== ''),
  );
  /** What a column can show. */
  const shown = $derived([
    { key: 'title', label: 'Title' },
    { key: 'created', label: 'Date created' },
    { key: 'updated', label: 'Date updated' },
    { key: 'type', label: 'Content type' },
    ...(type?.fields ?? []).map(({ name, label }) => ({ key: `field:${name}`, label })),
  ]);
  const references = $derived((type?.fields ?? []).filter(({ field_type }) => field_type === 'content'));
  const groupable = $derived(shown.filter(({ key }) => key !== 'title'));
  const display = $derived.by(() => {
    const list = columns.map(toColumn);
    if (form.display === 'list') return { type: 'list' as const, columns: list };
    if (form.display === 'table') return { type: 'table' as const, columns: list };
    return { type: 'teasers' as const };
  });

  /** What a column shows, to name its buttons. */
  function columnName({ key }: ColumnRow) {
    if (key.startsWith('via:')) {
      const reference = references.find(({ name }) => `via:${name}` === key);
      return `${reference?.label ?? key.slice('via:'.length)}: referenced content`;
    }
    return shown.find((option) => option.key === key)?.label ?? key;
  }

  function rename(label: string) {
    if (!original && followsName(form.id, form.label)) form.id = machineName(label);
    form.label = label;
  }

  const exposedName = (kind: ExposedFilter['kind']) =>
    ({ keywords: 'Words', term: 'A term', equals: 'One value', range: 'From and to' })[kind.type];
  const result = $derived<View>({
    id: form.id,
    label: form.label,
    path: form.path,
    permission: form.permission,
    content_type: form.content_type,
    page_size: form.page_size,
    display,
    group_by: form.display !== 'teasers' && form.groupBy ? toColumn({ key: form.groupBy, target: '' }) : null,
    sort: {
      by: form.sortBy.startsWith('field:')
        ? { field: form.sortBy.slice('field:'.length) }
        : (form.sortBy as 'created' | 'title' | 'relevance'),
      descending: form.descending,
    },
    exposed,
    filters: rows.flatMap((row) => {
      const kind = kinds.find(({ id }) => id === row.kind);
      return kind && isComplete(row) ? [kind.make(row.value)] : [];
    }),
  });

  /** Fields belong to one content type, so their filters go when it changes. */
  function changeType() {
    rows = rows.filter((row) => kinds.some(({ id }) => id === row.kind));
    if (form.sortBy.startsWith('field:')) form.sortBy = 'created';
    columns = columns.filter(({ key }) => !key.startsWith('field:') && !key.startsWith('via:'));
    if (form.groupBy.startsWith('field:')) form.groupBy = '';
  }

  /** What visitors can choose by: fields that can be compared or matched. */
  const equalsFields = $derived(
    (type?.fields ?? []).filter(({ field_type }) =>
      ['text', 'integer', 'boolean', 'list', 'email', 'date'].includes(field_type),
    ),
  );
  const rangeFields = $derived(
    (type?.fields ?? []).filter(({ field_type }) =>
      ['date', 'date_time', 'integer', 'decimal'].includes(field_type),
    ),
  );

  function addExposed(kind: ExposedFilter['kind']) {
    const base = kind.type === 'keywords' ? 'q' : kind.type === 'term' ? 'term' : kind.type === 'equals' ? kind.field : `${kind.field}`;
    let key = base;
    for (let number = 2; exposed.some((other) => other.key === key); number++) key = `${base}${number}`;
    const label = kind.type === 'keywords' ? 'Search' : '';
    exposed.push({ key, label, kind });
  }

  const inputOf = (row: FilterRow) => kinds.find(({ id }) => id === row.kind)?.input;

  let preview = $state<{ nodes: NodeSummary[]; rows: Row[]; headings: string[]; total: number }>();
  $effect(() => {
    const body = JSON.stringify(result);
    if (!complete) {
      preview = undefined;
      return;
    }
    const request = new AbortController();
    const timer = setTimeout(async () => {
      try {
        const response = await fetch('/admin/view-preview', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body,
          signal: request.signal,
        });
        preview = response.ok ? await response.json() : undefined;
      } catch {
        if (!request.signal.aborted) preview = undefined;
      }
    }, 250);
    return () => {
      clearTimeout(timer);
      request.abort();
    };
  });

  function save(event: SubmitEvent) {
    event.preventDefault();
    checked = true;
    if (complete) {
      router.post('/admin/views', { original, changed: $state.snapshot(result) } as any);
    }
  }

</script>

{#snippet heading(title: string, description?: string)}
  <Card.Header>
    <h2 class="m-0 text-lg font-semibold">{title}</h2>
    {#if description}<Card.Description>{description}</Card.Description>{/if}
  </Card.Header>
{/snippet}

{#snippet removeButton(name: string, onclick: () => void)}
  <Button variant="ghost" size="icon" class="text-destructive" aria-label="Remove {name}" {onclick}>
    <X aria-hidden="true" />
  </Button>
{/snippet}

{#snippet actions()}
  {#if original}
    <ConfirmDialog
      triggerLabel="Delete view"
      title={`Delete the view “${original.label}”?`}
      description="Its content stays."
      confirmLabel="Delete"
      destructive
      onconfirm={() => router.post(`/admin/views/${original.id}/delete`)}
    />
  {/if}
{/snippet}

<PageHeader
  title={`${original ? 'Edit' : 'Add'} view`}
  description={original ? original.label : 'A list of content at its own address.'}
  breadcrumbs={[{ label: 'Views', href: '/admin/views' }]}
  {actions}
/>

<form onsubmit={save} class="grid max-w-none gap-6" novalidate>
  {#if errors.form}<Notice variant="error" class="my-0">{errors.form}</Notice>{/if}

  <Card.Root>
    {@render heading('Basics', 'What the view is called, where it is and who can see it.')}
    <Card.Content class="grid items-start gap-5 sm:grid-cols-2">
      <Field label="Name" error={errors.label} required>
        {#snippet children(props)}
          <Input {...props} type="text" bind:value={() => form.label, rename} />
        {/snippet}
      </Field>
      <Field
        label="ID"
        description={original ? 'The ID cannot change.' : 'Made from the name until you change it.'}
        error={errors.id}
        required
      >
        {#snippet children(props)}
          <Input {...props} type="text" class="font-mono" placeholder="news" disabled={!!original} bind:value={form.id} />
        {/snippet}
      </Field>
      <Field label="Path" error={errors.path} required>
        {#snippet children(props)}
          <Input {...props} type="text" class="font-mono" placeholder="/news" bind:value={form.path} />
        {/snippet}
      </Field>
      <Field label="Who can see it" error={errors.permission}>
        {#snippet children(props)}
          <NativeSelect {...props} class="w-full" bind:value={form.permission}>
            <option value={null}>Everyone who can view content</option>
            {#each permissions as permission (permission.id)}
              <option value={permission.id}>Only with: {permission.title}</option>
            {/each}
          </NativeSelect>
        {/snippet}
      </Field>
      <Field
        label="Content type"
        description="Filters, sorting and columns can use the fields of one content type."
        error={errors.content_type}
        class="sm:col-span-2"
      >
        {#snippet children(props)}
          <NativeSelect {...props} class="w-full sm:w-1/2" bind:value={form.content_type} onchange={changeType}>
            <option value={null}>All</option>
            {#each types as option (option.id)}<option value={option.id}>{option.label}</option>{/each}
          </NativeSelect>
        {/snippet}
      </Field>
    </Card.Content>
  </Card.Root>

  <Card.Root>
    {@render heading('Filters', 'Only content that matches every filter is shown.')}
    <Card.Content class="grid gap-4">
      {#each rows as row, index (row)}
        {const error = $derived(
          errors[`filters.${index}`] ?? (checked && !isComplete(row) ? 'Enter a value.' : undefined)
        )}
        <Fieldset legend={`Filter ${index + 1}`} class="rounded-lg border p-4 pt-3">
          <div class="grid items-start gap-3 sm:grid-cols-[minmax(0,1fr)_minmax(0,1fr)_auto]">
            <Field label="Filter by">
              {#snippet children(props)}
                <NativeSelect
                  {...props}
                  class="w-full"
                  bind:value={row.kind}
                  onchange={() => (row.value = inputOf(row) === 'yes_no' ? true : null)}
                >
                  {#each kinds as kind (kind.id)}<option value={kind.id}>{kind.label}</option>{/each}
                </NativeSelect>
              {/snippet}
            </Field>
            <Field label="Value" {error}>
              {#snippet children(props)}
                {#if inputOf(row) === 'term'}
                  <NativeSelect {...props} class="w-full" bind:value={row.value}>
                    {#each terms as term (term.id)}<option value={term.id}>{term.name}</option>{/each}
                  </NativeSelect>
                {:else if inputOf(row) === 'yes_no'}
                  <NativeSelect {...props} class="w-full" bind:value={row.value}>
                    <option value={true}>Yes</option>
                    <option value={false}>No</option>
                  </NativeSelect>
                {:else if inputOf(row) === 'option'}
                  <NativeSelect {...props} class="w-full" bind:value={row.value}>
                    {#each kinds.find(({ id }) => id === row.kind)?.options ?? [] as option (option.key)}
                      <option value={option.key}>{option.label}</option>
                    {/each}
                  </NativeSelect>
                {:else if inputOf(row) === 'date'}
                  <Input {...props} type="date" bind:value={row.value} />
                {:else if inputOf(row) === 'datetime'}
                  <Input {...props} type="datetime-local" bind:value={row.value} />
                {:else if inputOf(row) === 'number'}
                  <Input {...props} type="number" step="any" bind:value={row.value} />
                {:else}
                  <Input {...props} type="text" bind:value={row.value} />
                {/if}
              {/snippet}
            </Field>
            <div class="sm:pt-7">{@render removeButton(`filter ${index + 1}`, () => rows.splice(index, 1))}</div>
          </div>
        </Fieldset>
      {:else}
        <p class="text-muted-foreground m-0 text-sm">No filters yet.</p>
      {/each}
      <Button
        variant="outline"
        class="justify-self-start"
        onclick={() => rows.push({ kind: 'title_contains', value: null })}
      >
        <Plus aria-hidden="true" />Add filter
      </Button>
    </Card.Content>
  </Card.Root>

  <Card.Root>
    {@render heading(
      'Filters that visitors choose',
      'Visitors see a form above the results. What they choose is kept in the address of the page.',
    )}
    <Card.Content class="grid gap-4">
      {#each exposed as filter, index (filter)}
        {const error = $derived(errors[`exposed.${index}`])}
        <Fieldset legend={`${exposedName(filter.kind)}, filter ${index + 1}`} class="rounded-lg border p-4 pt-3">
          <div class="grid items-start gap-3 sm:grid-cols-2 lg:grid-cols-[repeat(3,minmax(0,1fr))_auto]">
            {#if filter.kind.type === 'term'}
              {const kind = $derived(filter.kind)}
              <Field label="Vocabulary">
                {#snippet children(props)}
                  <NativeSelect {...props} class="w-full" bind:value={kind.vocabulary}>
                    {#each vocabularies as vocabulary (vocabulary.id)}
                      <option value={vocabulary.id}>{vocabulary.label}</option>
                    {/each}
                  </NativeSelect>
                {/snippet}
              </Field>
            {:else if filter.kind.type === 'equals' || filter.kind.type === 'range'}
              {const kind = $derived(filter.kind)}
              <Field label="Field">
                {#snippet children(props)}
                  <NativeSelect {...props} class="w-full" bind:value={kind.field}>
                    {#each kind.type === 'equals' ? equalsFields : rangeFields as field (field.name)}
                      <option value={field.name}>{field.label}</option>
                    {/each}
                  </NativeSelect>
                {/snippet}
              </Field>
            {/if}
            <Field label="Words visitors see">
              {#snippet children(props)}
                <Input {...props} type="text" bind:value={filter.label} />
              {/snippet}
            </Field>
            <Field label="Name in the address" {error}>
              {#snippet children(props)}
                <Input {...props} type="text" class="font-mono" bind:value={filter.key} />
              {/snippet}
            </Field>
            <div class="lg:col-start-4 lg:pt-7">
              {@render removeButton(`filter ${index + 1} that visitors choose`, () => exposed.splice(index, 1))}
            </div>
          </div>
        </Fieldset>
      {/each}
      <div class="flex flex-wrap gap-2">
        <Button variant="outline" onclick={() => addExposed({ type: 'keywords' })}>
          <Plus aria-hidden="true" />Add words
        </Button>
        <Button
          variant="outline"
          disabled={vocabularies.length === 0}
          onclick={() => addExposed({ type: 'term', vocabulary: vocabularies[0].id })}
        >
          <Plus aria-hidden="true" />Add term
        </Button>
        <Button
          variant="outline"
          disabled={equalsFields.length === 0}
          onclick={() => addExposed({ type: 'equals', field: equalsFields[0].name })}
        >
          <Plus aria-hidden="true" />Add one value
        </Button>
        <Button
          variant="outline"
          disabled={rangeFields.length === 0}
          onclick={() => addExposed({ type: 'range', field: rangeFields[0].name })}
        >
          <Plus aria-hidden="true" />Add from and to
        </Button>
      </div>
      {#if !type}
        <p class="text-muted-foreground m-0 text-sm">Choose a content type to let visitors choose by its fields.</p>
      {/if}
    </Card.Content>
  </Card.Root>

  <Card.Root>
    {@render heading('Sort and pages', 'The order of the results, and how many are on a page.')}
    <Card.Content class="grid items-start gap-5 sm:grid-cols-2">
      <Field
        label="Sort by"
        description={type?.fields.find(({ name }) => form.sortBy === `field:${name}`)?.field_type === 'list'
          ? 'A list is sorted by the keys of its options, not by their labels.'
          : undefined}
        error={errors.sort}
      >
        {#snippet children(props)}
          <NativeSelect {...props} class="w-full" bind:value={form.sortBy}>
            <option value="created">Date created</option>
            <option value="title">Title</option>
            <option value="relevance"
              >Best match for the words (needs a filter on words, also one that visitors fill in)</option
            >
            {#each sortable as field (field.name)}
              <option value={`field:${field.name}`}>{field.label}</option>
            {/each}
          </NativeSelect>
        {/snippet}
      </Field>
      <Field label="Results per page" error={errors.page_size} required>
        {#snippet children(props)}
          <Input {...props} type="number" min="1" max="100" class="sm:max-w-40" bind:value={form.page_size} />
        {/snippet}
      </Field>
      <label class="flex min-h-6 items-center gap-2 text-sm sm:col-span-2">
        <Checkbox bind:checked={form.descending} /> Newest, last or largest first
      </label>
    </Card.Content>
  </Card.Root>

  <Card.Root>
    {@render heading('Display', 'How each result is shown.')}
    <Card.Content class="grid gap-5">
      <Field label="Show results as" error={errors.display} class="sm:max-w-sm">
        {#snippet children(props)}
          <NativeSelect {...props} class="w-full" bind:value={form.display}>
            <option value="teasers">Titles and dates</option>
            <option value="list">A list of chosen fields</option>
            <option value="table">A table</option>
          </NativeSelect>
        {/snippet}
      </Field>
      {#if form.display !== 'teasers'}
        <section class="grid gap-3" aria-labelledby="columns-heading">
          <h3 id="columns-heading" class="m-0 text-base font-semibold">Columns</h3>
          <ol class="m-0 grid list-none gap-2 p-0" data-slot="columns">
            {#each columns as column, index (column)}
              {const error = $derived(errors[`columns.${index}`])}
              {const name = $derived(columnName(column))}
              <li class="grid items-start gap-3 rounded-lg border p-3 sm:grid-cols-[minmax(0,1fr)_minmax(0,1fr)_auto]">
                <Field label={`Column ${index + 1}`} {error}>
                  {#snippet children(props)}
                    <NativeSelect
                      {...props}
                      class="w-full"
                      bind:value={column.key}
                      onchange={() => (column.target = '')}
                    >
                      {#each shown as option (option.key)}<option value={option.key}>{option.label}</option>{/each}
                      {#each references as reference (reference.name)}
                        <option value={`via:${reference.name}`}>{reference.label}: referenced content</option>
                      {/each}
                    </NativeSelect>
                  {/snippet}
                </Field>
                {#if column.key.startsWith('via:')}
                  <Field label="Field of the referenced content">
                    {#snippet children(props)}
                      <NativeSelect {...props} class="w-full" bind:value={column.target}>
                        <option value="" disabled>Choose a field</option>
                        {#each targetFields(type, column.key.slice('via:'.length), types) as target (target.name)}
                          <option value={target.name}>{target.label}</option>
                        {/each}
                      </NativeSelect>
                    {/snippet}
                  </Field>
                {:else}
                  <span class="hidden sm:block"></span>
                {/if}
                <span class="flex items-center sm:pt-7">
                  <MoveButtons {name} {index} count={columns.length} onmove={(by) => move(columns, index, by)} />
                  {@render removeButton(name, () => columns.splice(index, 1))}
                </span>
              </li>
            {/each}
          </ol>
          <Button
            variant="outline"
            class="justify-self-start"
            onclick={() => columns.push({ key: 'title', target: '' })}
          >
            <Plus aria-hidden="true" />Add column
          </Button>
        </section>
        <Field
          label="Group results by"
          description="Sort by the same thing to get one heading for each value. Dates with a time are grouped by their day in UTC."
          error={errors.group_by}
          class="sm:max-w-sm"
        >
          {#snippet children(props)}
            <NativeSelect {...props} class="w-full" bind:value={form.groupBy}>
              <option value="">Do not group</option>
              {#each groupable as option (option.key)}<option value={option.key}>{option.label}</option>{/each}
            </NativeSelect>
          {/snippet}
        </Field>
      {/if}
    </Card.Content>
  </Card.Root>

  <FormActions class="border-t-0 pt-0">
    <Button type="submit">Save</Button>
  </FormActions>
</form>

<Card.Root class="mt-8">
  <Card.Header>
    <h2 class="m-0 text-lg font-semibold">Preview</h2>
    <p class="text-muted-foreground m-0 text-sm" role="status">
      {#if preview}
        {preview.total === 1 ? '1 result' : `${preview.total} results`}, with what is in the form now.
      {:else}
        Finish the filters to see results.
      {/if}
    </p>
  </Card.Header>
  {#if preview}
    <Card.Content class="min-w-0 overflow-x-auto">
      {#if display.type === 'teasers'}
        <ul class="m-0 grid list-none gap-0 divide-y p-0" data-slot="preview">
          {#each preview.nodes as node (node.id)}<li class="py-2">{node.title}</li>{/each}
        </ul>
      {:else}
        <Rows
          display={display.type}
          headings={preview.headings}
          rows={preview.rows}
          grouped={!!result.group_by}
          caption="Preview of the results"
          level={3}
        />
      {/if}
    </Card.Content>
  {/if}
</Card.Root>
