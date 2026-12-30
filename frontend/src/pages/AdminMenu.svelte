<script lang="ts">
  import { router } from '@inertiajs/svelte';
  import { untrack } from 'svelte';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Input } from '$lib/components/ui/input';
  import { ConfirmDialog, Field, FormActions, Notice, PageHeader } from '$lib/ui';
  import MenuLinks from '../lib/MenuLinks.svelte';
  import type { LinkOptions, Menu } from '../lib/menus';
  import type { Errors } from '../lib/types';

  interface Props {
    menu: Menu;
    options: LinkOptions;
    errors: Errors;
  }
  let { menu, options, errors }: Props = $props();

  // Kept as it was when the form opened, so that the server can tell whether
  // someone else has changed it since.
  const original = untrack(() => $state.snapshot(menu));
  let form = $state(structuredClone(original));
  let checked = $state(false);
  const complete = $derived(
    form.links.flatMap((link) => [link, ...link.children]).every(({ target }) => target.value),
  );

  function save(event: SubmitEvent) {
    event.preventDefault();
    checked = true;
    if (complete) {
      router.post('/admin/menus', { original, changed: $state.snapshot(form) } as any);
    }
  }
</script>

{#snippet actions()}
  <ConfirmDialog
    triggerLabel="Delete menu"
    title={`Delete the menu “${original.label}”?`}
    confirmLabel="Delete"
    destructive
    onconfirm={() => router.post(`/admin/menus/${original.id}/delete`)}
  />
{/snippet}

<PageHeader
  title={original.label}
  description="Links in the order they appear. A link can have links below it, which open from it."
  breadcrumbs={[{ label: 'Menus', href: '/admin/menus' }]}
  {actions}
/>

<form onsubmit={save} class="grid max-w-none gap-6" novalidate>
  {#if errors.form}<Notice variant="error" class="my-0">{errors.form}</Notice>{/if}
  <Card.Root>
    <Card.Content>
      <Field label="Name" error={errors.label} required class="max-w-md">
        {#snippet children(props)}
          <Input {...props} type="text" bind:value={form.label} />
        {/snippet}
      </Field>
    </Card.Content>
  </Card.Root>

  <Card.Root>
    <Card.Header>
      <h2 class="m-0 text-lg font-semibold">Links</h2>
      <Card.Description>Every link needs a label and somewhere to lead.</Card.Description>
    </Card.Header>
    <Card.Content class="grid gap-4">
      <MenuLinks bind:links={form.links} {options} {errors} path="links" canNest />
    </Card.Content>
  </Card.Root>

  {#if checked && !complete}
    <Notice variant="error" class="my-0">Choose where each link leads.</Notice>
  {/if}
  <FormActions class="border-t-0 pt-0">
    <Button type="submit">Save</Button>
  </FormActions>
</form>
