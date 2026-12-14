import { describe, it, expect } from 'vitest';
import { EditorState } from '@codemirror/state';
import { SearchQuery } from '@codemirror/search';
import { history, undo } from '@codemirror/commands';
import { incrementalHit, replacement } from './find-panel';

describe('incremental search', () => {
  it('keeps the current hit while refining and wraps once when necessary', () => {
    const state = EditorState.create({ doc: 'Mint and mint', selection: { anchor: 9, head: 10 } });
    const hit = (search: string) => incrementalHit(state, new SearchQuery({ search }));
    expect(hit('mi')).toMatchObject({ from: 9, to: 11 });
    expect(hit('mint')).toMatchObject({ from: 9, to: 13 });
    expect(hit('mint and')).toMatchObject({ from: 0, to: 8 });
    expect(hit('rose')).toBeUndefined();
    expect(hit('')).toBeUndefined();
  });
});

describe('in-note replacement', () => {
  it('only changes exact selected hits and treats replacement as literal', () => {
    const state = EditorState.create({ doc: '中文Foo foo!', selection: { anchor: 2, head: 5 } });
    const q = new SearchQuery({ search: 'foo', literal: true });
    expect(replacement(state, q, '$1', false)).toEqual({ from: 2, to: 5, insert: '$1' });
    expect(
      replacement(state, new SearchQuery({ search: 'foo', caseSensitive: true }), '', false),
    ).toBeNull();
    expect(replacement(state, new SearchQuery({ regexp: true, search: '[' }), '', true)).toBeNull();
  });
  it('expands numbered groups and undoes a full replacement in one step', () => {
    let state = EditorState.create({ doc: 'A1 a2 aa3', extensions: history() });
    const q = new SearchQuery({ search: 'a(\\d)', regexp: true, wholeWord: true });
    const changes = replacement(state, q, '$1!', true);
    if (!changes || changes === 'limit') throw Error('missing edit');
    state = state.update({ changes }).state;
    expect(state.doc.toString()).toBe('1! 2! aa3');
    expect(
      undo({
        state,
        dispatch: (tr) => {
          state = tr.state;
        },
      }),
    ).toBe(true);
    expect(state.doc.toString()).toBe('A1 a2 aa3');
  });
  it('allows deletion but blocks expanding past the byte budget and read-only edits', () => {
    const q = new SearchQuery({ search: 'xx' });
    const state = EditorState.create({ doc: 'xxx' });
    expect(replacement(state, q, '', true)).toEqual({ from: 0, to: 2, insert: '' });
    expect(replacement(state, q, '文'.repeat(350000), true)).toBe('limit');
    expect(
      replacement(
        EditorState.create({ doc: 'xx', extensions: EditorState.readOnly.of(true) }),
        q,
        '',
        true,
      ),
    ).toBeNull();
  });
});
