<script lang="ts">
  import { emptyValue } from './fields';
  import MediaInput from './MediaInput.svelte';
  import RichText from './RichText.svelte';
  import type { FieldValue, FormField, MediaItem } from './types';

  let {
    field,
    values = $bindable(),
    media,
    error,
  }: { field: FormField; values: FieldValue[]; media: MediaItem[]; error?: string } = $props();
</script>

<fieldset class="field">
  <legend>{field.label}{field.required ? ' (required)' : ''}</legend>
  {#each values as item, index}
    <div class="row">
      {#if item.type === 'bool'}
        <input type="checkbox" aria-label={field.label} bind:checked={item.value} />
      {:else if item.type === 'html'}
        <RichText label={field.label} {media} bind:value={item.value} />
      {:else if item.type === 'text' && field.widget === 'TextArea'}
        <textarea rows="10" aria-label={field.label} bind:value={item.value}></textarea>
      {:else if item.type === 'text'}
        <input type="text" aria-label={field.label} bind:value={item.value} />
      {:else if item.type === 'ref' && field.widget === 'MediaSelect'}
        <MediaInput label={field.label} {media} bind:value={item.value} />
      {:else if item.type === 'ref'}
        <select aria-label={field.label} bind:value={item.value}>
          <option value={null}>None</option>
          {#each field.options as option (option.id)}
            <option value={option.id}>{option.name}</option>
          {/each}
        </select>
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
