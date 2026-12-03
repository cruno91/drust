<script lang="ts">
  import { router } from '@inertiajs/svelte';
  import Field from '../lib/Field.svelte';
  import type { Errors } from '../lib/types';

  interface FieldDefinition {
    name: string;
    label: string;
    field_type: string;
    required: boolean;
    multiple: boolean;
  }
  interface ContentType {
    id: string;
    label: string;
    fields: FieldDefinition[];
  }
  interface Props {
    types: ContentType[];
    fieldTypes: { id: string; label: string }[];
    errors: Errors;
  }
  let { types, fieldTypes, errors }: Props = $props();

  const blank = (): ContentType => ({ id: '', label: '', fields: [] });
  let form = $state(blank());

  function addField() {
    form.fields.push({ name: '', label: '', field_type: 'text', required: false, multiple: false });
  }

  function create(event: SubmitEvent) {
    event.preventDefault();
    router.post('/admin/types', $state.snapshot(form) as any, {
      onSuccess: () => (form = blank()),
    });
  }
</script>

<svelte:head><title>Content types | Rustpal</title></svelte:head>

<h1>Content types</h1>
<ul>
  {#each types as type (type.id)}
    <li>
      <strong>{type.label}</strong>
      <span class="muted">{type.fields.map((field) => field.label).join(', ') || 'No fields'}</span>
    </li>
  {/each}
</ul>

<h2>Add a content type</h2>
<form onsubmit={create}>
  <Field label="Name" error={errors.label}><input type="text" bind:value={form.label} /></Field>
  <Field label="ID" error={errors.id}>
    <input type="text" placeholder="event" bind:value={form.id} />
  </Field>
  {#each form.fields as field, index}
    <fieldset class="card">
      <legend>Field {index + 1}</legend>
      <Field label="Label" error={errors[`fields.${index}.label`]}>
        <input type="text" bind:value={field.label} />
      </Field>
      <Field label="Field ID" error={errors[`fields.${index}.name`]}>
        <input type="text" bind:value={field.name} />
      </Field>
      <Field label="Type" error={errors[`fields.${index}.field_type`]}>
        <select bind:value={field.field_type}>
          {#each fieldTypes as type (type.id)}<option value={type.id}>{type.label}</option>{/each}
        </select>
      </Field>
      <div class="row">
        <label class="check"><input type="checkbox" bind:checked={field.required} /> Required</label>
        <label class="check">
          <input type="checkbox" bind:checked={field.multiple} /> Several values
        </label>
        <button type="button" class="plain" onclick={() => form.fields.splice(index, 1)}>
          Remove
        </button>
      </div>
    </fieldset>
  {/each}
  <div class="row">
    <button type="button" class="secondary" onclick={addField}>Add field</button>
    <button>Create content type</button>
  </div>
</form>
