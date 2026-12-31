<script module lang="ts">
  import type { FieldDefinition, ListOption } from './types';

  /** A field as the form edits it. Fields that are `saved` hold values, so their ID and type cannot change. */
  export interface EditableField extends FieldDefinition {
    options: ListOption[];
    content_types: string[];
    saved: boolean;
  }

  /** What is sent to the server: settings that a field type does not use are left out. */
  export function toDefinitions(fields: EditableField[]): FieldDefinition[] {
    return fields.map(({ saved, options, content_types, ...field }) => ({
      ...field,
      ...(field.field_type === 'list' ? { options } : {}),
      ...(field.field_type === 'content' ? { content_types } : {}),
    }));
  }

  export function editable(fields: FieldDefinition[]): EditableField[] {
    return fields.map((field) => ({
      ...field,
      options: field.options ?? [],
      content_types: field.content_types ?? [],
      saved: true,
    }));
  }

  export function blankField(): EditableField {
    return {
      name: '',
      label: '',
      field_type: 'text',
      required: false,
      multiple: false,
      vocabulary: null,
      options: [],
      content_types: [],
      image_style: null,
      saved: false,
    };
  }
</script>

<script lang="ts">
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import Plus from '@lucide/svelte/icons/plus';
  import X from '@lucide/svelte/icons/x';
  import { SvelteMap } from 'svelte/reactivity';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import { Checkbox } from '$lib/components/ui/checkbox';
  import * as Collapsible from '$lib/components/ui/collapsible';
  import { Input } from '$lib/components/ui/input';
  import { NativeSelect } from '$lib/components/ui/native-select';
  import { Field, Fieldset, Notice } from '$lib/ui';
  import MoveButtons from './MoveButtons.svelte';
  import { followsName, machineName, move } from './structure';
  import type { Errors, ImageStyle, Vocabulary } from './types';

  interface Props {
    fields: EditableField[];
    fieldTypes: { id: string; label: string }[];
    /** The content types that content references may be limited to. */
    contentTypes: { id: string; label: string }[];
    vocabularies?: Vocabulary[];
    imageStyles?: ImageStyle[];
    /** How many fields were saved when the form opened, to warn about removed ones. */
    savedCount?: number;
    /** What is lost when a saved field is removed. */
    removalWarning?: string;
    errors: Errors;
  }
  let {
    fields = $bindable(),
    fieldTypes,
    contentTypes,
    vocabularies = [],
    imageStyles = [],
    savedCount,
    removalWarning = 'Existing content will lose the fields you removed.',
    errors,
  }: Props = $props();

  /** Which fields are open. New fields open, saved ones start closed. */
  const open = new SvelteMap<EditableField, boolean>();
  const isOpen = (field: EditableField) => open.get(field) ?? !field.saved;

  const errorsOf = (index: number) =>
    Object.keys(errors).some((key) => key.startsWith(`fields.${index}.`));

  // A field with a problem opens, so that its message can be seen and focused.
  $effect(() => {
    fields.forEach((field, index) => {
      if (errorsOf(index)) open.set(field, true);
    });
  });

  const typeName = (id: string) => fieldTypes.find((option) => option.id === id)?.label ?? id;
  const nameOf = (field: EditableField, index: number) => field.label.trim() || `field ${index + 1}`;

  function relabel(field: EditableField, label: string) {
    if (!field.saved && followsName(field.name, field.label)) field.name = machineName(label);
    field.label = label;
  }

  function toggle(list: string[], id: string, on: boolean) {
    const at = list.indexOf(id);
    if (on && at < 0) list.push(id);
    if (!on && at >= 0) list.splice(at, 1);
  }
</script>

