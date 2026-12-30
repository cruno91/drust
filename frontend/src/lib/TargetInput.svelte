<script lang="ts">
  import { Input } from '$lib/components/ui/input';
  import { NativeSelect } from '$lib/components/ui/native-select';
  import { Field, Fieldset } from '$lib/ui';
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

<Fieldset legend="Leads to" {error}>
  <div class="grid gap-3 sm:grid-cols-[minmax(0,12rem)_minmax(0,1fr)] sm:items-start">
    <Field label="Kind of link">
      {#snippet children(props)}
        <NativeSelect
          {...props}
          class="w-full"
          value={target.kind}
          onchange={(event) => changeKind(event.currentTarget.value)}
        >
          {#each kinds as kind (kind)}<option value={kind}>{names[kind]}</option>{/each}
        </NativeSelect>
      {/snippet}
    </Field>
    {#if target.kind === 'node'}
      <div class="grid gap-1.5">
        <!-- The search box names itself; this lines it up with the other fields. -->
        <span class="text-sm font-medium" aria-hidden="true">Content</span>
        <ContentPicker known={options.nodes} bind:value={target.value} />
      </div>
    {:else if target.kind === 'term'}
      <Field label="Term">
        {#snippet children(props)}
          <NativeSelect {...props} class="w-full" aria-invalid={error ? 'true' : undefined} bind:value={target.value}>
            {#each options.terms as term (term.id)}<option value={term.id}>{term.name}</option>{/each}
          </NativeSelect>
        {/snippet}
      </Field>
    {:else if target.kind === 'view'}
      <Field label="View">
        {#snippet children(props)}
          <NativeSelect {...props} class="w-full" aria-invalid={error ? 'true' : undefined} bind:value={target.value}>
            {#each options.views as view (view.id)}<option value={view.id}>{view.name}</option>{/each}
          </NativeSelect>
        {/snippet}
      </Field>
    {:else}
      <Field label="Address" description="A path on this site, such as /about, or a full web address.">
        {#snippet children(props)}
          <Input
            {...props}
            type="text"
            placeholder="/about"
            aria-invalid={error ? 'true' : undefined}
            bind:value={target.value}
          />
        {/snippet}
      </Field>
    {/if}
  </div>
</Fieldset>
