<script lang="ts">
  import { router } from '@inertiajs/svelte';
  import { untrack } from 'svelte';
  import Field from '../lib/Field.svelte';
  import type { LinkOptions, LinkTarget } from '../lib/menus';
  import TargetInput from '../lib/TargetInput.svelte';
  import Title from '../lib/Title.svelte';
  import { themes } from '../themes';
  import type { Errors } from '../lib/types';

  interface Settings {
    name: string;
    front_page: LinkTarget | null;
    theme: string;
    admin_theme: string;
    search_language: string;
  }
  let { settings, options, errors }: { settings: Settings; options: LinkOptions; errors: Errors } =
    $props();

  // Kept as it was when the form opened, so that the server can tell whether
  // someone else has changed it since.
  let original = untrack(() => $state.snapshot(settings));
  let form = $state(structuredClone(original));
  let saved = $state(false);
  let missing = $state(false);

  const languages = [
    ['simple', 'No language: words are matched exactly'],
    ['danish', 'Danish'],
    ['dutch', 'Dutch'],
    ['english', 'English'],
    ['finnish', 'Finnish'],
    ['french', 'French'],
    ['german', 'German'],
    ['italian', 'Italian'],
    ['norwegian', 'Norwegian'],
    ['portuguese', 'Portuguese'],
    ['russian', 'Russian'],
    ['spanish', 'Spanish'],
    ['swedish', 'Swedish'],
  ];

  // A stored theme that is no longer in the frontend still shows as chosen.
  function themeChoices(current: string) {
    if (themes.some(({ id }) => id === current)) return themes;
    return [...themes, { id: current, label: `Unknown theme (${current}), using the default look` }];
  }

  function save(event: SubmitEvent) {
    event.preventDefault();
    saved = false;
    missing = !!form.front_page && !form.front_page.value;
    if (missing) return;
    router.post('/admin/site', { original, changed: $state.snapshot(form) } as any, {
      onSuccess: () => {
        original = $state.snapshot(form);
        saved = true;
      },
    });
  }
</script>

<Title text="Settings" />

<h1>Settings</h1>
<form onsubmit={save}>
  {#if errors.form}<p class="error" role="alert">{errors.form}</p>{/if}
  <Field label="Site name" error={errors.name}>
    <input type="text" bind:value={form.name} />
  </Field>
  <Field label="Theme for the site" error={errors.theme}>
    <select bind:value={form.theme}>
      {#each themeChoices(form.theme) as { id, label }}<option value={id}>{label}</option>{/each}
    </select>
  </Field>
  <Field label="Theme for administration pages" error={errors.admin_theme}>
    <select bind:value={form.admin_theme}>
      {#each themeChoices(form.admin_theme) as { id, label }}<option value={id}>{label}</option>{/each}
    </select>
  </Field>
  <Field label="Language of search" error={errors.search_language}>
    <select bind:value={form.search_language}>
      {#each languages as [id, label]}<option value={id}>{label}</option>{/each}
    </select>
    <span class="muted">
      Decides which words count as the same, such as “run” and “running”. Changing it makes the
      site search its content again in the background.
    </span>
  </Field>
  <label class="check">
    <input
      type="checkbox"
      checked={!!form.front_page}
      onchange={(event) =>
        (form.front_page = event.currentTarget.checked ? { kind: 'node', value: null } : null)}
    />
    Choose what the front page shows, instead of the latest content
  </label>
  {#if form.front_page}
    <TargetInput
      {options}
      kinds={['node', 'view']}
      bind:target={form.front_page}
      error={missing ? 'Choose what to show.' : errors.front_page}
    />
  {/if}
  <div class="row">
    <button>Save</button>
    {#if saved}<span class="muted" role="status">Saved</span>{/if}
  </div>
</form>
