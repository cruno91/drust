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
    /** How many people have filled in each saved field. */
    answers: Record<string, number>;
    errors: Errors;
  }
  let { settings, fieldTypes, contentTypes, answers, errors }: Props = $props();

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

  // Removing a field deletes what people entered in it, which has to be confirmed.
  const removed = $derived(
    original.fields.filter(
      (field) => answers[field.name] && !form.fields.some((other) => other.name === field.name),
    ),
  );
  let confirmed = $state(false);

  function addField() {
    form.fields.push(blankField());
  }

  function save(event: SubmitEvent) {
    event.preventDefault();
    const changed = $state.snapshot(form);
    router.post('/admin/people/settings', {
      original,
      remove: removed.map((field) => field.name),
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
    {errors}
  />
  {#each removed as field (field.name)}
    <p class="error" role="alert">
      {answers[field.name] === 1 ? '1 person has' : `${answers[field.name]} people have`} filled in {field.label}.
      Their answers will be deleted.
    </p>
  {/each}
  {#if removed.length}
    <label class="check">
      <input type="checkbox" bind:checked={confirmed} /> Delete their answers
    </label>
  {/if}
  <div class="row">
    <button type="button" class="secondary" onclick={addField}>Add field</button>
    <button disabled={removed.length > 0 && !confirmed}>Save</button>
  </div>
</form>
