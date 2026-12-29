<script module lang="ts">
  import type { FieldDefinition, ListOption } from './types';

  /** A field as the form edits it. Fields that are `saved` hold values, so their ID and type cannot change. */
  export interface EditableField extends FieldDefinition {
    options: ListOption[];
    content_types: string[];
    saved: boolean;
  }

  /** What is sent to the server: settings that a field type does not use are left out. */
  export function toDefinitions(fields: EditableField[]): FieldDefinition[] {
    return fields.map(({ saved, options, content_types, ...field }) => ({
      ...field,
      ...(field.field_type === 'list' ? { options } : {}),
      ...(field.field_type === 'content' ? { content_types } : {}),
    }));
  }

  export function editable(fields: FieldDefinition[]): EditableField[] {
    return fields.map((field) => ({
      ...field,
      options: field.options ?? [],
      content_types: field.content_types ?? [],
      saved: true,
    }));
  }

  export function blankField(): EditableField {
    return {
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
    };
  }
</script>

<script lang="ts">
  import Field from './Field.svelte';
  import type { Errors, ImageStyle, Vocabulary } from './types';

  interface Props {
    fields: EditableField[];
    fieldTypes: { id: string; label: string }[];
    /** The content types that content references may be limited to. */
    contentTypes: { id: string; label: string }[];
    vocabularies?: Vocabulary[];
    imageStyles?: ImageStyle[];
    /** How many fields were saved when the form opened, to warn about removed ones. */
    savedCount?: number;
    /** What is lost when a saved field is removed. */
    removalWarning?: string;
    errors: Errors;
  }
  let {
    fields = $bindable(),
    fieldTypes,
    contentTypes,
    vocabularies = [],
    imageStyles = [],
    savedCount,
    removalWarning = 'Existing content will lose the fields you removed.',
    errors,
  }: Props = $props();

  function moveUp(index: number) {
    const [field] = fields.splice(index, 1);
    fields.splice(index - 1, 0, field);
  }
</script>

{#each fields as field, index (field)}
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
            <input type="checkbox" value={option.id} bind:group={field.content_types} />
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
      <button type="button" class="plain" onclick={() => fields.splice(index, 1)}>Remove</button>
    </div>
  </fieldset>
{/each}
{#if savedCount !== undefined && fields.filter((field) => field.saved).length < savedCount}
  <p class="error">{removalWarning}</p>
{/if}
