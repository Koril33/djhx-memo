import { drawSelection, EditorView } from '@codemirror/view';

/** On WebKitGTK the opaque active line sits above the selection layer. Reveal
 * the full range without changing the actual selection, cursor or undo history. */
export const drawnSelection = [
  drawSelection(),
  EditorView.contentAttributes.compute(['selection'], (state) => ({
    class: state.selection.ranges.some((range) => !range.empty) ? 'memo-drawn-range' : '',
  })),
  EditorView.theme({
    '.cm-content.memo-drawn-range .cm-activeLine': { backgroundColor: 'transparent' },
  }),
];
