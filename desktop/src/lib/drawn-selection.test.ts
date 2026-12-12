import { EditorState } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import { expect, it } from 'vitest';
import { drawnSelection } from './drawn-selection';

function showsDrawnRange(state: EditorState): boolean {
  return state
    .facet(EditorView.contentAttributes)
    .some((attr) => typeof attr !== 'function' && attr.class === 'memo-drawn-range');
}

it.each([
  [1, 8, '甲,\nB乙!\n'],
  [8, 1, '甲,\nB乙!\n'],
  [1, 9, '甲,\nB乙!\nC'],
  [9, 1, '甲,\nB乙!\nC'],
] as const)('reveals the selection endpoints from %i to %i', (anchor, head, text) => {
  const doc = 'A甲,\nB乙!\nC丙?';
  const state = EditorState.create({ doc, extensions: drawnSelection });
  const selected = state.update({ selection: { anchor, head } }).state;
  const range = selected.selection.main;
  expect(showsDrawnRange(selected)).toBe(true);
  expect([range.anchor, range.head]).toEqual([anchor, head]);
  expect(selected.sliceDoc(range.from, range.to)).toBe(text);
  expect(showsDrawnRange(selected.update({ selection: { anchor: head } }).state)).toBe(false);
});