<div class="grid gap-3">
  {#each fields as field, index (field)}
    {const name = $derived(nameOf(field, index))}
    {const problem = $derived(errorsOf(index))}
    <Collapsible.Root
      bind:open={() => isOpen(field), (value) => open.set(field, value)}
      class="bg-card rounded-lg border shadow-xs"
      data-field-card
    >
      <div class="flex flex-wrap items-center gap-x-2 gap-y-1 py-1.5 pr-2 pl-1.5">
        <h3 class="m-0 min-w-0 flex-1 basis-60 text-base font-normal">
          <Collapsible.Trigger
            class="hover:bg-muted group flex min-h-11 w-full min-w-0 flex-wrap items-center gap-x-3 gap-y-1 rounded-md px-2 py-1.5 text-left"
          >
            <ChevronRight
              class="text-muted-foreground size-4 shrink-0 transition-transform group-data-[state=open]:rotate-90"
              aria-hidden="true"
            />
            <span class="grid min-w-0 flex-1 basis-32">
              <span class="truncate font-medium">{field.label.trim() || 'New field'}</span>
              <span class="text-muted-foreground truncate font-mono text-xs">{field.name || 'no ID yet'}</span>
            </span>
            <span class="flex flex-wrap gap-1.5">
              <Badge variant="secondary">{typeName(field.field_type)}</Badge>
              {#if field.required}<Badge variant="outline">Required</Badge>{/if}
              {#if field.multiple}<Badge variant="outline">Several values</Badge>{/if}
              {#if problem}<Badge variant="destructive">Needs a fix</Badge>{/if}
            </span>
          </Collapsible.Trigger>
        </h3>
        <span class="ml-auto flex items-center">
          <MoveButtons
            {name}
            {index}
            count={fields.length}
            onmove={(by) => move(fields, index, by)}
          />
          <Button variant="ghost" size="sm" class="text-destructive" onclick={() => fields.splice(index, 1)}>
            Remove<span class="sr-only"> {name}</span>
          </Button>
        </span>
      </div>
      <Collapsible.Content>
        <div class="grid items-start gap-5 border-t px-4 py-5 sm:grid-cols-2">
          <Field label="Label" error={errors[`fields.${index}.label`]}>
            {#snippet children(props)}
              <Input
                {...props}
                type="text"
                data-field-label
                bind:value={() => field.label, (value) => relabel(field, value)}
              />
            {/snippet}
          </Field>
          <Field
            label="Field ID"
            description={field.saved ? 'Saved fields keep their ID.' : 'Made from the label until you change it.'}
            error={errors[`fields.${index}.name`]}
          >
            {#snippet children(props)}
              <Input {...props} type="text" class="font-mono" disabled={field.saved} bind:value={field.name} />
            {/snippet}
          </Field>
          <Field label="Type" error={errors[`fields.${index}.field_type`]}>
            {#snippet children(props)}
              <NativeSelect
                {...props}
                class="w-full"
                disabled={field.saved}
                bind:value={field.field_type}
                onchange={() => {
                  if (field.field_type !== 'media') field.image_style = null;
                }}
              >
                {#each fieldTypes as option (option.id)}
                  <option value={option.id}>{option.label}</option>
                {/each}
              </NativeSelect>
            {/snippet}
          </Field>
          {#if field.field_type === 'term'}
            <Field label="Vocabulary" error={errors[`fields.${index}.vocabulary`]}>
              {#snippet children(props)}
                <NativeSelect {...props} class="w-full" disabled={field.saved} bind:value={field.vocabulary}>
                  {#each vocabularies as option (option.id)}
                    <option value={option.id}>{option.label}</option>
                  {/each}
                </NativeSelect>
              {/snippet}
            </Field>
          {/if}
          {#if field.field_type === 'media'}
            <Field label="Image style" error={errors[`fields.${index}.image_style`]}>
              {#snippet children(props)}
                <NativeSelect {...props} class="w-full" bind:value={field.image_style}>
                  <option value={null}>Several sizes, chosen by the browser</option>
                  {#each imageStyles as option (option.id)}
                    <option value={option.id}>{option.label}</option>
                  {/each}
                </NativeSelect>
              {/snippet}
            </Field>
          {/if}
          {#if field.field_type === 'list'}
            <Fieldset
              legend="Options"
              description="Keys use lowercase letters, digits and underscores."
              error={errors[`fields.${index}.options`]}
              class="sm:col-span-2"
            >
              {#if field.options.length}
                <div class="grid gap-2">
                  <div class="text-muted-foreground grid grid-cols-[1fr_1fr_2rem] gap-2 text-xs" aria-hidden="true">
                    <span>Label</span><span>Key</span>
                  </div>
                  {#each field.options as option, optionIndex (option)}
                    <div class="grid grid-cols-[1fr_1fr_auto] items-center gap-2">
                      <Input
                        type="text"
                        aria-label={`Option ${optionIndex + 1} label`}
                        placeholder="Label"
                        bind:value={option.label}
                      />
                      <Input
                        type="text"
                        class="font-mono"
                        aria-label={`Option ${optionIndex + 1} key`}
                        placeholder="key"
                        bind:value={option.key}
                      />
                      <Button
                        variant="ghost"
                        size="icon-sm"
                        aria-label={`Remove option ${optionIndex + 1}`}
                        onclick={() => field.options.splice(optionIndex, 1)}
                      >
                        <X aria-hidden="true" />
                      </Button>
                    </div>
                  {/each}
                </div>
              {/if}
              <Button
                variant="outline"
                size="sm"
                class="justify-self-start"
                onclick={() => field.options.push({ key: '', label: '' })}
              >
                <Plus aria-hidden="true" />Add option
              </Button>
            </Fieldset>
          {/if}
          {#if field.field_type === 'content'}
            <Fieldset
              legend="Content types to choose from"
              description="Choose none to allow any content."
              error={errors[`fields.${index}.content_types`]}
              class="sm:col-span-2"
            >
              <div class="flex flex-wrap gap-x-6 gap-y-2">
                {#each contentTypes as option (option.id)}
                  <label class="flex min-h-6 items-center gap-2 text-sm">
                    <Checkbox
                      checked={field.content_types.includes(option.id)}
                      onCheckedChange={(on) => toggle(field.content_types, option.id, on)}
                    />
                    {option.label}
                  </label>
                {/each}
              </div>
            </Fieldset>
          {/if}
          <div class="flex flex-wrap gap-x-6 gap-y-2 sm:col-span-2">
            <label class="flex min-h-6 items-center gap-2 text-sm">
              <Checkbox bind:checked={field.required} /> Required
            </label>
            <label class="flex min-h-6 items-center gap-2 text-sm">
              <Checkbox bind:checked={field.multiple} /> Several values
            </label>
          </div>
        </div>
      </Collapsible.Content>
    </Collapsible.Root>
  {/each}
</div>
{#if savedCount !== undefined && fields.filter((field) => field.saved).length < savedCount}
  <Notice variant="warning">{removalWarning}</Notice>
{/if}
