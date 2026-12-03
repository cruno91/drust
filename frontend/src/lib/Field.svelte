<script lang="ts">
  import type { Snippet } from 'svelte';

  let { label, error, children }: { label: string; error?: string; children: Snippet } = $props();
</script>

<div class="field">
  <label class="field">
    <span>{label}</span>
    {@render children()}
  </label>
  {#if error}<span class="error" role="alert">{error}</span>{/if}
</div>
