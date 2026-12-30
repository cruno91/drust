<script lang="ts">
  import { Link } from '@inertiajs/svelte';
  import { buttonVariants } from '$lib/components/ui/button';
  import { PageHeader, Pager } from '$lib/ui';
  import ExposedForm from '../lib/ExposedForm.svelte';
  import Rows from '../lib/Rows.svelte';
  import Teasers from '../lib/Teasers.svelte';
  import type { NodeSummary } from '../lib/types';
  import type { Control, Display, Row } from '../lib/views';

  interface Props {
    label: string;
    nodes: NodeSummary[];
    page: number;
    pages: number;
    path: string;
    display: Display;
    headings: string[];
    rows: Row[];
    grouped: boolean;
    controls: Control[];
  }
  let { label, nodes, page, pages, path, display, headings, rows, grouped, controls }: Props = $props();

  const filtered = $derived(controls.some(({ value, value_to }) => value !== '' || value_to !== ''));
  const emptyTitle = $derived(filtered ? 'Nothing matches these filters.' : 'Nothing has been published yet.');
  const emptyDescription = $derived(
    filtered ? 'Try other words or fewer filters, or reset them to see everything.' : undefined,
  );

  /** The address of another page, keeping what visitors chose. */
  function pageUrl(number: number) {
    const query = new URLSearchParams();
    for (const control of controls) {
      if (control.input === 'range') {
        if (control.value) query.set(`${control.key}_from`, control.value);
        if (control.value_to) query.set(`${control.key}_to`, control.value_to);
      } else if (control.value) {
        query.set(control.key, control.value);
      }
    }
    query.set('page', String(number));
    return `${path}?${query}`;
  }
</script>

<PageHeader title={label} />

{#if controls.length}<ExposedForm {controls} {path} />{/if}

{#snippet reset()}
  <Link href={path} data-slot="button" class={buttonVariants({ variant: 'outline' })}>Reset the filters</Link>
{/snippet}

{#if display.type === 'teasers'}
  <Teasers {nodes} {emptyTitle} {emptyDescription} emptyActions={filtered ? reset : undefined} />
{:else}
  <Rows
    display={display.type}
    {headings}
    {rows}
    {grouped}
    caption={label}
    {emptyTitle}
    {emptyDescription}
  />
{/if}
<Pager {page} {pages} href={pageUrl} />
