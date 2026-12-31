<script lang="ts">
  import Plus from '@lucide/svelte/icons/plus';
  import X from '@lucide/svelte/icons/x';
  import { onMount } from 'svelte';
  import { Button } from '$lib/components/ui/button';
  import { Checkbox } from '$lib/components/ui/checkbox';
  import { Input } from '$lib/components/ui/input';
  import { Label } from '$lib/components/ui/label';
  import { NativeSelect } from '$lib/components/ui/native-select';
  import { Textarea } from '$lib/components/ui/textarea';
  import { Field, Fieldset } from '$lib/ui';
  import ContentPicker from './ContentPicker.svelte';
  import { inputToMoment, momentToInput } from './date';
  import { emptyValue } from './fields';
  import MediaInput from './MediaInput.svelte';
  import RichText from './RichText.svelte';
  import type { FieldValue, FormField, LinkedContent, MediaItem } from './types';

  let {
    field,
    values = $bindable(),
    media,
    content = [],
    error,
  }: {
    field: FormField;
    values: FieldValue[];
    media: MediaItem[];
    /** Titles of the content that is already chosen. */
    content?: LinkedContent[];
    error?: string;
  } = $props();

  /** What a control gets: from `Field` when it stands alone, or a name of its own in a list. */
  type Control = Record<string, string | boolean | undefined>;

  const id = $props.id();

  /** A list that allows several values shows every choice as a checkbox. */
  const checkboxes = $derived(field.widget === 'Select' && field.multiple);

  /** Widgets made of more than one control, which need a group around them. */
  const composite = ['LinkInput', 'MetaInput', 'RichText', 'ContentSelect', 'MediaSelect', 'Checkbox'];
  /** One value in one control, which a plain label names. */
  const single = $derived(
    !checkboxes && !field.multiple && values.length === 1 && !composite.includes(field.widget),
  );
  /** One yes-or-no value: a checkbox with the field's label next to it. */
  const toggle = $derived(
    !field.multiple && values.length === 1 && values[0].type === 'bool',
  );

  // The editor's time zone, said next to times. Only the browser knows it.
  let zone = $state('');
  onMount(() => {
    zone = Intl.DateTimeFormat().resolvedOptions().timeZone;
  });
  const description = $derived(
    field.widget === 'DateTimeInput' && zone ? `In your time zone, ${zone}.` : undefined,
  );

  function isChosen(key: string): boolean {
    return values.some((item) => item.type === 'text' && item.value === key);
  }

  /** Stored values that the field no longer offers. They stay visible, so they can be unticked. */
  const stale = $derived(
    values.flatMap((item) =>
      item.type === 'text' &&
      item.value !== '' &&
      !field.choices.some((choice) => choice.key === item.value)
        ? [item.value]
        : [],
    ),
  );

  /** Keeps the values in the order of the choices, with stale ones last. */
  function choose(key: string, chosen: boolean) {
    const kept = new Set(stale);
    for (const choice of field.choices) {
      if (choice.key === key ? chosen : isChosen(choice.key)) kept.add(choice.key);
    }
    if (!chosen) kept.delete(key);
    const order = [...field.choices.map((choice) => choice.key), ...stale];
    values = order.filter((value) => kept.has(value)).map((value) => ({ type: 'text', value }));
  }

  /** The name of one value in a list, such as "Tags 2". */
  const nameOf = (index: number) => (values.length > 1 ? `${field.label} ${index + 1}` : field.label);
  const invalid = $derived(error ? 'true' : undefined);
  const legend = $derived(field.required ? `${field.label} (required)` : field.label);
</script>

