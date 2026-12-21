<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link, router } from '@inertiajs/svelte';
  import { untrack } from 'svelte';
  import Field from '../lib/Field.svelte';
  import type { Errors } from '../lib/types';

  interface ProfileField {
    name: string;
    label: string;
    field_type: string;
    required: boolean;
    multiple: boolean;
    vocabulary: string | null;
  }
  interface Settings {
    registration: 'admins_only' | 'visitors' | 'visitors_with_approval';
    fields: ProfileField[];
  }
  interface Props {
    settings: Settings;
    fieldTypes: { id: string; label: string }[];
    errors: Errors;
  }
  let { settings, fieldTypes, errors }: Props = $props();

  // Kept as it was when the form opened, so that the server can tell whether
  // someone else has changed it since.
  const original = untrack(() => $state.snapshot(settings));
  let form = $state(untrack(() => $state.snapshot(settings)));

  const modes = [
    ['admins_only', 'Only administrators add people'],
    ['visitors', 'Visitors can register, after confirming their email address'],
    ['visitors_with_approval', 'Visitors can register, and an administrator approves them'],
  ] as const;

  function addField() {
    form.fields.push({
      name: '',
      label: '',
      field_type: 'text',
      required: false,
      multiple: false,
      vocabulary: null,
    });
  }

  function save(event: SubmitEvent) {
    event.preventDefault();
    router.post('/admin/people/settings', { original, changed: $state.snapshot(form) } as any);
  }
</script>

<Title text="Account settings" />

<h1>Account settings</h1>
<p><Link href="/admin/people">Back to people</Link></p>
<form onsubmit={save}>
  {#if errors.form}<p class="error" role="alert">{errors.form}</p>{/if}
  <fieldset class="field">
    <legend>Who can create an account</legend>
    {#each modes as [value, label] (value)}
      <label class="check">
        <input type="radio" name="registration" {value} bind:group={form.registration} />
        {label}
      </label>
    {/each}
  </fieldset>

  <h2>Profile fields</h2>
  <p class="muted">What people can say about themselves on their account page.</p>
  {#each form.fields as field, index (field)}
    <fieldset class="card">
      <legend>Field {index + 1}</legend>
      <Field label="Label" error={errors[`fields.${index}.label`]}>
        <input type="text" bind:value={field.label} />
      </Field>
      <Field label="Field ID" error={errors[`fields.${index}.name`]}>
        <input type="text" placeholder="about_me" bind:value={field.name} />
      </Field>
      <Field label="Type" error={errors[`fields.${index}.field_type`]}>
        <select bind:value={field.field_type}>
          {#each fieldTypes as option (option.id)}
            <option value={option.id}>{option.label}</option>
          {/each}
        </select>
      </Field>
      <div class="row">
        <label class="check"><input type="checkbox" bind:checked={field.required} /> Required</label>
        <button type="button" class="plain" onclick={() => form.fields.splice(index, 1)}>
          Remove
        </button>
      </div>
    </fieldset>
  {/each}
  <div class="row">
    <button type="button" class="secondary" onclick={addField}>Add field</button>
    <button>Save</button>
  </div>
</form>
