<script lang="ts">
  import Field from './Field.svelte';
  import { emptyLink, moveUp, type LinkOptions, type MenuLink } from './menus';
  import Self from './MenuLinks.svelte';
  import TargetInput from './TargetInput.svelte';
  import type { Errors } from './types';

  interface Props {
    links: MenuLink[];
    options: LinkOptions;
    errors: Errors;
    /** Where these links are in the form, for finding their errors. */
    path: string;
    /** Whether links can have links below them. */
    canNest?: boolean;
  }
  let { links = $bindable(), options, errors, path, canNest = false }: Props = $props();
</script>

{#each links as link, index (link)}
  <fieldset class="card">
    <legend>{link.label || 'New link'}</legend>
    <Field label="Label" error={errors[`${path}.${index}.label`]}>
      <input type="text" bind:value={link.label} />
    </Field>
    <TargetInput {options} bind:target={link.target} error={errors[`${path}.${index}.target`]} />
    {#if canNest}
      <div class="nested">
        <Self
          bind:links={link.children}
          {options}
          {errors}
          path={`${path}.${index}.children`}
        />
      </div>
    {/if}
    <div class="row">
      {#if index > 0}
        <button type="button" class="plain" onclick={() => moveUp(links, index)}>Move up</button>
      {/if}
      <button type="button" class="plain" onclick={() => links.splice(index, 1)}>Remove</button>
    </div>
  </fieldset>
{/each}
<button type="button" class="secondary" onclick={() => links.push(emptyLink())}>
  {canNest ? 'Add link' : 'Add link below'}
</button>
