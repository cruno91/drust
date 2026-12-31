<script lang="ts">
  import Plus from '@lucide/svelte/icons/plus';
  import { tick, untrack } from 'svelte';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Checkbox } from '$lib/components/ui/checkbox';
  import { Input } from '$lib/components/ui/input';
  import { NativeSelect } from '$lib/components/ui/native-select';
  import { EmptyState, Field, Fieldset, FormActions, Notice } from '$lib/ui';
  import { followsName, machineName } from './structure';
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

  let stateList = $state<HTMLElement | null>(null);
  let transitionList = $state<HTMLElement | null>(null);

  /** Puts the cursor in the first field of the last card of a list. */
  async function focusLast(list: HTMLElement | null) {
    await tick();
    list?.querySelector<HTMLElement>(':scope > :last-child input')?.focus();
  }

  function addState() {
    form.states.push({ id: '', label: '', published: false, live: false, saved: false });
    focusLast(stateList);
  }

  function addTransition() {
    form.transitions.push({ id: '', label: '', from: [], to: '', saved: false });
    focusLast(transitionList);
  }

  /** A new thing's ID follows its name, until someone types an ID of their own. */
  function named(item: { id: string; label: string; saved?: boolean }, label: string, isNew = !item.saved) {
    if (isNew && followsName(item.id, item.label)) item.id = machineName(label);
    item.label = label;
  }

  const ready = $derived(form.states.filter((state) => state.id));
  const stateName = (id: string) => {
    const state = form.states.find((state) => state.id === id);
    return state?.label || id;
  };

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

