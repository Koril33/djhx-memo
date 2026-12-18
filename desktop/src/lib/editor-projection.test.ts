import { afterEach, describe, expect, it, vi } from 'vitest';
import { EditorState, Transaction } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import { history, undo } from '@codemirror/commands';
import { DocumentStates } from './document-states';

afterEach(() => vi.restoreAllMocks());

describe('shared editor snapshot reads', () => {
  it('flattens a large immutable document once, invalidating on same-length edits and undo', () => {
    const cache = new DocumentStates();
    const chars = '中文🪴'.repeat(1024);
    let state = EditorState.create({ doc: 'x\n'.repeat(500000) + chars, extensions: [history()] });
    const flatten = vi.spyOn(state.doc, 'toString');
    const before = cache.read(state.doc);
    state = state.update({ selection: { anchor: 11, head: 3 } }).state;
    expect(cache.read(state.doc)).toBe(before);
    expect(flatten).toHaveBeenCalledTimes(1);
    state = state.update({ changes: { from: 0, to: 1, insert: 'y' } }).state;
    expect(cache.read(state.doc)[0]).toBe('y');
    expect(undo({ state, dispatch: (change) => (state = change.state) })).toBe(true);
    expect(cache.read(state.doc)).toBe(before);
    expect(state.selection.main.anchor).toBe(11);
    expect(state.selection.main.head).toBe(3);
    state = state.update({
      changes: { from: 0, to: 1, insert: 'z' },
      annotations: Transaction.remote.of(true),
    }).state;
    expect(cache.read(state.doc)[0]).toBe('z');
  });

  it('reads layout only when leaving a cacheable document, not during typing or first save', () => {
    const cache = new DocumentStates();
    const anchor = EditorView.scrollIntoView(3) as ReturnType<EditorView['scrollSnapshot']>;
    const readLayout = vi.fn(() => ({ scrollTop: 275, scrollLeft: 15 }) as HTMLElement);
    const view = {
      state: EditorState.create({ doc: 'a\r\nb' }),
      get scrollDOM() {
        return readLayout();
      },
      scrollSnapshot: vi.fn(() => anchor),
    };
    cache.activateView('d1', 'draft', 'a\nb', false, view);
    expect(cache.activateView('a', '1', 'a\nb', true, view, 'd1')).toBeUndefined();
    view.state = view.state.update({ changes: { from: 0, insert: '中' } }).state;
    cache.activateView('a', '1', '中a\nb', true, view);
    cache.activateView('a', '2', '中a\nb', true, view);
    expect(readLayout).not.toHaveBeenCalled();
    expect(view.scrollSnapshot).not.toHaveBeenCalled();
    expect(cache.activateView('b', '3', '中a\nb', false, view)).toBeNull();
    expect(view.scrollSnapshot).toHaveBeenCalledTimes(1);
    const restored = cache.activateView('a', '2', '中a\nb', true, view);
    expect(restored?.top).toBe(275);
    expect(restored?.left).toBe(15);
    expect(restored?.scroll).toBe(anchor);
    expect(view.scrollSnapshot).toHaveBeenCalledTimes(1);
  });
});
