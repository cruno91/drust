<script lang="ts">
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
</script>

<fieldset class="field">
  <legend>{field.label}{field.required ? ' (required)' : ''}</legend>
  {#each values as item, index}
    <div class="row">
      {#if item.type === 'date'}
        <input type="date" aria-label={field.label} bind:value={item.value} />
      {:else if item.type === 'date_time'}
        <input
          type="datetime-local"
          aria-label={field.label}
          bind:value={() => momentToInput(item.value), (input) => (item.value = inputToMoment(input))}
        />
      {:else if item.type === 'link'}
        <input
          type="url"
          aria-label={`${field.label}: address`}
          placeholder="https://example.com"
          bind:value={item.value.url}
        />
        <input
          type="text"
          aria-label={`${field.label}: text to show`}
          placeholder="Text to show"
          bind:value={item.value.title}
        />
      {:else if item.type === 'meta'}
        <div class="field">
          <label>
            Page title for search engines
            <input type="text" maxlength="70" bind:value={item.value.title} />
          </label>
          <label>
            Description for search engines
            <textarea rows="3" maxlength="200" bind:value={item.value.description}></textarea>
          </label>
          <label class="check">
            <input type="checkbox" bind:checked={item.value.noindex} />
            Ask search engines to leave this page out
          </label>
        </div>
      {:else if item.type === 'bool'}
        <input type="checkbox" aria-label={field.label} bind:checked={item.value} />
      {:else if item.type === 'html'}
        <RichText label={field.label} {media} bind:value={item.value} />
      {:else if item.type === 'text' && field.widget === 'Select'}
        <select aria-label={field.label} bind:value={item.value}>
          <option value="">None</option>
          {#each field.choices as choice (choice.key)}
            <option value={choice.key}>{choice.label}</option>
          {/each}
        </select>
      {:else if item.type === 'text' && field.widget === 'EmailInput'}
        <input type="email" aria-label={field.label} bind:value={item.value} />
      {:else if item.type === 'text' && field.widget === 'TextArea'}
        <textarea rows="10" aria-label={field.label} bind:value={item.value}></textarea>
      {:else if item.type === 'text'}
        <input type="text" aria-label={field.label} bind:value={item.value} />
      {:else if item.type === 'ref' && field.widget === 'ContentSelect'}
        <ContentPicker
          label={`Search ${field.label.toLowerCase()}`}
          types={field.contentTypes}
          known={content}
          bind:value={item.value}
        />
      {:else if item.type === 'ref' && field.widget === 'MediaSelect'}
        <MediaInput label={field.label} {media} bind:value={item.value} />
      {:else if item.type === 'ref'}
        <select aria-label={field.label} bind:value={item.value}>
          <option value={null}>None</option>
          {#each field.options as option (option.id)}
            <option value={option.id}>{option.name}</option>
          {/each}
        </select>
      {:else if item.type === 'float'}
        <input type="number" step="any" aria-label={field.label} bind:value={item.value} />
      {:else}
        <input type="number" step="1" aria-label={field.label} bind:value={item.value} />
      {/if}
      {#if field.multiple || values.length > 1}
        <button type="button" class="plain" onclick={() => values.splice(index, 1)}>Remove</button>
      {/if}
    </div>
  {/each}
  {#if field.multiple || values.length === 0}
    <button type="button" class="secondary" onclick={() => values.push(emptyValue(field))}>
      Add {field.label.toLowerCase()}
    </button>
  {/if}
  {#if error}<span class="error" role="alert">{error}</span>{/if}
</fieldset>
