<script lang="ts">
  import { Link } from '@inertiajs/svelte';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import FilePlus from '@lucide/svelte/icons/file-plus';
  import { PageHeader } from '$lib/ui';

  let { types }: { types: { id: string; label: string }[] } = $props();
</script>

<PageHeader
  title="Add content"
  description="Choose what kind of content to add."
  breadcrumbs={[{ label: 'Content', href: '/admin/content' }]}
/>

<ul class="m-0 grid list-none gap-3 p-0 sm:grid-cols-2 lg:grid-cols-3">
  {#each types as type (type.id)}
    <li>
      <Link
        href={`/node/add/${type.id}`}
        data-slot="type-link"
        class="bg-card text-card-foreground hover:bg-muted/50 hover:border-ring/60 flex min-h-16 items-center gap-3 rounded-xl border p-4 font-medium no-underline shadow-xs transition-colors"
      >
        <span class="bg-primary/10 text-primary inline-flex size-9 shrink-0 items-center justify-center rounded-lg">
          <FilePlus class="size-5" aria-hidden="true" />
        </span>
        <span class="min-w-0 flex-1"><span class="sr-only">Add </span>{type.label}</span>
        <ChevronRight class="text-muted-foreground size-4 shrink-0" aria-hidden="true" />
      </Link>
    </li>
  {/each}
</ul>
