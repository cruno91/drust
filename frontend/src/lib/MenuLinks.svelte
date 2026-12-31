<script lang="ts">
  import Plus from '@lucide/svelte/icons/plus';
  import { tick } from 'svelte';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import { Field } from '$lib/ui';
  import { emptyLink, type LinkOptions, type MenuLink } from './menus';
  import Self from './MenuLinks.svelte';
  import MoveButtons from './MoveButtons.svelte';
  import { move } from './structure';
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
    /** The link these are below, to name the button that adds one. */
    parent?: string;
  }
  let { links = $bindable(), options, errors, path, canNest = false, parent }: Props = $props();
  let list = $state<HTMLElement | null>(null);

  /** Adds a link at the end and puts the cursor in its label. */
  async function add() {
    links.push(emptyLink());
    await tick();
    list?.querySelector<HTMLElement>(':scope > li:last-child input')?.focus();
  }
</script>

{#if links.length}
  <ul class="m-0 grid list-none gap-3 p-0" data-slot="menu-links" bind:this={list}>
    {#each links as link, index (link)}
      {const name = $derived(link.label.trim() || `link ${index + 1}`)}
      <li class="bg-card grid gap-4 rounded-lg border p-4">
        <div class="flex flex-wrap items-center gap-2">
          <svelte:element
            this={canNest ? 'h3' : 'h4'}
            class="m-0 min-w-0 flex-1 basis-40 truncate text-base font-semibold"
          >
            {link.label.trim() || 'New link'}
          </svelte:element>
          <MoveButtons {name} {index} count={links.length} onmove={(by) => move(links, index, by)} />
          <Button variant="ghost" size="sm" class="text-destructive" onclick={() => links.splice(index, 1)}>
            Remove<span class="sr-only"> {name}</span>
          </Button>
        </div>
        <div class="grid items-start gap-4 md:grid-cols-[minmax(0,1fr)_minmax(0,1.4fr)]">
          <Field label="Label" error={errors[`${path}.${index}.label`]}>
            {#snippet children(props)}
              <Input {...props} type="text" bind:value={link.label} />
            {/snippet}
          </Field>
          <TargetInput {options} bind:target={link.target} error={errors[`${path}.${index}.target`]} />
        </div>
        {#if canNest}
          <div class="grid gap-3 border-l-2 pl-4">
            <Self
              bind:links={link.children}
              {options}
              {errors}
              path={`${path}.${index}.children`}
              parent={link.label.trim() || 'this link'}
            />
          </div>
        {/if}
      </li>
    {/each}
  </ul>
{/if}
<Button variant="outline" size={canNest ? 'default' : 'sm'} class="justify-self-start" onclick={add}>
  <Plus aria-hidden="true" />{canNest ? 'Add link' : 'Add link below'}{#if parent}<span class="sr-only">
      {parent}</span
    >{/if}
</Button>
