<script lang="ts">
  import { untrack } from 'svelte';
  import Field from './Field.svelte';
  import FieldEditor, { blankField, editable, toDefinitions } from './FieldEditor.svelte';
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

  function addField() {
    form.fields.push(blankField());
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

<form onsubmit={save}>
  {#if errors.form}<p class="error" role="alert">{errors.form}</p>{/if}
  <Field label="Name" error={errors.label}><input type="text" bind:value={form.label} /></Field>
  <Field label="ID" error={errors.id}>
    <input type="text" placeholder="event" disabled={!!type} bind:value={form.id} />
  </Field>
  <Field label="Workflow" error={errors.workflow}>
    <select bind:value={form.workflow}>
      <option value="">None: content is a draft or published</option>
      {#each workflows as workflow (workflow.id)}
        <option value={workflow.id}>{workflow.label}</option>
      {/each}
    </select>
  </Field>
  <Field label="Path pattern (optional)" error={errors.path_pattern}>
    <input type="text" placeholder="/blog/[year]/[title]" bind:value={form.path_pattern} />
  </Field>
  <p class="muted">
    Editors do not type paths when this is set. You can use [title], [type], [year], [month], [day]
    and [field:field_id].
  </p>
  <Field label="Description for search engines" error={errors['seo.description_field']}>
    <select bind:value={form.description_field}>
      <option value="">None: the editor writes it on each page</option>
      {#each form.fields.filter((field) => ['text', 'long_text', 'rich_text'].includes(field.field_type)) as field (field)}
        <option value={field.name}>{field.label}</option>
      {/each}
    </select>
  </Field>
  <Field label="Image for sharing" error={errors['seo.image_field']}>
    <select bind:value={form.image_field}>
      <option value="">None</option>
      {#each form.fields.filter((field) => field.field_type === 'media') as field (field)}
        <option value={field.name}>{field.label}</option>
      {/each}
    </select>
  </Field>
  <label class="check">
    <input type="checkbox" bind:checked={form.in_sitemap} />
    Include in the sitemap
  </label>
  <Field label="Preview address" error={errors.preview_url}>
    <input
      type="url"
      placeholder="https://www.example.com/preview?token={'{token}'}"
      bind:value={form.previewUrl}
    />
    <p class="muted">
      Where your separate frontend shows a preview. {'{token}'} is replaced by a link that works for
      one hour, and {'{path}'} by the path of the content. Leave it empty if the site does not use
      one.
    </p>
  </Field>
  <FieldEditor
    bind:fields={form.fields}
    {fieldTypes}
    {contentTypes}
    {vocabularies}
    {imageStyles}
    savedCount={type?.fields.length}
    {errors}
  />
  <div class="row">
    <button type="button" class="secondary" onclick={addField}>Add field</button>
    <button>{type ? 'Save' : 'Create content type'}</button>
  </div>
</form>
