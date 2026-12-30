<script lang="ts">
  import { router } from '@inertiajs/svelte';
  import ArrowRight from '@lucide/svelte/icons/arrow-right';
  import Link2 from '@lucide/svelte/icons/link-2';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Input } from '$lib/components/ui/input';
  import { NativeSelect, NativeSelectOption } from '$lib/components/ui/native-select';
  import { ConfirmDialog, EmptyState, Field, FormActions, PageHeader, Pager, TableCard } from '$lib/ui';
  import type { Errors } from '../lib/types';

  interface Redirect {
    source: string;
    target: string;
    toContent: boolean;
    status: number;
    automatic: boolean;
  }
  let {
    redirects,
    page,
    pages,
    errors,
  }: { redirects: Redirect[]; page: number; pages: number; errors: Errors } = $props();

  let form = $state({ source: '', target: '', status: 301 });
  const kinds: Record<number, string> = {
    301: 'Moved for good (301)',
    302: 'Moved for now (302)',
    307: 'Temporary, keeps the method (307)',
    308: 'Permanent, keeps the method (308)',
  };

  function add(event: SubmitEvent) {
    event.preventDefault();
    router.post('/admin/config/redirects', $state.snapshot(form), {
      onSuccess: () => (form = { source: '', target: '', status: 301 }),
    });
  }

  function remove(redirect: Redirect) {
    router.post('/admin/config/redirects/delete', { source: redirect.source });
  }
</script>

<PageHeader
  title="Redirects"
  description="Visitors who open an old path are sent to the new one. When you change the path of content, a redirect from the old path is added for you."
/>

{#if redirects.length}
  <TableCard caption="Redirects" hideCaption stacked>
    <thead>
      <tr>
        <th scope="col">From</th>
        <th scope="col">To</th>
        <th scope="col">Type</th>
        <th scope="col"><span class="sr-only">Actions</span></th>
      </tr>
    </thead>
    <tbody>
      {#each redirects as redirect (redirect.source)}
        <tr>
          <th scope="row" class="font-normal"><code class="break-all">{redirect.source}</code></th>
          <td data-label="To">
            <span class="inline-flex flex-wrap items-center gap-2">
              <code class="break-all">{redirect.target}</code>
              {#if redirect.automatic}<Badge variant="secondary">Added automatically</Badge>{/if}
            </span>
          </td>
          <td data-label="Type">{kinds[redirect.status] ?? redirect.status}</td>
          <td class="text-right">
            <ConfirmDialog
              title="Delete the redirect from {redirect.source}?"
              description="Visitors who open {redirect.source} are no longer sent to {redirect.target}."
              confirmLabel="Delete redirect"
              destructive
              onconfirm={() => remove(redirect)}
            >
              {#snippet trigger(props)}
                <Button {...props} variant="ghost" size="sm" class="text-destructive">
                  Delete<span class="sr-only"> the redirect from {redirect.source}</span>
                </Button>
              {/snippet}
            </ConfirmDialog>
          </td>
        </tr>
      {/each}
    </tbody>
  </TableCard>
  <Pager {page} {pages} href={(number) => `/admin/config/redirects?page=${number}`} label="Pages of redirects" />
{:else}
  <EmptyState
    icon={Link2}
    title="There are no redirects yet."
    description="Add one below, or change the path of some content."
  />
{/if}

<Card.Root class="mt-8 max-w-3xl">
  <Card.Header>
    <Card.Title><h2 class="m-0 text-base font-semibold">Add a redirect</h2></Card.Title>
  </Card.Header>
  <Card.Content>
    <form onsubmit={add} class="grid gap-5 max-w-none">
      <div class="grid items-start gap-5 sm:grid-cols-[1fr_auto_1fr]">
        <Field label="Old path" error={errors.source}>
          {#snippet children(props)}
            <Input {...props} type="text" placeholder="/old-page" bind:value={form.source} />
          {/snippet}
        </Field>
        <ArrowRight class="text-muted-foreground mt-9 hidden size-4 sm:block" aria-hidden="true" />
        <Field label="New path or address" error={errors.target}>
          {#snippet children(props)}
            <Input {...props} type="text" placeholder="/new-page or https://example.com/page" bind:value={form.target} />
          {/snippet}
        </Field>
      </div>
      <Field label="How it works" error={errors.status}>
        {#snippet children(props)}
          <NativeSelect {...props} bind:value={form.status} class="w-full sm:w-80">
            {#each Object.entries(kinds) as [status, label] (status)}
              <NativeSelectOption value={Number(status)}>{label}</NativeSelectOption>
            {/each}
          </NativeSelect>
        {/snippet}
      </Field>
      <FormActions>
        <Button type="submit">Add redirect</Button>
      </FormActions>
    </form>
  </Card.Content>
</Card.Root>
