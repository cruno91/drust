<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { router } from '@inertiajs/svelte';
  import { untrack } from 'svelte';
  import Field from '../lib/Field.svelte';
  import FieldInput from '../lib/FieldInput.svelte';
  import { emptyValue } from '../lib/fields';
  import type {
    Errors,
    FieldValue,
    FormField,
    LinkedContent,
    MediaItem,
    State,
    StateChange,
  } from '../lib/types';

  interface Props {
    action: string;
    /** How the type makes paths, if it does. */
    pattern?: string | null;
    autoAlias?: boolean;
    type: { id?: string; label: string; fields: FormField[] };
    node: {
      id: number | null;
      title: string;
      state: State;
      alias: string;
      fields: Record<string, FieldValue[]>;
      revision: number | null;
    };
    /** Ways to save moderated content, or null if it is not moderated. */
    states: StateChange[] | null;
    /** Files that the content already uses. */
    media: MediaItem[];
    /** Titles of the content that fields already refer to. */
    content: LinkedContent[];
    errors: Errors;
  }
  let { action, pattern, autoAlias, type, node, states, media, content, errors }: Props =
    $props();

  const empty = (field: FormField) => (field.multiple ? [] : [emptyValue(field)]);
  // The form keeps what the person typed, so it only reads the props once.
  let form = $state(
    untrack(() => ({
      title: node.title,
      state: node.state,
      alias: node.alias,
      auto_alias: autoAlias ?? false,
      revision: node.revision,
      note: '',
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
    const button = event.submitter as HTMLButtonElement | null;
    if (states) form.state = (button?.value as State) || states[0]?.state;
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

  /** Shows the page as it would look, in a new tab, without saving. */
  function preview() {
    const fields = Object.fromEntries(
      Object.entries(form.fields).map(([name, values]) => [
        name,
        values.filter(({ value }) => value !== null && value !== undefined),
      ]),
    );
    const data = JSON.stringify($state.snapshot({ ...form, fields }));
    const sender = document.createElement('form');
    sender.method = 'post';
    sender.action = node.id ? `/node/${node.id}/preview` : `/node/add/${type.id}/preview`;
    sender.target = '_blank';
    const input = document.createElement('input');
    input.type = 'hidden';
    input.name = 'data';
    input.value = data;
    sender.append(input);
    document.body.append(sender);
    sender.submit();
    sender.remove();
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
      {content}
      bind:values={form.fields[field.name]}
      error={errors[`fields.${field.name}`]}
    />
  {/each}
  {#if pattern}
    <label class="check">
      <input type="checkbox" bind:checked={form.auto_alias} />
      Make the path from the title
    </label>
  {/if}
  <Field label="Path (optional)" error={errors.alias}>
    <input
      type="text"
      placeholder="/about"
      disabled={form.auto_alias}
      bind:value={form.alias}
    />
  </Field>
  {#if form.auto_alias}
    <p class="muted">The path is made when you save, from the pattern {pattern}.</p>
  {/if}
  {#if node.id || states}
    <Field label="Note for the team (optional)">
      <input type="text" placeholder="Please check the dates" bind:value={form.note} />
    </Field>
  {/if}
  {#if errors.state}<p class="error" role="alert">{errors.state}</p>{/if}
  {#if states}
    <div class="row">
      {#each states as change (change.state)}
        <button value={change.state} class={change.published ? '' : 'secondary'} disabled={saving}>
          {change.label}
        </button>
      {/each}
    </div>
  {:else}
    <label class="check">
      <input
        type="checkbox"
        checked={form.state === 'published'}
        onchange={(event) => (form.state = event.currentTarget.checked ? 'published' : 'draft')}
      />
      Published
    </label>
    <button disabled={saving}>Save</button>
  {/if}
  <p><button type="button" class="secondary" onclick={preview}>Preview in a new tab</button></p>
</form>
