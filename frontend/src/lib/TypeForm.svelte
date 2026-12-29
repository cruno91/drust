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
      previewUrl: type?.preview_url ?? '',
      fields: editable(type?.fields ?? []),
    })),
  );

  function addField() {
    form.fields.push(blankField());
  }

  function save(event: SubmitEvent) {
    event.preventDefault();
    const { id, label, workflow, previewUrl, fields } = $state.snapshot(form);
    onsave({
      id,
      label,
      ...(workflow ? { workflow } : {}),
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
