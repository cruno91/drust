<script lang="ts">
  import { Link, page, router } from '@inertiajs/svelte';
  import { untrack } from 'svelte';
  import { Button, buttonVariants } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { ConfirmDialog, Notice, PageHeader } from '$lib/ui';
  import TypeForm from '../lib/TypeForm.svelte';
  import type { ContentType, Errors, ImageStyle, Vocabulary, Workflow } from '../lib/types';

  interface Props {
    type: ContentType;
    fieldTypes: { id: string; label: string }[];
    vocabularies: Vocabulary[];
    types: ContentType[];
    imageStyles: ImageStyle[];
    workflows: Workflow[];
    errors: Errors;
  }
  let { type, fieldTypes, vocabularies, types, imageStyles, workflows, errors }: Props = $props();

  // Kept as it was when the form opened, so that the server can tell whether
  // someone else has changed it since.
  const original = untrack(() => $state.snapshot(type));

  function save(changed: ContentType) {
    router.post(`/admin/types/${original.id}`, { original, changed } as any);
  }

  const paths = (only_missing: boolean) => router.post(`/admin/types/${original.id}/paths`, { only_missing });
</script>

{#snippet actions()}
  <Link href={`/node/add/${original.id}`} data-slot="button" class={buttonVariants({ variant: 'outline' })}>
    Add {original.label.toLowerCase()}
  </Link>
{/snippet}

<PageHeader
  title={`Edit ${type.label.toLowerCase()}`}
  documentTitle={`Edit ${type.label}`}
  breadcrumbs={[{ label: 'Content types', href: '/admin/types' }]}
  {actions}
/>

<div class="grid gap-6">
  {#if type.path_pattern}
    <Card.Root>
      <Card.Header>
        <h2 class="m-0 text-lg font-semibold">Paths of existing content</h2>
        <Card.Description>
          Gives content of this type the paths that the pattern makes. Old paths redirect to the new ones. Save the
          pattern first.
        </Card.Description>
      </Card.Header>
      <Card.Content class="grid gap-3">
        {#if page.url.includes('queued=1')}
          <Notice variant="success" class="my-0">The paths are being updated. This can take a few minutes.</Notice>
        {/if}
        <div class="flex flex-wrap gap-2">
          <Button variant="outline" onclick={() => paths(true)}>Add paths to content that has none</Button>
          <ConfirmDialog
            triggerLabel="Update all paths"
            title="Change the path of all content of this type?"
            description="Every item gets the path its pattern makes now. Old paths redirect to the new ones."
            confirmLabel="Update all paths"
            onconfirm={() => paths(false)}
          />
        </div>
      </Card.Content>
    </Card.Root>
  {/if}

  <TypeForm
    type={original}
    {fieldTypes}
    {vocabularies}
    contentTypes={types}
    {imageStyles}
    {workflows}
    {errors}
    onsave={save}
  />

  <Card.Root class="ring-destructive/30">
    <Card.Header>
      <h2 class="m-0 text-lg font-semibold">Delete this content type</h2>
      <Card.Description>
        A content type can only be deleted when it has no content, and no field or view uses it.
      </Card.Description>
    </Card.Header>
    <Card.Content class="grid gap-3">
      {#if errors.delete}<Notice variant="error" class="my-0">{errors.delete}</Notice>{/if}
      <div>
        <ConfirmDialog
          triggerLabel="Delete content type"
          title={`Delete the content type “${original.label}”?`}
          description="What people may do with it is removed from their roles."
          confirmLabel="Delete"
          destructive
          onconfirm={() => router.post(`/admin/types/${original.id}/delete`)}
        />
      </div>
    </Card.Content>
  </Card.Root>
</div>
