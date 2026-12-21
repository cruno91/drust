<script lang="ts">
  import { untrack } from 'svelte';
  import Field from './Field.svelte';
  import type { Errors, Workflow } from './types';

  interface Props {
    /** The workflow to edit, or nothing to create one. */
    workflow?: Workflow;
    errors: Errors;
    onsave: (workflow: Workflow) => void;
  }
  let { workflow, errors, onsave }: Props = $props();

  // A state that is already saved keeps its ID, because content refers to it.
  let form = $state(
    untrack(() => ({
      id: workflow?.id ?? '',
      label: workflow?.label ?? '',
      initial: workflow?.initial ?? 'draft',
      states: (workflow?.states ?? [
        { id: 'draft', label: 'Draft', published: false, live: false },
        { id: 'published', label: 'Published', published: true, live: true },
      ]).map((state) => ({ ...state, saved: !!workflow })),
      transitions: (
        workflow?.transitions ?? [
          { id: 'create_draft', label: 'Save as draft', from: ['draft', 'published'], to: 'draft' },
          { id: 'publish', label: 'Publish', from: ['draft', 'published'], to: 'published' },
        ]
      ).map((transition) => ({ ...transition, saved: !!workflow })),
    })),
  );

  function addState() {
    form.states.push({ id: '', label: '', published: false, live: false, saved: false });
  }

  function addTransition() {
    form.transitions.push({ id: '', label: '', from: [], to: '', saved: false });
  }

  function toggle(from: string[], id: string, on: boolean) {
    const at = from.indexOf(id);
    if (on && at < 0) from.push(id);
    if (!on && at >= 0) from.splice(at, 1);
  }

  function save(event: SubmitEvent) {
    event.preventDefault();
    const { id, label, initial, states, transitions } = $state.snapshot(form);
    onsave({
      id,
      label,
      initial,
      states: states.map(({ saved, ...state }) => state),
      transitions: transitions.map(({ saved, ...transition }) => transition),
    });
  }
</script>

<form onsubmit={save}>
  {#if errors.form}<p class="error" role="alert">{errors.form}</p>{/if}
  <Field label="Name" error={errors.label}><input type="text" bind:value={form.label} /></Field>
  <Field label="ID" error={errors.id}>
    <input type="text" placeholder="legal" disabled={!!workflow} bind:value={form.id} />
  </Field>

  <h2>States</h2>
  <p class="muted">
    Content is in one state at a time. People see content in a published state. Content in a state
    that goes live replaces what is shown now; a draft waits beside it instead.
  </p>
  {#if errors.states}<p class="error" role="alert">{errors.states}</p>{/if}
  {#each form.states as state, index (state)}
    <fieldset class="card">
      <legend>{state.label || `State ${index + 1}`}</legend>
      <Field label="Name" error={errors[`states.${index}.label`]}>
        <input type="text" bind:value={state.label} />
      </Field>
      <Field label="State ID" error={errors[`states.${index}.id`]}>
        <input type="text" placeholder="legal_review" disabled={state.saved} bind:value={state.id} />
      </Field>
      <label class="check">
        <input
          type="checkbox"
          bind:checked={state.published}
          onchange={() => {
            if (state.published) state.live = true;
          }}
        />
        Published: visitors can see it
      </label>
      <label class="check">
        <input type="checkbox" disabled={state.published} bind:checked={state.live} />
        Goes live: saving it replaces the page that is shown now
      </label>
      {#if errors[`states.${index}.live`]}
        <p class="error" role="alert">{errors[`states.${index}.live`]}</p>
      {/if}
      <button type="button" class="plain" onclick={() => form.states.splice(index, 1)}>
        Remove
      </button>
    </fieldset>
  {/each}
  <button type="button" class="secondary" onclick={addState}>Add a state</button>

  <Field label="New content starts as" error={errors.initial}>
    <select bind:value={form.initial}>
      {#each form.states.filter((state) => state.id) as state (state)}
        <option value={state.id}>{state.label || state.id}</option>
      {/each}
    </select>
  </Field>

  <h2>Transitions</h2>
  <p class="muted">
    A transition is a way to move content to another state. Each one has its own permission, so
    that you can choose who may use it. Saving content again in the state it is in needs a
    transition from that state to itself.
  </p>
  {#each form.transitions as transition, index (transition)}
    <fieldset class="card">
      <legend>{transition.label || `Transition ${index + 1}`}</legend>
      <Field label="Button text" error={errors[`transitions.${index}.label`]}>
        <input type="text" bind:value={transition.label} />
      </Field>
      <Field label="Transition ID" error={errors[`transitions.${index}.id`]}>
        <input
          type="text"
          placeholder="send_to_legal"
          disabled={transition.saved}
          bind:value={transition.id}
        />
      </Field>
      <fieldset>
        <legend>From</legend>
        {#each form.states.filter((state) => state.id) as state (state)}
          <label class="check">
            <input
              type="checkbox"
              checked={transition.from.includes(state.id)}
              onchange={(event) => toggle(transition.from, state.id, event.currentTarget.checked)}
            />
            {state.label || state.id}
          </label>
        {/each}
        {#if errors[`transitions.${index}.from`]}
          <p class="error" role="alert">{errors[`transitions.${index}.from`]}</p>
        {/if}
      </fieldset>
      <Field label="To" error={errors[`transitions.${index}.to`]}>
        <select bind:value={transition.to}>
          <option value="">Choose a state</option>
          {#each form.states.filter((state) => state.id) as state (state)}
            <option value={state.id}>{state.label || state.id}</option>
          {/each}
        </select>
      </Field>
      <button type="button" class="plain" onclick={() => form.transitions.splice(index, 1)}>
        Remove
      </button>
    </fieldset>
  {/each}
  <button type="button" class="secondary" onclick={addTransition}>Add a transition</button>

  <div class="row"><button>{workflow ? 'Save' : 'Add workflow'}</button></div>
</form>
