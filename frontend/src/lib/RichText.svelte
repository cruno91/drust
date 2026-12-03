<script lang="ts">
  import type { Editor } from '@tiptap/core';
  import { onMount } from 'svelte';

  let { label, value = $bindable() }: { label: string; value: string } = $props();

  let element: HTMLElement;
  // Wrapped in a new object on every change, so that the buttons update.
  let current = $state.raw<{ editor: Editor }>();

  onMount(() => {
    let editor: Editor | undefined;
    let closed = false;
    // Loaded only where it is needed, because it is large.
    import('./editor').then(({ createEditor }) => {
      if (closed) return;
      editor = createEditor({
        element,
        content: value,
        editorProps: {
          attributes: { role: 'textbox', 'aria-multiline': 'true', 'aria-label': label },
        },
        onTransaction: ({ editor }) => (current = { editor }),
        onUpdate: ({ editor }) => (value = editor.getHTML()),
      });
      current = { editor };
    });
    return () => {
      closed = true;
      editor?.destroy();
    };
  });

  function setLink(editor: Editor) {
    const href = prompt('Link address', editor.getAttributes('link').href ?? 'https://');
    if (href === null) return;
    const chain = editor.chain().focus().extendMarkRange('link');
    (href ? chain.setLink({ href }) : chain.unsetLink()).run();
  }

  type Button = [name: string, active: (e: Editor) => boolean, run: (e: Editor) => unknown];
  const buttons: Button[] = [
    ['Bold', (e) => e.isActive('bold'), (e) => e.chain().focus().toggleBold().run()],
    ['Italic', (e) => e.isActive('italic'), (e) => e.chain().focus().toggleItalic().run()],
    ['Link', (e) => e.isActive('link'), setLink],
    [
      'Heading',
      (e) => e.isActive('heading', { level: 2 }),
      (e) => e.chain().focus().toggleHeading({ level: 2 }).run(),
    ],
    [
      'Subheading',
      (e) => e.isActive('heading', { level: 3 }),
      (e) => e.chain().focus().toggleHeading({ level: 3 }).run(),
    ],
    ['List', (e) => e.isActive('bulletList'), (e) => e.chain().focus().toggleBulletList().run()],
    [
      'Numbered list',
      (e) => e.isActive('orderedList'),
      (e) => e.chain().focus().toggleOrderedList().run(),
    ],
    ['Quote', (e) => e.isActive('blockquote'), (e) => e.chain().focus().toggleBlockquote().run()],
  ];
</script>

<div class="editor">
  {#if current}
    {@const { editor } = current}
    <div class="toolbar" role="toolbar" aria-label={`${label} formatting`}>
      {#each buttons as [name, active, run]}
        <!-- Clicking a button keeps the cursor in the text. -->
        <button
          type="button"
          aria-pressed={active(editor)}
          onmousedown={(event) => event.preventDefault()}
          onclick={() => run(editor)}
        >
          {name}
        </button>
      {/each}
    </div>
  {/if}
  <div class="prose" bind:this={element}></div>
</div>
