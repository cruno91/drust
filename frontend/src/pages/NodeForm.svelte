<script lang="ts">
  import { Link, router } from '@inertiajs/svelte';
  import CalendarClock from '@lucide/svelte/icons/calendar-clock';
  import ExternalLink from '@lucide/svelte/icons/external-link';
  import { untrack } from 'svelte';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Checkbox } from '$lib/components/ui/checkbox';
  import { Input } from '$lib/components/ui/input';
  import { Label } from '$lib/components/ui/label';
  import { Field, Notice, PageHeader, type Crumb } from '$lib/ui';
  import FieldInput from '../lib/FieldInput.svelte';
  import { emptyValue } from '../lib/fields';
  import { stateName } from '../lib/states';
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
  const id = $props.id();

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

  const verb = $derived(node.id ? 'Edit' : 'Add');
  const breadcrumbs = $derived<Crumb[]>([
    { label: 'Content', href: '/admin/content' },
    node.id ? { label: node.title || 'Untitled', href: `/node/${node.id}` } : { label: 'Add content', href: '/node/add' },
  ]);
</script>

<PageHeader
  title={`${verb} ${type.label.toLowerCase()}`}
  documentTitle={`${verb} ${type.label}`}
  {breadcrumbs}
/>

<form
  class="grid max-w-none gap-6 xl:grid-cols-[minmax(0,1fr)_19rem] xl:items-start"
  onsubmit={save}
>
  {#if errors.form}<Notice variant="error" class="my-0 xl:col-span-2">{errors.form}</Notice>{/if}

  <!-- What the content says. -->
  <div class="bg-card text-card-foreground grid min-w-0 gap-6 rounded-xl border p-4 shadow-xs sm:p-6">
    <Field label="Title" error={errors.title} required>
      {#snippet children(props)}
        <Input {...props} type="text" required={undefined} aria-required="true" class="h-10 text-base" bind:value={form.title} />
      {/snippet}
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
  </div>

  <!-- How and where it is published. -->
  <div class="grid gap-4 xl:sticky xl:top-20">
    <Card.Root size="sm">
      <Card.Header>
        <h2 data-slot="card-title" class="m-0 text-base font-semibold">Publishing</h2>
      </Card.Header>
      <Card.Content class="grid gap-4">
        {#if node.id}
          <p class="m-0 flex items-center gap-2">
            <span class="text-muted-foreground">Status</span>
            <Badge variant={node.state === 'published' ? 'default' : 'secondary'}>{stateName(node.state)}</Badge>
          </p>
        {/if}
        {#if !states}
          <div class="flex items-center gap-3">
            <Checkbox
              id="{id}-published"
              checked={form.state === 'published'}
              onCheckedChange={(checked) => (form.state = checked ? 'published' : 'draft')}
            />
            <Label for="{id}-published">Published</Label>
          </div>
        {/if}
        {#if node.id || states}
          <Field label="Note for the team (optional)" description="Why you made this change. It is kept with this version.">
            {#snippet children(props)}
              <Input {...props} type="text" placeholder="Please check the dates" bind:value={form.note} />
            {/snippet}
          </Field>
        {/if}
        {#if errors.state}<Notice variant="error" class="my-0">{errors.state}</Notice>{/if}
        <div class="grid gap-2">
          {#if states}
            {#each states as change (change.state)}
              <Button
                type="submit"
                value={change.state}
                variant={change.published ? 'default' : 'outline'}
                class="w-full"
                disabled={saving}
              >
                {change.label}
              </Button>
            {/each}
          {:else}
            <Button type="submit" class="w-full" disabled={saving}>Save</Button>
          {/if}
          <Button type="button" variant="ghost" class="w-full" onclick={preview}>
            <ExternalLink aria-hidden="true" />Preview in a new tab
          </Button>
        </div>
        {#if node.id}
          <p class="m-0 border-t pt-3 text-sm">
            <Link href={`/node/${node.id}/schedule`} class="inline-flex items-center gap-1.5">
              <CalendarClock class="size-4" aria-hidden="true" />Schedule a change or share a preview
            </Link>
          </p>
        {/if}
      </Card.Content>
    </Card.Root>

    <Card.Root size="sm">
      <Card.Header>
        <h2 data-slot="card-title" class="m-0 text-base font-semibold">Path</h2>
      </Card.Header>
      <Card.Content class="grid gap-3">
        {#if pattern}
          <div class="flex items-start gap-3">
            <Checkbox id="{id}-auto" class="mt-0.5" bind:checked={form.auto_alias} />
            <Label for="{id}-auto" class="leading-snug font-normal">Make the path from the title</Label>
          </div>
        {/if}
        <Field
          label="Path (optional)"
          description={form.auto_alias ? `Made when you save, from the pattern ${pattern}.` : undefined}
          error={errors.alias}
        >
          {#snippet children(props)}
            <Input {...props} type="text" placeholder="/about" disabled={form.auto_alias} bind:value={form.alias} />
          {/snippet}
        </Field>
      </Card.Content>
    </Card.Root>
  </div>
</form>
