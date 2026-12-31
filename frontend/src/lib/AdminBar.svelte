<script lang="ts">
  import { Link, page } from '@inertiajs/svelte';
  import ChevronDown from '@lucide/svelte/icons/chevron-down';
  import * as DropdownMenu from '$lib/components/ui/dropdown-menu';
  import { grouped, iconFor } from './adminNav';
  import type { CurrentUser } from './types';
  import UserMenu from './UserMenu.svelte';

  /** On public pages, for people who are logged in: a way into administration. */
  const user = $derived(page.props.user as CurrentUser | null);
  const groups = $derived(grouped(user?.adminLinks ?? []));
</script>

{#if user}
  <div class="bg-foreground text-background text-sm" data-admin-bar>
    <nav aria-label="Administration" class="mx-auto flex max-w-none items-center gap-2 px-3 py-1">
      {#if groups.length}
        <DropdownMenu.Root>
          <DropdownMenu.Trigger
            class="hover:bg-background/15 data-open:bg-background/15 inline-flex min-h-8 items-center gap-1 rounded-md px-2 font-medium"
          >
            Administration<ChevronDown class="size-4" aria-hidden="true" />
          </DropdownMenu.Trigger>
          <DropdownMenu.Content align="start" class="max-h-[70vh] min-w-56">
            {#each groups as group (group.label)}
              <DropdownMenu.Group>
                <DropdownMenu.GroupHeading>{group.label}</DropdownMenu.GroupHeading>
                {#each group.links as link (link.url)}
                  {const Icon = $derived(iconFor(link.url))}
                  <DropdownMenu.Item>
                    {#snippet child({ props })}
                      <Link {...props} href={link.url}><Icon aria-hidden="true" />{link.label}</Link>
                    {/snippet}
                  </DropdownMenu.Item>
                {/each}
              </DropdownMenu.Group>
            {/each}
          </DropdownMenu.Content>
        </DropdownMenu.Root>
      {/if}
      <span class="flex-1"></span>
      <div class="w-auto max-w-56">
        <UserMenu
          name={user.name}
          side="bottom"
          class="hover:bg-background/15 data-open:bg-background/15 min-h-8 py-1 [&>span:first-child]:size-6"
        />
      </div>
    </nav>
  </div>
{/if}
