import { EditorSelection, type EditorState, type Text } from '@codemirror/state';
import { drawSelection, EditorView, layer, RectangleMarker, ViewPlugin } from '@codemirror/view';

const highlightName = 'memo-editor-selection';
const activeAttribute = 'data-memo-selection';

type Span = { from: number; to: number };

function hasSelection(state: EditorState) {
  return state.selection.ranges.some((range) => !range.empty);
}

/** Never map positions inside CodeMirror's off-screen placeholders to DOM nodes. */
export function visibleSelection({
  state,
  visibleRanges,
}: Pick<EditorView, 'state' | 'visibleRanges'>) {
  const spans: Span[] = [];
  for (const range of state.selection.ranges) {
    if (range.empty) continue;
    for (const visible of visibleRanges) {
      const from = Math.max(range.from, visible.from);
      const to = Math.min(range.to, visible.to);
      if (from < to) spans.push({ from, to });
    }
  }
  return spans;
}

/** A hard break occupies one document position. A soft wrap occupies none. */
export function selectedBreaks(doc: Text, { from, to }: Span) {
  const breaks: number[] = [];
  for (let end = doc.lineAt(from).to; end < to; end = doc.lineAt(end + 1).to) {
    breaks.push(end);
  }
  return breaks;
}

function textRanges(view: EditorView) {
  const ranges: Range[] = [];
  try {
    for (const { from, to } of visibleSelection(view)) {
      const start = view.domAtPos(from, 1);
      const end = view.domAtPos(to, -1);
      const range = view.dom.ownerDocument.createRange();
      range.setStart(start.node, start.offset);
      range.setEnd(end.node, end.offset);
      if (range.collapsed) return [];
      ranges.push(range);
    }
    return ranges;
  } catch {
    // A DOM replacement during composition can invalidate an endpoint.
    return [];
  }
}

// WebKitGTK can retain a native caret after switching notes. Keep drawSelection
// in charge of the caret and replace only its full-width multiline backgrounds.
const textHighlight = ViewPlugin.define((view) => {
  let owned: Range[] = [];
  let destroyed = false;
  function paint(ranges: Range[]) {
    if (!ranges.length && !owned.length) return;
    const highlight = CSS.highlights.get(highlightName) ?? new Highlight();
    // The registry belongs to the document. Leave other editor instances intact.
    for (const range of owned) highlight.delete(range);
    for (const range of ranges) highlight.add(range);
    owned = ranges;
    if (highlight.size) CSS.highlights.set(highlightName, highlight);
    else CSS.highlights.delete(highlightName);
    view.scrollDOM.toggleAttribute(activeAttribute, ranges.length > 0);
  }
  const measure = {
    read: textRanges,
    write(ranges: Range[]) {
      if (!destroyed) paint(ranges);
    },
  };
  function refresh() {
    if (owned.length || hasSelection(view.state)) view.requestMeasure(measure);
  }
  refresh();
  return {
    update(update) {
      if (update.selectionSet || update.docChanged || update.viewportChanged) refresh();
    },
    docViewUpdate: refresh,
    destroy() {
      // setState replaces plugins, but a previous measure may still be queued.
      destroyed = true;
      paint([]);
    },
  };
});

// CSS highlights paint glyphs but have no box for a selected line break.
// Use CodeMirror's cursor coordinates to follow wrapping, scrolling and zoom.
const breakLayer = layer({
  above: false,
  class: 'memo-selection-breaks',
  update: (update) => update.selectionSet || update.docChanged || update.viewportChanged,
  markers(view) {
    const markers: RectangleMarker[] = [];
    for (const span of visibleSelection(view)) {
      for (const pos of selectedBreaks(view.state.doc, span)) {
        const end = EditorSelection.cursor(pos, -1);
        markers.push(...RectangleMarker.forRange(view, 'memo-selection-break', end));
      }
    }
    return markers;
  },
});

const supportsHighlight =
  typeof Highlight !== 'undefined' &&
  CSS.highlights &&
  CSS.supports(`selector(::highlight(${highlightName}))`);

/** Preserve the native Linux editor's logical selection and undo history.
 * Without custom highlights, keep CodeMirror's background visible on active lines. */
export const drawnSelection = [
  drawSelection(),
  supportsHighlight ? [textHighlight, breakLayer] : [],
  EditorView.contentAttributes.compute(['selection'], (state) => ({
    class: hasSelection(state) ? 'memo-drawn-range' : '',
  })),
  EditorView.theme({
    '.cm-content.memo-drawn-range .cm-activeLine': { backgroundColor: 'transparent' },
    [`.cm-scroller[${activeAttribute}] > .cm-selectionLayer`]: { visibility: 'hidden' },
    [`.cm-scroller:not([${activeAttribute}]) > .memo-selection-breaks`]: { visibility: 'hidden' },
    [`.cm-content::highlight(${highlightName}), .cm-content *::highlight(${highlightName})`]: {
      backgroundColor: 'var(--editor-selection)',
      color: 'var(--ink)',
    },
    '.memo-selection-break': { width: '0.42em', backgroundColor: 'var(--editor-selection)' },
  }),
];
