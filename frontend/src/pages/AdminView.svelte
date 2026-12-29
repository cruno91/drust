<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { router } from '@inertiajs/svelte';
  import { untrack } from 'svelte';
  import Field from '../lib/Field.svelte';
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

  function moveColumn(index: number, by: number) {
    const [moved] = columns.splice(index, 1);
    columns.splice(index + by, 0, moved);
  }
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

  function remove() {
    if (original && confirm(`Delete the view “${original.label}”? Its content stays.`)) {
      router.post(`/admin/views/${original.id}/delete`);
    }
  }
</script>

<Title text={`${original ? 'Edit' : 'Add'} view`} />

<h1>{original ? 'Edit' : 'Add'} view</h1>
<form onsubmit={save}>
  {#if errors.form}<p class="error" role="alert">{errors.form}</p>{/if}
  <Field label="Name" error={errors.label}><input type="text" bind:value={form.label} /></Field>
  <Field label="ID" error={errors.id}>
    <input type="text" placeholder="news" disabled={!!original} bind:value={form.id} />
  </Field>
  <Field label="Path" error={errors.path}>
    <input type="text" placeholder="/news" bind:value={form.path} />
  </Field>
  <Field label="Who can see it" error={errors.permission}>
    <select bind:value={form.permission}>
      <option value={null}>Everyone who can view content</option>
      {#each permissions as permission (permission.id)}
        <option value={permission.id}>Only with: {permission.title}</option>
      {/each}
    </select>
  </Field>
  <Field label="Content type" error={errors.content_type}>
    <select bind:value={form.content_type} onchange={changeType}>
      <option value={null}>All</option>
      {#each types as option (option.id)}<option value={option.id}>{option.label}</option>{/each}
    </select>
  </Field>

  <fieldset class="card">
    <legend>Filters</legend>
    {#each rows as row, index (row)}
      {@const error =
        errors[`filters.${index}`] ?? (checked && !isComplete(row) ? 'Enter a value.' : undefined)}
      <div class="filter">
        <select
          aria-label={`Filter ${index + 1}`}
          bind:value={row.kind}
          onchange={() => (row.value = inputOf(row) === 'yes_no' ? true : null)}
        >
          {#each kinds as kind (kind.id)}<option value={kind.id}>{kind.label}</option>{/each}
        </select>
        {#if inputOf(row) === 'term'}
          <select aria-label={`Value ${index + 1}`} bind:value={row.value}>
            {#each terms as term (term.id)}<option value={term.id}>{term.name}</option>{/each}
          </select>
        {:else if inputOf(row) === 'yes_no'}
          <select aria-label={`Value ${index + 1}`} bind:value={row.value}>
            <option value={true}>Yes</option>
            <option value={false}>No</option>
          </select>
        {:else if inputOf(row) === 'option'}
          <select aria-label={`Value ${index + 1}`} bind:value={row.value}>
            {#each kinds.find(({ id }) => id === row.kind)?.options ?? [] as option (option.key)}
              <option value={option.key}>{option.label}</option>
            {/each}
          </select>
        {:else if inputOf(row) === 'date'}
          <input type="date" aria-label={`Value ${index + 1}`} bind:value={row.value} />
        {:else if inputOf(row) === 'datetime'}
          <input type="datetime-local" aria-label={`Value ${index + 1}`} bind:value={row.value} />
        {:else if inputOf(row) === 'number'}
          <input type="number" step="any" aria-label={`Value ${index + 1}`} bind:value={row.value} />
        {:else}
          <input type="text" aria-label={`Value ${index + 1}`} bind:value={row.value} />
        {/if}
        <button type="button" class="plain" onclick={() => rows.splice(index, 1)}>Remove</button>
      </div>
      {#if error}<span class="error" role="alert">{error}</span>{/if}
    {/each}
    <button
      type="button"
      class="secondary"
      onclick={() => rows.push({ kind: 'title_contains', value: null })}
    >
      Add filter
    </button>
  </fieldset>

  <fieldset class="card">
    <legend>Filters that visitors choose</legend>
    <p class="muted">
      Visitors see a form above the results. What they choose is kept in the address of the page.
    </p>
    {#each exposed as filter, index (filter)}
      {@const error = errors[`exposed.${index}`]}
      <div class="filter">
        <span>
          {filter.kind.type === 'keywords'
            ? 'Words'
            : filter.kind.type === 'term'
              ? 'A term'
              : filter.kind.type === 'equals'
                ? 'One value'
                : 'From and to'}
        </span>
        {#if filter.kind.type === 'term'}
          <select aria-label={`Vocabulary of filter ${index + 1}`} bind:value={filter.kind.vocabulary}>
            {#each vocabularies as vocabulary (vocabulary.id)}
              <option value={vocabulary.id}>{vocabulary.label}</option>
            {/each}
          </select>
        {:else if filter.kind.type === 'equals'}
          <select aria-label={`Field of filter ${index + 1}`} bind:value={filter.kind.field}>
            {#each equalsFields as field (field.name)}<option value={field.name}>{field.label}</option>{/each}
          </select>
        {:else if filter.kind.type === 'range'}
          <select aria-label={`Field of filter ${index + 1}`} bind:value={filter.kind.field}>
            {#each rangeFields as field (field.name)}<option value={field.name}>{field.label}</option>{/each}
          </select>
        {/if}
        <input type="text" aria-label={`Words visitors see for filter ${index + 1}`} bind:value={filter.label} />
        <input type="text" aria-label={`Name in the address for filter ${index + 1}`} bind:value={filter.key} />
        <button type="button" class="plain" onclick={() => exposed.splice(index, 1)}>Remove</button>
      </div>
      {#if error}<span class="error" role="alert">{error}</span>{/if}
    {/each}
    <div class="row">
      <button type="button" class="secondary" onclick={() => addExposed({ type: 'keywords' })}>
        Add words
      </button>
      <button
        type="button"
        class="secondary"
        disabled={vocabularies.length === 0}
        onclick={() => addExposed({ type: 'term', vocabulary: vocabularies[0].id })}
      >
        Add term
      </button>
      <button
        type="button"
        class="secondary"
        disabled={equalsFields.length === 0}
        onclick={() => addExposed({ type: 'equals', field: equalsFields[0].name })}
      >
        Add one value
      </button>
      <button
        type="button"
        class="secondary"
        disabled={rangeFields.length === 0}
        onclick={() => addExposed({ type: 'range', field: rangeFields[0].name })}
      >
        Add from and to
      </button>
    </div>
  </fieldset>

  <Field label="Sort by" error={errors.sort}>
    <select bind:value={form.sortBy}>
      <option value="created">Date created</option>
      <option value="title">Title</option>
      <option value="relevance">Best match for the words (needs a filter on words, also one that visitors fill in)</option>
      {#each sortable as field (field.name)}
        <option value={`field:${field.name}`}>{field.label}</option>
      {/each}
    </select>
    {#if type?.fields.find(({ name }) => form.sortBy === `field:${name}`)?.field_type === 'list'}
      <span class="muted">A list is sorted by the keys of its options, not by their labels.</span>
    {/if}
  </Field>
  <label class="check">
    <input type="checkbox" bind:checked={form.descending} /> Newest, last or largest first
  </label>
  <Field label="Show results as" error={errors.display}>
    <select bind:value={form.display}>
      <option value="teasers">Titles and dates</option>
      <option value="list">A list of chosen fields</option>
      <option value="table">A table</option>
    </select>
  </Field>
  {#if form.display !== 'teasers'}
    <fieldset class="card">
      <legend>Columns</legend>
      {#each columns as column, index (column)}
        {@const error = errors[`columns.${index}`]}
        <div class="filter">
          <select
            aria-label={`Column ${index + 1}`}
            bind:value={column.key}
            onchange={() => (column.target = '')}
          >
            {#each shown as option (option.key)}<option value={option.key}>{option.label}</option>{/each}
            {#each references as reference (reference.name)}
              <option value={`via:${reference.name}`}>{reference.label}: referenced content</option>
            {/each}
          </select>
          {#if column.key.startsWith('via:')}
            <select aria-label={`Field of column ${index + 1}`} bind:value={column.target}>
              <option value="" disabled>Choose a field</option>
              {#each targetFields(type, column.key.slice('via:'.length), types) as target (target.name)}
                <option value={target.name}>{target.label}</option>
              {/each}
            </select>
          {/if}
          <button type="button" class="plain" disabled={index === 0} onclick={() => moveColumn(index, -1)}>
            Move up
          </button>
          <button
            type="button"
            class="plain"
            disabled={index === columns.length - 1}
            onclick={() => moveColumn(index, 1)}
          >
            Move down
          </button>
          <button type="button" class="plain" onclick={() => columns.splice(index, 1)}>Remove</button>
        </div>
        {#if error}<span class="error" role="alert">{error}</span>{/if}
      {/each}
      <button type="button" class="secondary" onclick={() => columns.push({ key: 'title', target: '' })}>
        Add column
      </button>
    </fieldset>
    <Field label="Group results by" error={errors.group_by}>
      <select bind:value={form.groupBy}>
        <option value="">Do not group</option>
        {#each groupable as option (option.key)}<option value={option.key}>{option.label}</option>{/each}
      </select>
      <span class="muted">Sort by the same thing to get one heading for each value. Dates with a time are grouped by their day in UTC.</span>
    </Field>
  {/if}
  <Field label="Results per page" error={errors.page_size}>
    <input type="number" min="1" max="100" required bind:value={form.page_size} />
  </Field>
  <div class="row">
    <button>Save</button>
    {#if original}<button type="button" class="danger" onclick={remove}>Delete</button>{/if}
  </div>
</form>

<section aria-live="polite">
  <h2>Preview</h2>
  {#if preview}
    <p class="muted">{preview.total === 1 ? '1 result' : `${preview.total} results`}</p>
    {#if display.type === 'teasers'}
      <ul>
        {#each preview.nodes as node (node.id)}<li>{node.title}</li>{/each}
      </ul>
    {:else}
      <Rows
        display={display.type}
        headings={preview.headings}
        rows={preview.rows}
        grouped={!!result.group_by}
      />
    {/if}
  {:else}
    <p class="muted">Finish the filters to see results.</p>
  {/if}
</section>
