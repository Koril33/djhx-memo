import type { EditorView } from '@codemirror/view';

type DropTarget = Pick<EditorView, 'posAtCoords' | 'coordsAtPos'> & {
  scrollDOM: Pick<HTMLElement, 'contains'>;
  state: { readonly doc: object };
};

export const MAX_IMAGE_BATCH = 9;
export type DroppedImage = File | File[] | { token: string };
export type NativeImageDrop = {
  kind: 'over' | 'release' | 'drop' | 'leave';
  id?: string;
  x: number;
  y: number;
  token: string | null;
  error?: 'ATTACHMENT_BATCH_LIMIT' | 'ATTACHMENT_READ_FAILED' | null;
};

type DropEditor = () => DropTarget | undefined;
type ShowCaret = (caret: ReturnType<EditorView['coordsAtPos']>, count?: number) => void;
export type ImageDropHint = {
  left: number;
  top: number;
  width: number;
  height: number;
  count?: number;
  placement: 'start' | 'center' | 'end';
};
type ShowHint = (hint: ImageDropHint | null) => void;
const hints = new WeakMap<EditorView, ShowHint>();

/** Bind feedback to the view that received the drag, including during pane changes. */
export function bindImageDropHint(view: EditorView, render: ShowHint) {
  hints.set(view, render);
  return () => hints.delete(view);
}
type Insert = (
  file: DroppedImage | null,
  at: number,
  error?: NonNullable<NativeImageDrop['error']>,
) => void;

/** GTK supplies WebView-local logical pixels. Check the actual topmost element,
 * including in split mode, before requesting any native file access. */
export function nativeDropHandler(
  editor: DropEditor,
  show: ShowCaret,
  insert: Insert,
  documentKey: () => number,
) {
  let pending: { id: string; key: number; view: DropTarget; doc: object; at: number } | undefined;
  return ({ kind, id, x, y, token, error }: NativeImageDrop) => {
    if (kind === 'drop') {
      // GTK supplies file metadata asynchronously. Scrolling must not move the
      // insertion point, and changing a note can reuse the same editor view.
      if (!pending || id !== pending.id) return;
      const original = pending;
      pending = undefined;
      const current = editor();
      if (
        current === original.view &&
        current.state.doc === original.doc &&
        documentKey() === original.key
      ) {
        if (error) insert(null, original.at, error);
        else insert(token ? { token } : null, original.at);
      }
      return;
    }
    if (kind === 'release' || kind === 'over') pending = undefined;
    if (kind === 'leave' || !Number.isFinite(x) || !Number.isFinite(y)) return show(null);
    const view = editor();
    const target = document.elementFromPoint(x, y);
    if (!view || !target || !view.scrollDOM.contains(target)) return show(null);
    const at = view.posAtCoords({ x, y }, false);
    if (kind === 'over') return show(view.coordsAtPos(at));
    show(null);
    if (kind === 'release' && id)
      pending = { id, key: documentKey(), view, doc: view.state.doc, at };
  };
}

/** Take ownership before CodeMirror reads files as text or the WebView navigates. */
export function imageDropHandler(
  editor: DropEditor,
  show: ShowCaret,
  insert: Insert,
  linux = () => false,
) {
  return (event: DragEvent) => {
    const data = event.dataTransfer;
    if (!data) return;
    if (!data.types.includes('Files') && !data.files.length) {
      // WebKitGTK may also offer the URI as plain text. GTK owns URI transfers
      // on Linux, including a failed or cancelled file hand-off.
      if (linux() && data.types.includes('text/uri-list')) {
        event.preventDefault();
        event.stopPropagation();
        if (event.type === 'drop') show(null);
      }
      return;
    }
    event.preventDefault();
    event.stopPropagation();
    const view = editor();
    const over =
      event.isTrusted && view && view.scrollDOM.contains(event.target as Node) ? view : null;
    if (event.type === 'dragover') data.dropEffect = over ? 'copy' : 'none';
    if (!over) {
      show(null);
      return;
    }
    const at = over.posAtCoords({ x: event.clientX, y: event.clientY }, false);
    if (event.type === 'dragover') {
      // Only the item kinds are available before drop in protected mode.
      let count = 0;
      if (data.items) {
        for (let i = 0; i < data.items.length; i++) {
          if (data.items[i].kind === 'file') count++;
          if (count > MAX_IMAGE_BATCH) break;
        }
      }
      const caret = over.coordsAtPos(at);
      if (count > 1) show(caret, count);
      else show(caret);
    } else {
      show(null);
      // File.type and extensions are hints only. Core verifies the actual bytes.
      if (data.files.length > MAX_IMAGE_BATCH) return insert(null, at, 'ATTACHMENT_BATCH_LIMIT');
      const files = Array.from(data.files);
      if (!files.length || files.some((file) => !file.size)) return insert(null, at);
      insert(files.length === 1 ? files[0] : files, at);
    }
  };
}

/** Share file feedback between native and browser editors. The bounds exclude
 * search, lint and preview panels. Neither layer participates in hit testing. */
export function installImageDrop(
  editor: () => EditorView | undefined,
  insert: Insert,
  linux: () => boolean,
  documentKey: () => number,
) {
  const caret = document.createElement('div');
  caret.className = 'image-drop-caret';
  let hint: ShowHint | undefined;
  const clear = () => {
    caret.remove();
    hint?.(null);
    hint = undefined;
  };
  const show: ShowCaret = (rect, count) => {
    const view = editor();
    const host = view?.dom.parentElement;
    if (!rect || !view || !host) return clear();
    const render = hints.get(view);
    if (hint !== render) clear();
    if (render) {
      hint = render;
      const outer = host.getBoundingClientRect();
      const pane = view.scrollDOM.getBoundingClientRect();
      // Move the badge only if it would cover the insertion line.
      const dy = (rect.top + rect.bottom - pane.top - pane.bottom) / 2;
      const nearby = Math.abs(rect.left - pane.left - pane.width / 2) < 150 && Math.abs(dy) < 82;
      render({
        placement: !nearby ? 'center' : pane.height > 420 || dy >= 0 ? 'start' : 'end',
        left: pane.left - outer.left,
        top: pane.top - outer.top,
        width: pane.width,
        height: pane.height,
        count,
      });
    }
    caret.style.left = `${rect.left}px`;
    caret.style.top = `${rect.top}px`;
    caret.style.height = `${rect.bottom - rect.top}px`;
    if (!caret.isConnected) document.body.append(caret);
  };
  const handle = imageDropHandler(editor, show, insert, linux);
  const controller = new AbortController();
  const options = { capture: true, signal: controller.signal };
  window.addEventListener('dragover', handle, options);
  window.addEventListener('drop', handle, options);
  window.addEventListener(
    'dragleave',
    (event) => {
      const target = event.relatedTarget;
      if (!(target instanceof Node) || !editor()?.scrollDOM.contains(target)) clear();
    },
    options,
  );
  window.addEventListener(
    'keydown',
    (event) => {
      if (event.key === 'Escape') clear();
    },
    options,
  );
  window.addEventListener('resize', clear, options);
  window.addEventListener('dragend', clear, options);
  window.addEventListener('blur', clear, options);
  return {
    native: nativeDropHandler(editor, show, insert, documentKey),
    stop() {
      controller.abort();
      clear();
    },
  };
}
