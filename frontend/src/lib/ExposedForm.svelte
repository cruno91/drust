<script lang="ts">
  import { router } from '@inertiajs/svelte';
  import Field from './Field.svelte';
  import type { Control } from './views';

  let { controls, path }: { controls: Control[]; path: string } = $props();

  /** What is typed in each input, by the name it has in the address. */
  let values = $state<Record<string, string>>({});
  $effect(() => {
    const chosen: Record<string, string> = {};
    for (const control of controls) {
      if (control.input === 'range') {
        chosen[`${control.key}_from`] = control.value;
        chosen[`${control.key}_to`] = control.value_to;
      } else {
        chosen[control.key] = control.value;
      }
    }
    values = chosen;
  });

  function submit(event: SubmitEvent) {
    event.preventDefault();
    const data = Object.fromEntries(Object.entries(values).filter(([, value]) => value !== ''));
    router.get(path, data);
  }
</script>

<form class="filters" onsubmit={submit} role="search">
  {#each controls as control (control.key)}
    {#if control.input === 'range'}
      {@const type = control.options[0]?.value === 'date' ? 'date' : 'number'}
      <Field label={`${control.label}, from`}>
        <input {type} step="any" bind:value={values[`${control.key}_from`]} />
      </Field>
      <Field label={`${control.label}, to`}>
        <input {type} step="any" bind:value={values[`${control.key}_to`]} />
      </Field>
    {:else if control.input === 'select'}
      <Field label={control.label}>
        <select bind:value={values[control.key]}>
          <option value="">Any</option>
          {#each control.options as option (option.value)}
            <option value={option.value}>{option.label}</option>
          {/each}
        </select>
      </Field>
    {:else}
      <Field label={control.label}>
        <input type={control.input} bind:value={values[control.key]} />
      </Field>
    {/if}
  {/each}
  <div class="row">
    <button>Show results</button>
    <a href={path}>Clear</a>
  </div>
</form>
