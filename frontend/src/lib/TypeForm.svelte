<script lang="ts">
  import { untrack } from 'svelte';
  import Field from './Field.svelte';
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

  // `saved` fields hold content, so their ID and type cannot change.
  let form = $state(
    untrack(() => ({
      id: type?.id ?? '',
      label: type?.label ?? '',
      workflow: type?.workflow ?? '',
      fields: (type?.fields ?? []).map((field) => ({
        ...field,
        options: field.options ?? [],
        content_types: field.content_types ?? [],
        saved: true,
      })),
    })),
  );

  function addField() {
    form.fields.push({
      name: '',
      label: '',
      field_type: 'text',
      required: false,
      multiple: false,
      vocabulary: null,
      options: [],
      content_types: [],
      image_style: null,
      saved: false,
    });
  }

  function moveUp(index: number) {
    const [field] = form.fields.splice(index, 1);
    form.fields.splice(index - 1, 0, field);
  }

  function save(event: SubmitEvent) {
    event.preventDefault();
    const { id, label, workflow, fields } = $state.snapshot(form);
    onsave({
      id,
      label,
      ...(workflow ? { workflow } : {}),
      // Settings that a field type does not use are left out.
      fields: fields.map(({ saved, options, content_types, ...field }) => ({
        ...field,
        ...(field.field_type === 'list' ? { options } : {}),
        ...(field.field_type === 'content' ? { content_types } : {}),
      })),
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
  {#each form.fields as field, index (field)}
    <fieldset class="card">
      <legend>Field {index + 1}</legend>
      <Field label="Label" error={errors[`fields.${index}.label`]}>
        <input type="text" bind:value={field.label} />
      </Field>
      <Field label="Field ID" error={errors[`fields.${index}.name`]}>
        <input type="text" disabled={field.saved} bind:value={field.name} />
      </Field>
      <Field label="Type" error={errors[`fields.${index}.field_type`]}>
        <select
          disabled={field.saved}
          bind:value={field.field_type}
          onchange={() => {
            if (field.field_type !== 'media') field.image_style = null;
          }}
        >
          {#each fieldTypes as option (option.id)}
            <option value={option.id}>{option.label}</option>
          {/each}
        </select>
      </Field>
      {#if field.field_type === 'term'}
        <Field label="Vocabulary" error={errors[`fields.${index}.vocabulary`]}>
          <select disabled={field.saved} bind:value={field.vocabulary}>
            {#each vocabularies as option (option.id)}
              <option value={option.id}>{option.label}</option>
            {/each}
          </select>
        </Field>
      {/if}
      {#if field.field_type === 'media'}
        <Field label="Image style" error={errors[`fields.${index}.image_style`]}>
          <select bind:value={field.image_style}>
            <option value={null}>Several sizes, chosen by the browser</option>
            {#each imageStyles as option (option.id)}
              <option value={option.id}>{option.label}</option>
            {/each}
          </select>
        </Field>
      {/if}
      {#if field.field_type === 'list'}
        <fieldset class="field">
          <legend>Options</legend>
          {#each field.options as option, optionIndex}
            <div class="row">
              <input
                type="text"
                aria-label={`Option ${optionIndex + 1} label`}
                placeholder="Label"
                bind:value={option.label}
              />
              <input
                type="text"
                aria-label={`Option ${optionIndex + 1} key`}
                placeholder="key"
                bind:value={option.key}
              />
              <button type="button" class="plain" onclick={() => field.options.splice(optionIndex, 1)}>
                Remove
              </button>
            </div>
          {/each}
          <button
            type="button"
            class="secondary"
            onclick={() => field.options.push({ key: '', label: '' })}
          >
            Add option
          </button>
          <span class="muted">Keys use lowercase letters, digits and underscores.</span>
          {#if errors[`fields.${index}.options`]}
            <span class="error" role="alert">{errors[`fields.${index}.options`]}</span>
          {/if}
        </fieldset>
      {/if}
      {#if field.field_type === 'content'}
        <fieldset class="field">
          <legend>Content types to choose from</legend>
          {#each contentTypes as option (option.id)}
            <label class="check">
              <input
                type="checkbox"
                value={option.id}
                bind:group={field.content_types}
              />
              {option.label}
            </label>
          {/each}
          <span class="muted">Choose none to allow any content.</span>
          {#if errors[`fields.${index}.content_types`]}
            <span class="error" role="alert">{errors[`fields.${index}.content_types`]}</span>
          {/if}
        </fieldset>
      {/if}
      <div class="row">
        <label class="check"><input type="checkbox" bind:checked={field.required} /> Required</label>
        <label class="check">
          <input type="checkbox" bind:checked={field.multiple} /> Several values
        </label>
        {#if index > 0}
          <button type="button" class="plain" onclick={() => moveUp(index)}>Move up</button>
        {/if}
        <button type="button" class="plain" onclick={() => form.fields.splice(index, 1)}>
          Remove
        </button>
      </div>
    </fieldset>
  {/each}
  {#if type && form.fields.filter((field) => field.saved).length < type.fields.length}
    <p class="error">Existing content will lose the fields you removed.</p>
  {/if}
  <div class="row">
    <button type="button" class="secondary" onclick={addField}>Add field</button>
    <button>{type ? 'Save' : 'Create content type'}</button>
  </div>
</form>
