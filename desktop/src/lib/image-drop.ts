import type { EditorView } from '@codemirror/view';

type DropTarget = Pick<EditorView, 'posAtCoords' | 'coordsAtPos'> & {
  scrollDOM: Pick<HTMLElement, 'contains'>;
  state: { readonly doc: object };
};

export type DroppedImage = File | { token: string };
export type NativeImageDrop = {
  kind: 'over' | 'release' | 'drop' | 'leave';
  id?: string;
  x: number;
  y: number;
  token: string | null;
};

type DropEditor = () => DropTarget | undefined;
type ShowCaret = (caret: ReturnType<EditorView['coordsAtPos']>) => void;
type Insert = (file: DroppedImage | null, at: number) => void;

/** GTK supplies WebView-local logical pixels. Check the actual topmost element,
 * including in split mode, before requesting any native file access. */
export function nativeDropHandler(
  editor: DropEditor,
  show: ShowCaret,
  insert: Insert,
  documentKey: () => number,
) {
  let pending: { id: string; key: number; view: DropTarget; doc: object; at: number } | undefined;
  return ({ kind, id, x, y, token }: NativeImageDrop) => {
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
        insert(token ? { token } : null, original.at);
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
      show(over.coordsAtPos(at));
    } else {
      show(null);
      // File.type and extensions are hints only. Core verifies the actual bytes.
      const file = data.files.length === 1 ? data.files[0] : null;
      insert(file?.size ? file : null, at);
    }
  };
}

/** Limit browser file handling to the native client's active source pane. */
export function installImageDrop(
  editor: () => EditorView | undefined,
  insert: Insert,
  linux: () => boolean,
  documentKey: () => number,
) {
  const caret = document.createElement('div');
  caret.className = 'image-drop-caret';
  const clear = () => caret.remove();
  const show: ShowCaret = (rect) => {
    if (!rect) return clear();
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
  window.addEventListener('dragleave', clear, options);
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
