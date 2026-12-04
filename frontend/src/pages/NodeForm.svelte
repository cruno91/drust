<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { router } from '@inertiajs/svelte';
  import { untrack } from 'svelte';
  import Field from '../lib/Field.svelte';
  import FieldInput from '../lib/FieldInput.svelte';
  import { emptyValue } from '../lib/fields';
  import type { Errors, FieldValue, FormField, MediaItem, State } from '../lib/types';

  interface Props {
    action: string;
    type: { label: string; fields: FormField[] };
    node: {
      id: number | null;
      title: string;
      state: State;
      alias: string;
      fields: Record<string, FieldValue[]>;
      revision: number | null;
    };
    /** Files that the content already uses. */
    media: MediaItem[];
    errors: Errors;
  }
  let { action, type, node, media, errors }: Props = $props();

  const empty = (field: FormField) => (field.multiple ? [] : [emptyValue(field)]);
  // The form keeps what the person typed, so it only reads the props once.
  let form = $state(
    untrack(() => ({
      title: node.title,
      state: node.state,
      alias: node.alias,
      revision: node.revision,
      fields: Object.fromEntries(
        type.fields.map((field) => {
          const values = node.fields[field.name];
          return [field.name, values?.length ? values : empty(field)];
        }),
      ),
    })),
  );
  let saving = $state(false);

  function save(event: SubmitEvent) {
    event.preventDefault();
    const fields = Object.fromEntries(
      Object.entries(form.fields).map(([name, values]) => [
        name,
        values.filter(({ value }) => value !== null && value !== undefined),
      ]),
    );
    // A copy, because the request cannot contain Svelte's reactive objects.
    router.post(action, $state.snapshot({ ...form, fields }), {
      onStart: () => (saving = true),
      onFinish: () => (saving = false),
    });
  }
</script>

<Title text={`${node.id ? 'Edit' : 'Add'} ${type.label}`} />

<h1>{node.id ? 'Edit' : 'Add'} {type.label.toLowerCase()}</h1>
<form onsubmit={save}>
  {#if errors.form}<p class="error" role="alert">{errors.form}</p>{/if}
  <Field label="Title" error={errors.title}>
    <input type="text" bind:value={form.title} />
  </Field>
  {#each type.fields as field (field.name)}
    <FieldInput
      {field}
      {media}
      bind:values={form.fields[field.name]}
      error={errors[`fields.${field.name}`]}
    />
  {/each}
  <Field label="Path (optional)" error={errors.alias}>
    <input type="text" placeholder="/about" bind:value={form.alias} />
  </Field>
  <label class="check">
    <input
      type="checkbox"
      checked={form.state === 'published'}
      onchange={(event) => (form.state = event.currentTarget.checked ? 'published' : 'draft')}
    />
    Published
  </label>
  <button disabled={saving}>Save</button>
</form>
