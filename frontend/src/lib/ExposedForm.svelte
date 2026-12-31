<script lang="ts">
  import { Link, router } from '@inertiajs/svelte';
  import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
  import { Button, buttonVariants } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import { NativeSelect, NativeSelectOption } from '$lib/components/ui/native-select';
  import { Field, Fieldset } from '$lib/ui';
  import type { Control } from './views';

  /**
   * The filters of a view that visitors choose. It is an ordinary form that
   * puts what was chosen in the address, so it also works before the page's
   * script has loaded.
   */
  let { controls, path }: { controls: Control[]; path: string } = $props();

  const chosen = $derived(controls.some(({ value, value_to }) => value !== '' || value_to !== ''));

  function submit(event: SubmitEvent) {
    event.preventDefault();
    const form = new FormData(event.currentTarget as HTMLFormElement);
    const data = Object.fromEntries(
      [...form].filter((entry): entry is [string, string] => typeof entry[1] === 'string' && entry[1] !== ''),
    );
    router.get(path, data);
  }
</script>

<form
  method="get"
  action={path}
  onsubmit={submit}
  role="search"
  aria-label="Filters"
  class="bg-card text-card-foreground mb-8 flex max-w-none flex-wrap items-end gap-4 rounded-xl border p-4 shadow-xs sm:p-5"
>
  {#each controls as control (control.key)}
    {#if control.input === 'range'}
      {const type = $derived(control.options[0]?.value === 'date' ? 'date' : 'number')}
      <Fieldset legend={control.label} class="min-w-full flex-[2] sm:min-w-80">
        <div class="grid grid-cols-2 gap-3">
          <Field label="From">
            {#snippet children(props)}
              <Input {...props} {type} step="any" name={`${control.key}_from`} value={control.value} />
            {/snippet}
          </Field>
          <Field label="To">
            {#snippet children(props)}
              <Input {...props} {type} step="any" name={`${control.key}_to`} value={control.value_to} />
            {/snippet}
          </Field>
        </div>
      </Fieldset>
    {:else if control.input === 'select'}
      <Field label={control.label} class="min-w-52 flex-1">
        {#snippet children(props)}
          <NativeSelect {...props} name={control.key} value={control.value} class="w-full">
            <NativeSelectOption value="">Any</NativeSelectOption>
            {#each control.options as option (option.value)}
              <NativeSelectOption value={option.value}>{option.label}</NativeSelectOption>
            {/each}
          </NativeSelect>
        {/snippet}
      </Field>
    {:else}
      <Field label={control.label} class="min-w-52 flex-1">
        {#snippet children(props)}
          <Input
            {...props}
            type={control.input === 'text' ? 'search' : control.input}
            name={control.key}
            value={control.value}
          />
        {/snippet}
      </Field>
    {/if}
  {/each}
  <div class="flex flex-wrap items-center gap-2">
    <Button type="submit">Show results</Button>
    {#if chosen}
      <Link href={path} data-slot="button" class={buttonVariants({ variant: 'ghost' })}>
        <RotateCcw aria-hidden="true" />Reset
      </Link>
    {/if}
  </div>
</form>
