<script lang="ts">
  import type { FieldValue, FormField } from './types';

  let {
    field,
    values = $bindable(),
    error,
  }: { field: FormField; values: FieldValue[]; error?: string } = $props();

  function empty(): FieldValue {
    if (field.widget === 'NumberInput') return { type: 'int', value: null };
    if (field.widget === 'Checkbox') return { type: 'bool', value: false };
    return { type: 'text', value: '' };
  }
</script>

<fieldset class="field">
  <legend>{field.label}{field.required ? ' (required)' : ''}</legend>
  {#each values as item, index}
    <div class="row">
      {#if item.type === 'bool'}
        <input type="checkbox" aria-label={field.label} bind:checked={item.value} />
      {:else if item.type === 'text' && field.widget === 'TextArea'}
        <textarea rows="10" aria-label={field.label} bind:value={item.value}></textarea>
      {:else if item.type === 'text'}
        <input type="text" aria-label={field.label} bind:value={item.value} />
      {:else}
        <input type="number" step="1" aria-label={field.label} bind:value={item.value} />
      {/if}
      {#if field.multiple || values.length > 1}
        <button type="button" class="plain" onclick={() => values.splice(index, 1)}>Remove</button>
      {/if}
    </div>
  {/each}
  {#if field.multiple || values.length === 0}
    <button type="button" class="secondary" onclick={() => values.push(empty())}>
      Add {field.label.toLowerCase()}
    </button>
  {/if}
  {#if error}<span class="error" role="alert">{error}</span>{/if}
</fieldset>
