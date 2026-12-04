<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { Link, router } from '@inertiajs/svelte';
  import { untrack } from 'svelte';
  import Field from '../lib/Field.svelte';
  import MenuLinks from '../lib/MenuLinks.svelte';
  import type { LinkOptions, Menu } from '../lib/menus';
  import type { Errors } from '../lib/types';

  interface Props {
    menu: Menu;
    options: LinkOptions;
    errors: Errors;
  }
  let { menu, options, errors }: Props = $props();

  // Kept as it was when the form opened, so that the server can tell whether
  // someone else has changed it since.
  const original = untrack(() => $state.snapshot(menu));
  let form = $state(structuredClone(original));
  let checked = $state(false);
  const complete = $derived(
    form.links.flatMap((link) => [link, ...link.children]).every(({ target }) => target.value),
  );

  function save(event: SubmitEvent) {
    event.preventDefault();
    checked = true;
    if (complete) {
      router.post('/admin/menus', { original, changed: $state.snapshot(form) } as any);
    }
  }

  function remove() {
    if (confirm(`Delete the menu “${original.label}”?`)) {
      router.post(`/admin/menus/${original.id}/delete`);
    }
  }
</script>

<Title text={`${original.label}`} />

<p><Link href="/admin/menus">Menus</Link></p>
<h1>{original.label}</h1>
<form onsubmit={save}>
  {#if errors.form}<p class="error" role="alert">{errors.form}</p>{/if}
  <Field label="Name" error={errors.label}><input type="text" bind:value={form.label} /></Field>
  <MenuLinks bind:links={form.links} {options} {errors} path="links" canNest />
  {#if checked && !complete}
    <p class="error" role="alert">Choose where each link leads.</p>
  {/if}
  <div class="row">
    <button>Save</button>
    <button type="button" class="danger" onclick={remove}>Delete</button>
  </div>
</form>
