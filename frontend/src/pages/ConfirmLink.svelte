<script lang="ts">
  import { page, useForm } from '@inertiajs/svelte';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { PageHeader } from '$lib/ui';

  let { heading, message, button }: { heading: string; message: string; button: string } = $props();

  const form = useForm({});

  // Opening the link does nothing by itself, because programs that check links
  // in email would use it up. The button does.
  function submit(event: SubmitEvent) {
    event.preventDefault();
    form.post(window.location.pathname);
  }
</script>

<div class="mx-auto grid w-full max-w-md gap-6 sm:py-6">
  <p class="font-display m-0 text-center text-xl font-bold tracking-tight">{page.props.site.name}</p>
  <Card.Root>
    <Card.Header>
      <PageHeader title={heading} description={message} class="mb-0" />
    </Card.Header>
    <Card.Content>
      <form class="grid" onsubmit={submit}>
        <Button type="submit" size="lg" class="w-full" disabled={form.processing}>{button}</Button>
      </form>
    </Card.Content>
  </Card.Root>
</div>
