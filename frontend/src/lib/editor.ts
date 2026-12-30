import { Editor, Node, type EditorOptions } from '@tiptap/core';
import StarterKit from '@tiptap/starter-kit';

/** An image from the media library, stored by its ID. */
const mediaImage = (thumbnail: (id: number) => string | null | undefined) =>
  Node.create({
    name: 'mediaImage',
    group: 'block',
    atom: true,
    draggable: true,
    addAttributes: () => ({
      id: {
        parseHTML: (element) => Number(element.dataset.media),
        renderHTML: ({ id }) => ({ 'data-media': id }),
      },
    }),
    parseHTML: () => [{ tag: 'img[data-media]' }],
    renderHTML: ({ HTMLAttributes }) => ['img', HTMLAttributes],
    addNodeView:
      () =>
      ({ node }) => {
        const src = thumbnail(node.attrs.id);
        if (!src) {
          const dom = document.createElement('p');
          dom.className = 'text-muted-foreground rounded-md border border-dashed px-3 py-6 text-center text-sm';
          dom.textContent = 'Deleted image';
          return { dom };
        }
        const dom = document.createElement('img');
        dom.src = src;
        dom.alt = 'Image from the media library';
        dom.className = 'rounded-md';
        return { dom };
      },
  });

/** Offers the formatting that the server keeps. */
export function createEditor(
  options: Partial<EditorOptions>,
  thumbnail: (id: number) => string | null | undefined,
) {
  return new Editor({
    ...options,
    extensions: [
      mediaImage(thumbnail),
      StarterKit.configure({ heading: { levels: [2, 3, 4] }, link: { openOnClick: false } }),
    ],
  });
}
