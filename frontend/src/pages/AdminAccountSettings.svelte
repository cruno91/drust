<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link, router } from '@inertiajs/svelte';
  import { untrack } from 'svelte';
  import Field from '../lib/Field.svelte';
  import type { Errors, ListOption, Role } from '../lib/types';

  interface ProfileField {
    name: string;
    label: string;
    field_type: string;
    required: boolean;
    multiple: boolean;
    vocabulary: string | null;
    options: ListOption[];
    content_types: string[];
  }
  interface Settings {
    registration: 'admins_only' | 'visitors' | 'visitors_with_approval';
    two_factor_roles?: string[];
    fields: ProfileField[];
  }
  interface Props {
    settings: Settings;
    roles: Role[];
    secretKeySet: boolean;
    fieldTypes: { id: string; label: string }[];
    /** The content types that content references may be limited to. */
    contentTypes: { id: string; label: string }[];
    errors: Errors;
  }
  let { settings, roles, secretKeySet, fieldTypes, contentTypes, errors }: Props = $props();

  // Kept as it was when the form opened, so that the server can tell whether
  // someone else has changed it since.
  const original = untrack(() => $state.snapshot(settings));
  let form = $state(
    untrack(() => {
      const copy = $state.snapshot(settings);
      // Settings that a field type does not use are not saved, so they are missing.
      copy.two_factor_roles = copy.two_factor_roles ?? [];
      copy.fields = copy.fields.map((field) => ({
        ...field,
        options: field.options ?? [],
        content_types: field.content_types ?? [],
      }));
      return copy;
    }),
  );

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
      options: [],
      content_types: [],
    });
  }

  function save(event: SubmitEvent) {
    event.preventDefault();
    const changed = $state.snapshot(form);
    router.post('/admin/people/settings', {
      original,
      changed: {
        ...changed,
        fields: changed.fields.map(({ options, content_types, ...field }) => ({
          ...field,
          ...(field.field_type === 'list' ? { options } : {}),
          ...(field.field_type === 'content' ? { content_types } : {}),
        })),
      },
    } as any);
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

  <fieldset class="field">
    <legend>Roles that must use two-factor login</legend>
    {#each roles.filter((role) => role.id !== 'anonymous') as role (role.id)}
      <label class="check">
        <input
          type="checkbox"
          value={role.id}
          bind:group={form.two_factor_roles}
          disabled={!secretKeySet && !form.two_factor_roles?.includes(role.id)}
        />
        {role.label}
      </label>
    {/each}
    {#if errors.two_factor_roles}
      <span class="error" role="alert">{errors.two_factor_roles}</span>
    {/if}
    {#if !secretKeySet}
      <p class="muted">Set SECRET_KEY on the server to turn this on.</p>
    {:else}
      <p class="muted">
        People with these roles are asked to set up an authenticator app, and cannot do anything
        else until they have.
      </p>
    {/if}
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