<form onsubmit={save} class="grid max-w-none gap-6" novalidate>
  {#if errors.form}<Notice variant="error" class="my-0">{errors.form}</Notice>{/if}

  <Card.Root>
    <Card.Header>
      <h2 class="m-0 text-lg font-semibold">Basics</h2>
      <Card.Description>What the workflow is called, and where new content starts.</Card.Description>
    </Card.Header>
    <Card.Content class="grid items-start gap-5 sm:grid-cols-2">
      <Field label="Name" error={errors.label} required>
        {#snippet children(props)}
          <Input {...props} type="text" bind:value={() => form.label, (label) => named(form, label, !workflow)} />
        {/snippet}
      </Field>
      <Field
        label="ID"
        description={workflow ? 'The ID cannot change.' : 'Made from the name until you change it.'}
        error={errors.id}
        required
      >
        {#snippet children(props)}
          <Input {...props} type="text" class="font-mono" placeholder="legal" disabled={!!workflow} bind:value={form.id} />
        {/snippet}
      </Field>
      <Field label="New content starts as" error={errors.initial} class="sm:col-span-2">
        {#snippet children(props)}
          <NativeSelect {...props} class="w-full" bind:value={form.initial}>
            {#each ready as state (state)}
              <option value={state.id}>{state.label || state.id}</option>
            {/each}
          </NativeSelect>
        {/snippet}
      </Field>
    </Card.Content>
  </Card.Root>

  <Card.Root>
    <Card.Header>
      <h2 class="m-0 text-lg font-semibold">States</h2>
      <Card.Description>
        Content is in one state at a time. People see content in a published state. Content in a state that goes live
        replaces what is shown now; a draft waits beside it instead.
      </Card.Description>
    </Card.Header>
    <Card.Content class="grid gap-4">
      {#if errors.states}<Notice variant="error" class="my-0">{errors.states}</Notice>{/if}
      <ul class="m-0 grid list-none gap-3 p-0" data-slot="state-list" bind:this={stateList}>
        {#each form.states as state, index (state)}
          {const name = $derived(state.label || `State ${index + 1}`)}
          <li class="grid gap-4 rounded-lg border p-4">
            <div class="flex flex-wrap items-center gap-2">
              <h3 class="m-0 min-w-0 flex-1 basis-40 text-base font-semibold">{name}</h3>
              {#if state.published}<Badge>Published</Badge>{:else if state.live}<Badge variant="secondary">Goes live</Badge>{:else}<Badge variant="outline">Not published</Badge>{/if}
              {#if state.id && state.id === form.initial}<Badge variant="outline">Where new content starts</Badge>{/if}
              <Button variant="ghost" size="sm" class="text-destructive" onclick={() => form.states.splice(index, 1)}>
                Remove<span class="sr-only"> {name}</span>
              </Button>
            </div>
            <div class="grid items-start gap-4 sm:grid-cols-2">
              <Field label="Name" error={errors[`states.${index}.label`]}>
                {#snippet children(props)}
                  <Input {...props} type="text" bind:value={() => state.label, (label) => named(state, label)} />
                {/snippet}
              </Field>
              <Field label="State ID" error={errors[`states.${index}.id`]}>
                {#snippet children(props)}
                  <Input
                    {...props}
                    type="text"
                    class="font-mono"
                    placeholder="legal_review"
                    disabled={state.saved}
                    bind:value={state.id}
                  />
                {/snippet}
              </Field>
            </div>
            <Fieldset legend="Who sees it" error={errors[`states.${index}.live`]}>
              <label class="flex min-h-6 items-center gap-2 text-sm">
                <Checkbox
                  bind:checked={state.published}
                  onCheckedChange={(on) => {
                    if (on) state.live = true;
                  }}
                />
                Published: visitors can see it
              </label>
              <label class="flex min-h-6 items-center gap-2 text-sm">
                <Checkbox disabled={state.published} bind:checked={state.live} />
                Goes live: saving it replaces the page that is shown now
              </label>
            </Fieldset>
          </li>
        {/each}
      </ul>
      {#if !form.states.length}
        <EmptyState title="No states yet" description="A workflow needs at least one state for content to be in." />
      {/if}
      <Button variant="outline" class="justify-self-start" onclick={addState}>
        <Plus aria-hidden="true" />Add a state
      </Button>
    </Card.Content>
  </Card.Root>

  <Card.Root>
    <Card.Header>
      <h2 class="m-0 text-lg font-semibold">Transitions</h2>
      <Card.Description>
        A transition is a way to move content to another state. Each one has its own permission, so that you can
        choose who may use it. Saving content again in the state it is in needs a transition from that state to
        itself.
      </Card.Description>
    </Card.Header>
    <Card.Content class="grid gap-4">
      <ul class="m-0 grid list-none gap-3 p-0" data-slot="transition-list" bind:this={transitionList}>
        {#each form.transitions as transition, index (transition)}
          {const name = $derived(transition.label || `Transition ${index + 1}`)}
          <li class="grid gap-4 rounded-lg border p-4">
            <div class="flex flex-wrap items-center gap-2">
              <h3 class="m-0 min-w-0 flex-1 basis-40 text-base font-semibold">{name}</h3>
              {#if transition.to}
                <span class="text-muted-foreground text-sm">to <Badge variant="secondary">{stateName(transition.to)}</Badge></span>
              {/if}
              <Button
                variant="ghost"
                size="sm"
                class="text-destructive"
                onclick={() => form.transitions.splice(index, 1)}
              >
                Remove<span class="sr-only"> {name}</span>
              </Button>
            </div>
            <div class="grid items-start gap-4 sm:grid-cols-2">
              <Field label="Button text" error={errors[`transitions.${index}.label`]}>
                {#snippet children(props)}
                  <Input
                    {...props}
                    type="text"
                    bind:value={() => transition.label, (label) => named(transition, label)}
                  />
                {/snippet}
              </Field>
              <Field label="Transition ID" error={errors[`transitions.${index}.id`]}>
                {#snippet children(props)}
                  <Input
                    {...props}
                    type="text"
                    class="font-mono"
                    placeholder="send_to_legal"
                    disabled={transition.saved}
                    bind:value={transition.id}
                  />
                {/snippet}
              </Field>
              <Fieldset legend="From" error={errors[`transitions.${index}.from`]}>
                <div class="grid gap-2">
                  {#each ready as state (state)}
                    <label class="flex min-h-6 items-center gap-2 text-sm">
                      <Checkbox
                        checked={transition.from.includes(state.id)}
                        onCheckedChange={(on) => toggle(transition.from, state.id, on)}
                      />
                      {state.label || state.id}
                    </label>
                  {/each}
                </div>
              </Fieldset>
              <Field label="To" error={errors[`transitions.${index}.to`]}>
                {#snippet children(props)}
                  <NativeSelect {...props} class="w-full" bind:value={transition.to}>
                    <option value="">Choose a state</option>
                    {#each ready as state (state)}
                      <option value={state.id}>{state.label || state.id}</option>
                    {/each}
                  </NativeSelect>
                {/snippet}
              </Field>
            </div>
          </li>
        {/each}
      </ul>
      {#if !form.transitions.length}
        <EmptyState title="No transitions yet" description="Without one, content cannot be saved in this workflow." />
      {/if}
      <Button variant="outline" class="justify-self-start" onclick={addTransition}>
        <Plus aria-hidden="true" />Add a transition
      </Button>
    </Card.Content>
  </Card.Root>

  <FormActions class="border-t-0 pt-0">
    <Button type="submit">{workflow ? 'Save' : 'Add workflow'}</Button>
  </FormActions>
</form>
