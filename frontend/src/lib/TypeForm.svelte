<script lang="ts">
  import Plus from '@lucide/svelte/icons/plus';
  import { tick, untrack } from 'svelte';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Checkbox } from '$lib/components/ui/checkbox';
  import { Input } from '$lib/components/ui/input';
  import { NativeSelect } from '$lib/components/ui/native-select';
  import { EmptyState, Field, FormActions, Notice } from '$lib/ui';
  import FieldEditor, { blankField, editable, toDefinitions } from './FieldEditor.svelte';
  import { followsName, machineName } from './structure';
  import type { ContentType, Errors, ImageStyle, Vocabulary, Workflow } from './types';

  interface Props {
    /** The content type to edit, or nothing to create one. */
    type?: ContentType;
    fieldTypes: { id: string; label: string }[];
    vocabularies: Vocabulary[];
    /** The content types that content references may be limited to. */
    contentTypes: ContentType[];
    imageStyles?: ImageStyle[];
    workflows?: Workflow[];
    errors: Errors;
    onsave: (type: ContentType) => void;
  }
  let {
    type,
    fieldTypes,
    vocabularies,
    contentTypes,
    imageStyles = [],
    workflows = [],
    errors,
    onsave,
  }: Props = $props();

  let form = $state(
    untrack(() => ({
      id: type?.id ?? '',
      label: type?.label ?? '',
      workflow: type?.workflow ?? '',
      path_pattern: type?.path_pattern ?? '',
      description_field: type?.seo?.description_field ?? '',
      image_field: type?.seo?.image_field ?? '',
      in_sitemap: type?.seo?.in_sitemap ?? true,
      previewUrl: type?.preview_url ?? '',
      fields: editable(type?.fields ?? []),
    })),
  );

  const textTypes = ['text', 'long_text', 'rich_text'];

  let list = $state<HTMLElement | null>(null);

  /** Adds a field at the end and puts the cursor in its label. */
  async function addField() {
    form.fields.push(blankField());
    await tick();
    list?.querySelector<HTMLElement>('[data-field-card]:last-child [data-field-label]')?.focus();
  }

  function rename(label: string) {
    if (!type && followsName(form.id, form.label)) form.id = machineName(label);
    form.label = label;
  }

  function save(event: SubmitEvent) {
    event.preventDefault();
    const {
      id,
      label,
      workflow,
      previewUrl,
      fields,
      path_pattern,
      description_field,
      image_field,
      in_sitemap,
    } = $state.snapshot(form);
    onsave({
      id,
      label,
      ...(workflow ? { workflow } : {}),
      ...(path_pattern.trim() ? { path_pattern: path_pattern.trim() } : {}),
      seo: {
        ...(description_field ? { description_field } : {}),
        ...(image_field ? { image_field } : {}),
        in_sitemap,
      },
      ...(previewUrl.trim() ? { preview_url: previewUrl.trim() } : {}),
      // Settings that a field type does not use are left out.
      fields: toDefinitions(fields),
    });
  }
</script>

{#snippet heading(title: string, description: string)}
  <Card.Header>
    <h2 class="m-0 text-lg font-semibold">{title}</h2>
    <Card.Description>{description}</Card.Description>
  </Card.Header>
{/snippet}

<form onsubmit={save} class="grid max-w-none gap-6" novalidate>
  {#if errors.form}<Notice variant="error" class="my-0">{errors.form}</Notice>{/if}

  <Card.Root>
    {@render heading('Basics', 'What the content type is called, and how its content is published.')}
    <Card.Content class="grid items-start gap-5 sm:grid-cols-2">
      <Field label="Name" error={errors.label} required>
        {#snippet children(props)}
          <Input {...props} type="text" bind:value={() => form.label, rename} />
        {/snippet}
      </Field>
      <Field
        label="ID"
        description={type ? 'The ID cannot change.' : 'Made from the name until you change it.'}
        error={errors.id}
        required
      >
        {#snippet children(props)}
          <Input {...props} type="text" class="font-mono" placeholder="event" disabled={!!type} bind:value={form.id} />
        {/snippet}
      </Field>
      <Field label="Workflow" error={errors.workflow} class="sm:col-span-2">
        {#snippet children(props)}
          <NativeSelect {...props} class="w-full" bind:value={form.workflow}>
            <option value="">None: content is a draft or published</option>
            {#each workflows as workflow (workflow.id)}
              <option value={workflow.id}>{workflow.label}</option>
            {/each}
          </NativeSelect>
        {/snippet}
      </Field>
      <Field
        label="Preview address"
        description={`Where your separate frontend shows a preview. {token} is replaced by a link that works for one hour, and {path} by the path of the content. Leave it empty if the site does not use one.`}
        error={errors.preview_url}
        class="sm:col-span-2"
      >
        {#snippet children(props)}
          <Input
            {...props}
            type="url"
            placeholder="https://www.example.com/preview?token={'{token}'}"
            bind:value={form.previewUrl}
          />
        {/snippet}
      </Field>
    </Card.Content>
  </Card.Root>

  <Card.Root>
    {@render heading('Paths and search engines', 'The addresses of its content, and what search engines and sharing show.')}
    <Card.Content class="grid items-start gap-5 sm:grid-cols-2">
      <Field
        label="Path pattern (optional)"
        description="Editors do not type paths when this is set. You can use [title], [type], [year], [month], [day] and [field:field_id]."
        error={errors.path_pattern}
        class="sm:col-span-2"
      >
        {#snippet children(props)}
          <Input {...props} type="text" class="font-mono" placeholder="/blog/[year]/[title]" bind:value={form.path_pattern} />
        {/snippet}
      </Field>
      <Field label="Description for search engines" error={errors['seo.description_field']}>
        {#snippet children(props)}
          <NativeSelect {...props} class="w-full" bind:value={form.description_field}>
            <option value="">None: the editor writes it on each page</option>
            {#each form.fields.filter((field) => textTypes.includes(field.field_type)) as field (field)}
              <option value={field.name}>{field.label}</option>
            {/each}
          </NativeSelect>
        {/snippet}
      </Field>
      <Field label="Image for sharing" error={errors['seo.image_field']}>
        {#snippet children(props)}
          <NativeSelect {...props} class="w-full" bind:value={form.image_field}>
            <option value="">None</option>
            {#each form.fields.filter((field) => field.field_type === 'media') as field (field)}
              <option value={field.name}>{field.label}</option>
            {/each}
          </NativeSelect>
        {/snippet}
      </Field>
      <label class="flex min-h-6 items-center gap-2 text-sm sm:col-span-2">
        <Checkbox bind:checked={form.in_sitemap} />
        Include in the sitemap
      </label>
    </Card.Content>
  </Card.Root>

  <Card.Root>
    {@render heading('Fields', 'What editors fill in, in this order. Open a field to change it.')}
    <Card.Content class="grid gap-4">
      <div bind:this={list}>
        <FieldEditor
          bind:fields={form.fields}
          {fieldTypes}
          {contentTypes}
          {vocabularies}
          {imageStyles}
          savedCount={type?.fields.length}
          {errors}
        />
        {#if !form.fields.length}
          <EmptyState
            title="No fields yet"
            description="Content of this type has a title. Add fields for everything else it needs."
          />
        {/if}
      </div>
      <Button variant="outline" class="justify-self-start" onclick={addField}>
        <Plus aria-hidden="true" />Add field
      </Button>
    </Card.Content>
  </Card.Root>

  <FormActions class="border-t-0 pt-0">
    <Button type="submit">{type ? 'Save' : 'Create content type'}</Button>
  </FormActions>
</form>
