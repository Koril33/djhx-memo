import { mount, unmount } from 'svelte';
import ImageViewer from '../ImageViewer.svelte';
import type { Language } from './i18n';
import type { Occurrence, PictureProvider, Point } from './image-viewer';
import { safeUrl } from './markdown';

type Binding = {
  provider: PictureProvider;
  language: Language;
  snapshot: string;
  markup: string;
  enabled: boolean;
  onViewerChange?: (snapshot: string) => void;
};

/** Enumerate the renderer's verified occurrences, including references outside
 * the thumbnail viewport. Raw Markdown HTML is escaped by the renderer. */
function occurrences(root: HTMLElement): Occurrence[] {
  return Array.from(
    root.querySelectorAll<HTMLElement>('[data-attachment-url],[data-attachment-missing]'),
    (node) => {
      const href = node.closest<HTMLElement>('[data-attachment-link]')?.dataset.attachmentLink;
      return {
        node,
        alt: node.dataset.attachmentAlt ?? '',
        url: node.dataset.attachmentUrl,
        link: href ? (safeUrl(href) ?? undefined) : undefined,
      };
    },
  );
}

/** Delegate actions because the preview mounts and evicts images as it scrolls.
 * Never transfer an active viewer, menu or async write to a new snapshot. */
export function imageActions(root: HTMLElement, binding: Binding) {
  let start: Point | undefined;
  let dispose: (() => void) | undefined;
  const pointer = (event: PointerEvent) => {
    start = { x: event.clientX, y: event.clientY };
  };

  function activate(event: MouseEvent | KeyboardEvent) {
    if (!(event.target instanceof Element) || event.defaultPrevented || !binding.enabled) return;
    const keyboard = event instanceof KeyboardEvent;
    const menu = keyboard
      ? event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10')
      : event.type === 'contextmenu';
    if (
      keyboard &&
      (event.isComposing || event.repeat || (!menu && !['Enter', ' '].includes(event.key)))
    )
      return;
    const anchor = event.target.closest<HTMLImageElement>('.attachment-ready img');
    if (!anchor || !root.contains(anchor) || !anchor.complete || !anchor.naturalWidth) return;
    if (!keyboard) {
      if (
        menu &&
        (('pointerType' in event && event.pointerType === 'touch') ||
          window.matchMedia('(pointer: coarse)').matches)
      )
        return;
      if (
        !menu &&
        start &&
        event.detail &&
        Math.hypot(start.x - event.clientX, start.y - event.clientY) > 6
      )
        return;
      const selection = window.getSelection();
      if (selection && !selection.isCollapsed && selection.toString()) return;
    }
    event.preventDefault();
    event.stopImmediatePropagation();
    const sequence = occurrences(root);
    const initial = sequence.findIndex((item) => item.node === anchor.parentElement);
    if (initial < 0) return;
    dispose?.();
    const bounds = anchor.getBoundingClientRect();
    const context = menu
      ? keyboard || (!event.clientX && !event.clientY)
        ? { x: bounds.left, y: bounds.top + bounds.height / 2 }
        : { x: event.clientX, y: event.clientY }
      : undefined;
    const instance = mount(ImageViewer, {
      target: document.body,
      props: {
        sequence,
        initial,
        context,
        provider: binding.provider,
        language: binding.language,
        close,
      },
    });
    function close() {
      if (dispose !== destroy) return;
      destroy();
      const target = anchor?.isConnected ? anchor : root;
      if (target === root) root.tabIndex = -1;
      target.focus({ preventScroll: true });
    }
    function destroy() {
      dispose = undefined;
      binding.onViewerChange?.('');
      void unmount(instance);
    }
    dispose = destroy;
    binding.onViewerChange?.(binding.snapshot);
  }
  root.addEventListener('pointerdown', pointer, true);
  root.addEventListener('click', activate, true);
  root.addEventListener('contextmenu', activate, true);
  root.addEventListener('keydown', activate, true);
  return {
    update(next: Binding) {
      if (
        !next.enabled ||
        next.snapshot !== binding.snapshot ||
        next.language !== binding.language ||
        next.markup !== binding.markup
      )
        dispose?.();
      binding = next;
    },
    destroy() {
      dispose?.();
      root.removeEventListener('pointerdown', pointer, true);
      root.removeEventListener('click', activate, true);
      root.removeEventListener('contextmenu', activate, true);
      root.removeEventListener('keydown', activate, true);
    },
  };
}
