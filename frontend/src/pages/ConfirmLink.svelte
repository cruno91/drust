<script lang="ts">
  import Title from '../lib/Title.svelte';
  import { useForm } from '@inertiajs/svelte';

  let { heading, message, button }: { heading: string; message: string; button: string } =
    $props();

  const form = useForm({});

  // Opening the link does nothing by itself, because programs that check links
  // in email would use it up. The button does.
  function submit(event: SubmitEvent) {
    event.preventDefault();
    form.post(window.location.pathname);
  }
</script>

<Title text={heading} />

<h1>{heading}</h1>
<p>{message}</p>
<form onsubmit={submit}>
  <button disabled={form.processing}>{button}</button>
</form>
