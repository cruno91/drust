<script lang="ts">
  import Monitor from '@lucide/svelte/icons/monitor';
  import Moon from '@lucide/svelte/icons/moon';
  import Sun from '@lucide/svelte/icons/sun';
  import { onMount } from 'svelte';
  import { Button, type ButtonVariant } from '$lib/components/ui/button';
  import * as DropdownMenu from '$lib/components/ui/dropdown-menu';
  import { currentMode, type Mode, setMode } from './mode';

  /** Chooses light, dark or the system's setting, for every page from now on. */
  let { variant = 'ghost', class: className }: { variant?: ButtonVariant; class?: string } = $props();

  let mode = $state<Mode>('system');
  onMount(() => {
    mode = currentMode();
  });
  const names: Record<Mode, string> = { light: 'Light', dark: 'Dark', system: 'System' };
  const icons = { light: Sun, dark: Moon, system: Monitor };
  const Icon = $derived(icons[mode]);
</script>

<DropdownMenu.Root>
  <DropdownMenu.Trigger>
    {#snippet child({ props })}
      <Button {...props} {variant} size="icon" class={className} aria-label="Colour mode: {names[mode]}">
        <Icon aria-hidden="true" />
      </Button>
    {/snippet}
  </DropdownMenu.Trigger>
  <DropdownMenu.Content align="end" class="w-40">
    <DropdownMenu.Group>
      <DropdownMenu.GroupHeading>Colour mode</DropdownMenu.GroupHeading>
      <DropdownMenu.RadioGroup
        bind:value={() => mode, (value) => {
          mode = value as Mode;
          setMode(mode);
        }}
      >
        {#each ['light', 'dark', 'system'] as const as choice (choice)}
          {const ChoiceIcon = $derived(icons[choice])}
          <DropdownMenu.RadioItem value={choice}>
            <ChoiceIcon aria-hidden="true" />{names[choice]}
          </DropdownMenu.RadioItem>
        {/each}
      </DropdownMenu.RadioGroup>
    </DropdownMenu.Group>
  </DropdownMenu.Content>
</DropdownMenu.Root>
