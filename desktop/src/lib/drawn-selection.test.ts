import { EditorSelection, EditorState } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import { expect, it } from 'vitest';
import { drawnSelection, selectedBreaks, visibleSelection } from './drawn-selection';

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

it.each([
  [1, 7],
  [7, 1],
])('clips %i to %i at both viewport edges and skips hidden text', (anchor, head) => {
  const state = EditorState.create({ doc: '012345678', selection: { anchor, head } });
  const visibleRanges = [
    { from: 0, to: 3 },
    { from: 5, to: 9 },
  ];
  expect(visibleSelection({ state, visibleRanges })).toEqual([
    { from: 1, to: 3 },
    { from: 5, to: 7 },
  ]);
  expect(visibleSelection({ state, visibleRanges: [{ from: 7, to: 9 }] })).toEqual([]);
});

it('marks only selected hard breaks, including an empty line and a final LF', () => {
  const { doc } = EditorState.create({ doc: '甲😀  \n\n乙\n' });
  expect(selectedBreaks(doc, { from: 0, to: 5 })).toEqual([]);
  expect(selectedBreaks(doc, { from: 5, to: 6 })).toEqual([5]);
  expect(selectedBreaks(doc, { from: 6, to: 7 })).toEqual([6]);
  expect(selectedBreaks(doc, { from: 0, to: doc.length })).toEqual([5, 6, 8]);
});

it('preserves selected spaces and skips cursors even when the main range is empty', () => {
  const state = EditorState.create({
    doc: 'A  B\nC',
    extensions: [drawnSelection, EditorState.allowMultipleSelections.of(true)],
    selection: EditorSelection.create([EditorSelection.cursor(0), EditorSelection.range(3, 1)]),
  });
  expect(showsDrawnRange(state)).toBe(true);
  expect(visibleSelection({ state, visibleRanges: [{ from: 0, to: 6 }] })).toEqual([
    { from: 1, to: 3 },
  ]);
});

it('keeps a long paragraph free of break markers across visual wraps', () => {
  const { doc } = EditorState.create({ doc: '长段落'.repeat(1000) + '\n下一行' });
  expect(selectedBreaks(doc, { from: 12, to: 3000 })).toEqual([]);
  expect(selectedBreaks(doc, { from: 12, to: 3001 })).toEqual([3000]);
});