<!-- The control for one value. `props` ties it to its label, help and error. -->
{#snippet control(item: FieldValue, props: Control)}
  {#if item.type === 'date'}
    <Input {...props} type="date" class="w-fit" bind:value={item.value} />
  {:else if item.type === 'date_time'}
    <Input
      {...props}
      type="datetime-local"
      class="w-fit"
      bind:value={() => momentToInput(item.value), (input) => (item.value = inputToMoment(input))}
    />
  {:else if item.type === 'text' && field.widget === 'Select'}
    <NativeSelect {...props} class="w-full sm:max-w-sm" bind:value={item.value}>
      <option value="">None</option>
      {#each field.choices as choice (choice.key)}
        <option value={choice.key}>{choice.label}</option>
      {/each}
    </NativeSelect>
  {:else if item.type === 'text' && field.widget === 'EmailInput'}
    <Input {...props} type="email" autocomplete="off" bind:value={item.value} />
  {:else if item.type === 'text' && field.widget === 'TextArea'}
    <Textarea {...props} rows={10} class="min-h-40" bind:value={item.value} />
  {:else if item.type === 'text'}
    <Input {...props} type="text" bind:value={item.value} />
  {:else if item.type === 'ref' && field.widget !== 'ContentSelect' && field.widget !== 'MediaSelect'}
    <NativeSelect {...props} class="w-full sm:max-w-sm" bind:value={item.value}>
      <option value={null}>None</option>
      {#each field.options as option (option.id)}
        <option value={option.id}>{option.name}</option>
      {/each}
    </NativeSelect>
  {:else if item.type === 'float'}
    <Input {...props} type="number" step="any" class="sm:max-w-xs" bind:value={item.value} />
  {:else if item.type === 'int'}
    <Input {...props} type="number" step="1" class="sm:max-w-xs" bind:value={item.value} />
  {/if}
{/snippet}

<!-- A value made of several controls, or one that is not a plain input. -->
{#snippet compound(item: FieldValue, index: number)}
  {const name = $derived(nameOf(index))}
  {#if item.type === 'link'}
    <div class="grid gap-3 sm:grid-cols-2">
      <Field label={values.length > 1 ? `Address ${index + 1}` : 'Address'}>
        {#snippet children(props)}
          <Input
            {...props}
            type="url"
            placeholder="https://example.com"
            aria-invalid={invalid}
            bind:value={item.value.url}
          />
        {/snippet}
      </Field>
      <Field label={values.length > 1 ? `Text to show ${index + 1}` : 'Text to show'}>
        {#snippet children(props)}
          <Input {...props} type="text" bind:value={item.value.title} />
        {/snippet}
      </Field>
    </div>
  {:else if item.type === 'meta'}
    <div class="grid gap-4">
      <Field label="Page title for search engines" description="Up to 70 characters.">
        {#snippet children(props)}
          <Input {...props} type="text" maxlength={70} aria-invalid={invalid} bind:value={item.value.title} />
        {/snippet}
      </Field>
      <Field label="Description for search engines" description="Up to 200 characters.">
        {#snippet children(props)}
          <Textarea {...props} rows={3} maxlength={200} bind:value={item.value.description} />
        {/snippet}
      </Field>
      <div class="flex items-center gap-3">
        <Checkbox id="{id}-noindex-{index}" bind:checked={item.value.noindex} />
        <Label for="{id}-noindex-{index}" class="leading-snug font-normal">
          Ask search engines to leave this page out
        </Label>
      </div>
    </div>
  {:else if item.type === 'bool'}
    <div class="flex items-center gap-3">
      <Checkbox id="{id}-bool-{index}" aria-invalid={invalid} bind:checked={item.value} />
      <Label for="{id}-bool-{index}" class="leading-snug font-normal">{name}</Label>
    </div>
  {:else if item.type === 'html'}
    <RichText label={name} {media} bind:value={item.value} />
  {:else if item.type === 'ref' && field.widget === 'ContentSelect'}
    <ContentPicker
      label={`Search ${name.toLowerCase()}`}
      types={field.contentTypes}
      known={content}
      bind:value={item.value}
    />
  {:else if item.type === 'ref' && field.widget === 'MediaSelect'}
    <MediaInput label={name} {media} bind:value={item.value} />
  {:else}
    {@render control(item, { 'aria-label': name, 'aria-invalid': invalid })}
  {/if}
{/snippet}

{#if toggle}
  <!-- A checkbox names itself, so it needs no group. -->
  <div class="grid gap-1.5" data-invalid={error ? true : undefined}>
    <div class="flex items-center gap-3">
      <Checkbox
        id="{id}-toggle"
        aria-invalid={invalid}
        aria-describedby={error ? `${id}-error` : undefined}
        bind:checked={
          () => values[0].type === 'bool' && values[0].value,
          (checked) => (values[0] = { type: 'bool', value: checked })
        }
      />
      <Label for="{id}-toggle" class="leading-snug">
        {field.label}{#if field.required}<span class="text-destructive" aria-hidden="true"> *</span>{/if}
      </Label>
    </div>
    {#if error}<p id="{id}-error" class="text-destructive m-0 text-sm font-medium">{error}</p>{/if}
  </div>
{:else if single}
  <Field label={field.label} {description} {error} required={field.required}>
    {#snippet children(props)}
      <!-- Required is checked by the server, which says why; the browser would stop the form first. -->
      {@render control(values[0], { ...props, required: undefined, 'aria-required': field.required ? 'true' : undefined })}
    {/snippet}
  </Field>
{:else}
  <Fieldset {legend} {description} {error}>
    {#if checkboxes}
      <div class="grid gap-2.5">
        {#each field.choices as choice, index (choice.key)}
          <div class="flex items-center gap-3">
            <Checkbox
              id="{id}-choice-{index}"
              aria-invalid={invalid}
              checked={isChosen(choice.key)}
              onCheckedChange={(checked) => choose(choice.key, checked)}
            />
            <Label for="{id}-choice-{index}" class="leading-snug font-normal">{choice.label}</Label>
          </div>
        {/each}
        {#each stale as key, index (key)}
          <div class="flex items-center gap-3">
            <Checkbox id="{id}-stale-{index}" checked onCheckedChange={() => choose(key, false)} />
            <Label for="{id}-stale-{index}" class="leading-snug font-normal">
              {key} <span class="text-muted-foreground">(no longer offered)</span>
            </Label>
          </div>
        {/each}
      </div>
    {:else}
      {#each values as item, index}
        <div class="flex items-start gap-2">
          <div class="grid min-w-0 flex-1 gap-2">{@render compound(item, index)}</div>
          {#if field.multiple || values.length > 1}
            <Button
              variant="ghost"
              size="icon"
              aria-label={`Remove ${nameOf(index).toLowerCase()}`}
              title="Remove"
              onclick={() => values.splice(index, 1)}
            >
              <X aria-hidden="true" />
            </Button>
          {/if}
        </div>
      {/each}
    {/if}
    {#if !checkboxes && (field.multiple || values.length === 0)}
      <Button variant="outline" size="sm" class="justify-self-start" onclick={() => values.push(emptyValue(field))}>
        <Plus aria-hidden="true" />Add {field.label.toLowerCase()}
      </Button>
    {/if}
  </Fieldset>
{/if}
