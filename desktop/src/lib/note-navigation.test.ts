import { describe, expect, it, vi } from 'vitest';
import { NoteNavigation, type NoteTarget } from './note-navigation';
import { EditorSession } from './editor-session';
import type { CoreCall, Note } from './types';

const note = (id: string): Note => ({
  id,
  content: id,
  title: id,
  generation: '1',
  deleted: false,
  created_at: '',
  updated_at: '',
  conflict: null,
  save_state: 'saved',
  sync_state: 'local',
});
const target = (id: string): NoteTarget => ({ profile: 'local', id, document: 0 });
function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((r) => {
    resolve = r;
  });
  return { promise, resolve };
}

describe('note navigation ownership', () => {
  it('only installs the latest target when an earlier native get finishes late', async () => {
    const first = deferred<Note>();
    const seen: string[] = [];
    const read = vi.fn(async (t: NoteTarget) => (t.id === 'b' ? first.promise : note(t.id)));
    const nav = new NoteNavigation({
      prepare: async () => {},
      read,
      current: () => true,
      commit: async (n, owns) => {
        if (owns()) seen.push(n.id);
      },
      busy: () => {},
      failed: () => {
        throw Error('unexpected failure');
      },
    });
    const done = nav.open(target('b'));
    await Promise.resolve();
    nav.open(target('c'));
    first.resolve(note('b'));
    await done;
    expect(seen).toEqual(['c']);
    expect(read.mock.calls.map(([t]) => t.id)).toEqual(['b', 'c']);
  });
  it('a global action invalidates an in-flight result without discarding later navigation', async () => {
    const first = deferred<Note>();
    const seen: string[] = [];
    const nav = new NoteNavigation({
      prepare: async () => {},
      read: async (t) => (t.id === 'b' ? first.promise : note(t.id)),
      current: () => true,
      commit: async (n, owns) => {
        if (owns()) seen.push(n.id);
      },
      busy: () => {},
      failed: () => {},
    });
    const done = nav.open(target('b'));
    await Promise.resolve();
    nav.cancel();
    nav.open(target('c'));
    first.resolve(note('b'));
    await done;
    expect(seen).toEqual(['c']);
  });
  it('does not read or install another note after a failed save', async () => {
    const read = vi.fn();
    const commit = vi.fn();
    const failed = vi.fn();
    const error = new Error('disk fixture');
    const nav = new NoteNavigation({
      prepare: async () => {
        throw error;
      },
      read,
      current: () => true,
      commit,
      busy: () => {},
      failed,
    });
    await nav.open(target('b'));
    expect(read).not.toHaveBeenCalled();
    expect(commit).not.toHaveBeenCalled();
    expect(failed).toHaveBeenCalledWith(error);
  });
  it('rechecks ownership after EditorSession.open waits for the actual pending save', async () => {
    const save = deferred<Note>();
    let owns = true;
    const editor = new EditorSession(
      (async () => save.promise) as CoreCall,
      () => {},
      () => {},
    );
    await editor.open(note('a'));
    editor.edit('pending');
    const opening = editor.open(note('b'), () => owns);
    owns = false;
    save.resolve({ ...note('a'), content: 'pending', generation: '2' });
    expect(await opening).toBe(false);
    expect(editor.note?.id).toBe('a');
    expect(editor.content).toBe('pending');
    editor.dispose();
  });
});
