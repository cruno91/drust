<script lang="ts">
  import { Link, router } from '@inertiajs/svelte';
  import ChevronsUpDown from '@lucide/svelte/icons/chevrons-up-down';
  import KeyRound from '@lucide/svelte/icons/key-round';
  import LogOut from '@lucide/svelte/icons/log-out';
  import UserRound from '@lucide/svelte/icons/user-round';
  import * as DropdownMenu from '$lib/components/ui/dropdown-menu';
  import { cn } from '$lib/utils';

  /** The signed-in person's name, opening their account links and logging out. */
  let { name, class: className, side = 'top' }: { name: string; class?: string; side?: 'top' | 'bottom' } =
    $props();
</script>

<DropdownMenu.Root>
  <DropdownMenu.Trigger
    class={cn(
      'hover:bg-sidebar-accent data-open:bg-sidebar-accent flex min-h-10 w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-sm',
      className,
    )}
  >
    <span
      class="bg-primary text-primary-foreground inline-flex size-7 shrink-0 items-center justify-center rounded-full text-xs font-semibold uppercase"
      aria-hidden="true">{name.slice(0, 1)}</span
    >
    <span class="min-w-0 flex-1 truncate font-medium"><span class="sr-only">Account: </span>{name}</span>
    <ChevronsUpDown class="size-4 shrink-0 opacity-70" aria-hidden="true" />
  </DropdownMenu.Trigger>
  <DropdownMenu.Content {side} align="start" class="min-w-56">
    <DropdownMenu.Item>
      {#snippet child({ props })}
        <Link {...props} href="/user/account"><UserRound aria-hidden="true" />Your account</Link>
      {/snippet}
    </DropdownMenu.Item>
    <DropdownMenu.Item>
      {#snippet child({ props })}
        <Link {...props} href="/user/account/two-factor"><KeyRound aria-hidden="true" />Two-factor login</Link>
      {/snippet}
    </DropdownMenu.Item>
    <DropdownMenu.Separator />
    <DropdownMenu.Item onSelect={() => router.post('/user/logout')}>
      <LogOut aria-hidden="true" />Log out
    </DropdownMenu.Item>
  </DropdownMenu.Content>
</DropdownMenu.Root>
