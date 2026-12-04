<script lang="ts">
  import ContentPicker from './ContentPicker.svelte';
  import type { LinkOptions, LinkTarget } from './menus';

  interface Props {
    target: LinkTarget;
    options: LinkOptions;
    kinds?: LinkTarget['kind'][];
    error?: string;
  }
  let {
    target = $bindable(),
    options,
    kinds = ['node', 'term', 'view', 'url'],
    error,
  }: Props = $props();

  const names = { node: 'Content', term: 'Term', view: 'View', url: 'Web address' };

  function changeKind(kind: string) {
    target = { kind, value: null } as LinkTarget;
  }
</script>

<fieldset class="field">
  <legend>Leads to</legend>
  <select
    aria-label="Kind of link"
    value={target.kind}
    onchange={(event) => changeKind(event.currentTarget.value)}
  >
    {#each kinds as kind (kind)}<option value={kind}>{names[kind]}</option>{/each}
  </select>
  {#if target.kind === 'node'}
    <ContentPicker known={options.nodes} bind:value={target.value} />
  {:else if target.kind === 'term'}
    <select aria-label="Term" bind:value={target.value}>
      {#each options.terms as term (term.id)}<option value={term.id}>{term.name}</option>{/each}
    </select>
  {:else if target.kind === 'view'}
    <select aria-label="View" bind:value={target.value}>
      {#each options.views as view (view.id)}<option value={view.id}>{view.name}</option>{/each}
    </select>
  {:else}
    <input type="text" aria-label="Address" placeholder="/about" bind:value={target.value} />
  {/if}
  {#if error}<span class="error" role="alert">{error}</span>{/if}
</fieldset>
