import { describe, expect, it } from 'vitest';
import { EditorState, Transaction } from '@codemirror/state';
import { history, undo } from '@codemirror/commands';
import { DocumentStates } from './document-states';

const state = (doc: string) => EditorState.create({ doc, extensions: [history()] });
describe('document history and viewport cache', () => {
  it('keeps the active selection and history when a draft acquires its saved ID', () => {
    const cache = new DocumentStates();
    const draft = 'local:draft:request-a';
    const empty = state('');
    cache.activate(draft, 'draft', '', false, empty, 0, 0);
    const typed = empty.update({
      changes: { from: 0, insert: 'A中文Z' },
      selection: { anchor: 3, head: 1 },
    }).state;
    expect(
      cache.activate('local:a', '1', 'A中文Z', true, typed, 120, 4, undefined, draft),
    ).toBeUndefined();
    cache.activate('local:b', '1', 'A中文Z', true, typed, 120, 4);
    const restored = cache.activate('local:a', '1', 'A中文Z', true, state('A中文Z'), 0, 0);
    expect(restored?.state).toBe(typed);
    expect(restored?.top).toBe(120);
    expect(restored?.left).toBe(4);
    expect(typed.selection.main.anchor).toBe(3);
    expect(typed.selection.main.head).toBe(1);
    let undone = typed;
    expect(undo({ state: typed, dispatch: (tr) => (undone = tr.state) })).toBe(true);
    expect(undone.doc.toString()).toBe('');
  });

  it('does not adopt another draft with identical text or a draft from another profile', () => {
    const cache = new DocumentStates();
    const text = state('same');
    cache.activate('local:draft:b', 'draft', 'same', false, text, 0, 0);
    expect(
      cache.activate('local:a', '1', 'same', true, text, 0, 0, undefined, 'local:draft:a'),
    ).toBeNull();
    cache.activate('local:draft:b', 'draft', 'same', false, text, 0, 0);
    expect(
      cache.activate('account:b', '1', 'same', true, text, 0, 0, undefined, 'account:draft:b'),
    ).toBeNull();
  });

  it('restores only matching document content and generation, keeping histories separate', () => {
    const cache = new DocumentStates();
    let a = state('a');
    const b = state('b');
    cache.activate('p:a', '1', 'a', true, a, 0, 0);
    a = a.update({
      changes: { from: 1, insert: ' marker' },
      annotations: Transaction.userEvent.of('input.type'),
    }).state;
    cache.activate('p:a', '2', 'a marker', true, a, 0, 0);
    expect(cache.activate('p:b', '1', 'b', true, a, 700, 3)).toBeNull();
    const restored = cache.activate('p:a', '2', 'a marker', true, b, 0, 0)!;
    expect(restored.top).toBe(700);
    expect(restored.left).toBe(3);
    a = restored.state;
    expect(
      undo({
        state: b,
        dispatch: () => {
          throw Error('B must not have A history');
        },
      }),
    ).toBe(false);
    expect(
      undo({
        state: a,
        dispatch: (tr) => {
          a = tr.state;
        },
      }),
    ).toBe(true);
    expect(a.doc.toString()).toBe('a');
  });
  it('invalidates old history after a remote generation or content change', () => {
    const cache = new DocumentStates();
    const a = state('old'),
      b = state('b');
    cache.activate('p:a', '1', 'old', true, a, 0, 0);
    cache.activate('p:b', '1', 'b', true, a, 22, 0);
    expect(cache.activate('p:a', '2', 'remote', true, b, 0, 0)).toBeNull();
  });
  it('bounds inactive state count and never restores a deleted or large document', () => {
    const cache = new DocumentStates();
    let previous = state('a');
    cache.activate('p:a', '1', 'a', true, previous, 0, 0);
    for (const id of ['b', 'c', 'd']) {
      cache.activate(`p:${id}`, '1', id, true, previous, 0, 0);
      previous = state(id);
    }
    expect(cache.activate('p:a', '1', 'a', true, previous, 0, 0)).toBeNull();
    const big = state('x'.repeat(140000));
    cache.activate('p:big', '1', big.doc.toString(), true, state('a'), 0, 0);
    cache.activate('p:b', '1', 'b', true, big, 0, 0);
    expect(cache.activate('p:big', '1', big.doc.toString(), true, state('b'), 0, 0)).toBeNull();
    cache.activate('p:b', '1', 'b', true, big, 0, 0);
    expect(cache.activate('p:big', '1', big.doc.toString(), false, state('b'), 0, 0)).toBeNull();
  });
});
