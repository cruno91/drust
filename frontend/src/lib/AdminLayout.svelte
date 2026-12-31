<script lang="ts">
  import { Link, page } from '@inertiajs/svelte';
  import ExternalLink from '@lucide/svelte/icons/external-link';
  import { onMount, type Snippet } from 'svelte';
  import * as Sidebar from '$lib/components/ui/sidebar';
  import ModeSwitch from '$lib/ui/ModeSwitch.svelte';
  import { activeLink, grouped, iconFor } from './adminNav';
  import type { CurrentUser } from './types';
  import UserMenu from './UserMenu.svelte';

  /** Administration pages: a sidebar of everything there is to run, and the page. */
  let { children }: { children: Snippet } = $props();
  const user = $derived(page.props.user as CurrentUser | null);
  const links = $derived(user?.adminLinks ?? []);
  const groups = $derived(grouped(links));
  const path = $derived(page.url.split(/[?#]/)[0]);
  const active = $derived(activeLink(links, path));

  // The sidebar stays as it was left. Administration pages are only drawn in
  // the browser, so the cookie can be read here.
  let open = $state(true);
  onMount(() => {
    open = !document.cookie.split('; ').includes('sidebar_state=false');
  });
</script>

<Sidebar.Provider bind:open>
  <Sidebar.Root collapsible="offcanvas">
    <Sidebar.Header class="border-sidebar-border border-b">
      <Link
        href="/"
        data-slot="site-link"
        class="hover:bg-sidebar-accent flex min-h-10 items-center gap-2 rounded-md px-2 py-1.5 font-semibold"
      >
        <span
          class="bg-sidebar-primary text-sidebar-primary-foreground inline-flex size-7 shrink-0 items-center justify-center rounded-md text-sm"
          aria-hidden="true">{page.props.site.name.slice(0, 1)}</span
        >
        <span class="min-w-0 flex-1 truncate">{page.props.site.name}</span>
        <ExternalLink class="size-4 shrink-0 opacity-70" aria-hidden="true" />
        <span class="sr-only">(view the site)</span>
      </Link>
    </Sidebar.Header>
    <Sidebar.Content>
      <nav aria-label="Administration">
        {#each groups as group (group.label)}
          <Sidebar.Group>
            <Sidebar.GroupLabel>
              {#snippet child({ props })}
                <h2 {...props} data-slot="sidebar-group-label">{group.label}</h2>
              {/snippet}
            </Sidebar.GroupLabel>
            <Sidebar.GroupContent>
              <Sidebar.Menu>
                {#each group.links as link (link.url)}
                  {const Icon = $derived(iconFor(link.url))}
                  <Sidebar.MenuItem>
                    <Sidebar.MenuButton isActive={link.url === active}>
                      {#snippet child({ props })}
                        <Link
                          {...props}
                          href={link.url}
                          aria-current={link.url === active ? 'page' : undefined}
                        >
                          <Icon aria-hidden="true" />
                          <span>{link.label}</span>
                        </Link>
                      {/snippet}
                    </Sidebar.MenuButton>
                  </Sidebar.MenuItem>
                {/each}
              </Sidebar.Menu>
            </Sidebar.GroupContent>
          </Sidebar.Group>
        {/each}
      </nav>
    </Sidebar.Content>
    {#if user}
      <Sidebar.Footer class="border-sidebar-border border-t">
        <UserMenu name={user.name} />
      </Sidebar.Footer>
    {/if}
  </Sidebar.Root>
  <Sidebar.Inset class="min-w-0">
    <header
      class="bg-background/95 sticky top-0 z-10 flex h-14 items-center gap-2 border-b px-3 backdrop-blur md:px-6"
    >
      <Sidebar.Trigger class="-ml-1 size-9" />
      <span class="bg-border mx-1 h-5 w-px" aria-hidden="true"></span>
      <span class="text-muted-foreground truncate text-sm">Administration</span>
      <span class="flex-1"></span>
      <ModeSwitch />
    </header>
    <main id="main" tabindex="-1" class="mx-auto w-full max-w-6xl px-4 py-6 outline-none md:px-8 md:py-8">
      {@render children()}
    </main>
  </Sidebar.Inset>
</Sidebar.Provider>
