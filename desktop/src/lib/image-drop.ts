import type { EditorView } from '@codemirror/view';

type DropTarget = Pick<EditorView, 'posAtCoords' | 'coordsAtPos'> & {
  scrollDOM: Pick<HTMLElement, 'contains'>;
};

/** Take ownership before CodeMirror reads files as text or the WebView navigates. */
export function imageDropHandler(
  editor: () => DropTarget | undefined,
  show: (caret: ReturnType<EditorView['coordsAtPos']>) => void,
  insert: (file: File | null, at: number) => void,
) {
  return (event: DragEvent) => {
    const data = event.dataTransfer;
    if (!data || (!data.types.includes('Files') && !data.files.length)) return;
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
  insert: (file: File | null, at: number) => void,
) {
  const caret = document.createElement('div');
  caret.className = 'image-drop-caret';
  const clear = () => caret.remove();
  const handle = imageDropHandler(
    editor,
    (rect) => {
      if (!rect) return clear();
      caret.style.left = `${rect.left}px`;
      caret.style.top = `${rect.top}px`;
      caret.style.height = `${rect.bottom - rect.top}px`;
      if (!caret.isConnected) document.body.append(caret);
    },
    insert,
  );
  const controller = new AbortController();
  const options = { capture: true, signal: controller.signal };
  window.addEventListener('dragover', handle, options);
  window.addEventListener('drop', handle, options);
  window.addEventListener('dragleave', clear, options);
  window.addEventListener('dragend', clear, options);
  window.addEventListener('blur', clear, options);
  return () => {
    controller.abort();
    clear();
  };
}
