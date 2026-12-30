<script lang="ts">
  import ArrowDown from '@lucide/svelte/icons/arrow-down';
  import ArrowUp from '@lucide/svelte/icons/arrow-up';
  import { onMount, tick } from 'svelte';
  import { Button } from '$lib/components/ui/button';
  import { announce, prepareAnnouncer } from './structure';

  /**
   * Buttons that move an item in a list, for everyone who cannot or does not
   * want to drag (WCAG 2.5.7). Focus stays on the button after the move, and the
   * new place is announced.
   */
  interface Props {
    /** What moves, as people see it, for “Move Title up”. */
    name: string;
    index: number;
    count: number;
    /** Moves the item one place: -1 is up. */
    onmove: (by: -1 | 1) => void;
  }
  let { name, index, count, onmove }: Props = $props();
  let up = $state<HTMLElement | null>(null);
  let down = $state<HTMLElement | null>(null);

  onMount(prepareAnnouncer);

  async function move(by: -1 | 1) {
    onmove(by);
    await tick();
    // At the top or the bottom, the button pressed is switched off: the other one gets the focus.
    const pressed = by < 0 ? up : down;
    const other = by < 0 ? down : up;
    const target = pressed && !(pressed as HTMLButtonElement).disabled ? pressed : other;
    target?.focus();
    announce(`${name} moved to position ${index + 1} of ${count}.`);
  }
</script>

<span class="inline-flex items-center">
  <Button
    bind:ref={up}
    variant="ghost"
    size="icon-sm"
    disabled={index === 0}
    aria-label="Move {name} up"
    onclick={() => move(-1)}
  >
    <ArrowUp aria-hidden="true" />
  </Button>
  <Button
    bind:ref={down}
    variant="ghost"
    size="icon-sm"
    disabled={index >= count - 1}
    aria-label="Move {name} down"
    onclick={() => move(1)}
  >
    <ArrowDown aria-hidden="true" />
  </Button>
</span>
