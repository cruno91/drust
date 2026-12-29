<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link, router } from '@inertiajs/svelte';
  import { untrack } from 'svelte';
  import FieldEditor, { blankField, editable, toDefinitions } from '../lib/FieldEditor.svelte';
  import type { Errors, FieldDefinition } from '../lib/types';

  interface Settings {
    registration: 'admins_only' | 'visitors' | 'visitors_with_approval';
    fields: FieldDefinition[];
  }
  interface Props {
    settings: Settings;
    fieldTypes: { id: string; label: string }[];
    /** The content types that content references may be limited to. */
    contentTypes: { id: string; label: string }[];
    errors: Errors;
  }
  let { settings, fieldTypes, contentTypes, errors }: Props = $props();

  // Kept as it was when the form opened, so that the server can tell whether
  // someone else has changed it since.
  const original = untrack(() => $state.snapshot(settings));
  let form = $state(
    untrack(() => ({
      registration: settings.registration,
      fields: editable(settings.fields),
    })),
  );

  const modes = [
    ['admins_only', 'Only administrators add people'],
    ['visitors', 'Visitors can register, after confirming their email address'],
    ['visitors_with_approval', 'Visitors can register, and an administrator approves them'],
  ] as const;

  function addField() {
    form.fields.push(blankField());
  }

  function save(event: SubmitEvent) {
    event.preventDefault();
    const changed = $state.snapshot(form);
    router.post('/admin/people/settings', {
      original,
      changed: { ...changed, fields: toDefinitions(changed.fields) },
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

  <h2>Profile fields</h2>
  <p class="muted">What people can say about themselves on their account page.</p>
  <FieldEditor
    bind:fields={form.fields}
    {fieldTypes}
    {contentTypes}
    savedCount={original.fields.length}
    removalWarning="People will lose what they entered in the fields you removed."
    {errors}
  />
  <div class="row">
    <button type="button" class="secondary" onclick={addField}>Add field</button>
    <button>Save</button>
  </div>
</form>
