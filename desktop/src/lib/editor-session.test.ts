import { afterEach, describe, expect, it, vi } from 'vitest';
import { EditorState, Transaction } from '@codemirror/state';
import { history, isolateHistory, redo, undo } from '@codemirror/commands';
import { DocumentStates } from './document-states';
import { EditorSession } from './editor-session';
import { InvokeError } from './bridge';
import type { CoreCall, Note, Request } from './types';

const note = (content = 'old', generation = '1'): Note => ({
  id: 'note-a',
  content,
  generation,
  title: content,
  deleted: false,
  created_at: '',
  updated_at: '',
  conflict: null,
  save_state: 'saved',
  sync_state: 'local',
});
function setup(handler: (req: Request) => Promise<Note>) {
  const invoke = vi.fn(handler);
  return {
    invoke,
    editor: new EditorSession(
      invoke as CoreCall,
      () => {},
      () => {},
    ),
  };
}
afterEach(() => vi.useRealTimers());

describe('edit commit buffer', () => {
  it.each([
    ['local', ''],
    ['account-a', '  \n'],
  ])('keeps one undo step when images first save a draft in %s', async (profile, source) => {
    const { editor, invoke } = setup(async (req) =>
      note(String(req.content), String(Number(req.expected_generation) + 1)),
    );
    editor.profileId = profile;
    await editor.open(null);
    const draft = editor.documentId;
    const cache = new DocumentStates();
    let state = EditorState.create({
      doc: source,
      selection: { anchor: source.length },
      extensions: [history()],
    });
    cache.activate(draft, 'draft', source, false, state, 0, 0);
    if (source) editor.edit(source);
    const image = '![](djhx:attachment/sha256/' + 'a'.repeat(64) + '?h=2&w=3)';
    const batch = (source ? '\n' : '') + image + '\n\n' + image;
    await editor.finishLifecycle(async () => {
      editor.acceptSavedAttachment(note(source + batch));
      state = state.update({
        changes: { from: source.length, insert: batch },
        selection: { anchor: source.length + batch.length },
        annotations: [Transaction.remote.of(true), isolateHistory.of('full')],
      }).state;
    });
    expect(invoke).not.toHaveBeenCalled();
    expect(editor.documentId).toBe(`${profile}:note-a`);
    const activate = () =>
      cache.activate(
        editor.documentId,
        editor.note!.generation,
        editor.content,
        true,
        state,
        0,
        0,
        undefined,
        editor.draftDocumentId,
      );
    expect(activate()).toBeUndefined();
    expect(state.selection.main.head).toBe(editor.content.length);
    const dispatch = (tr: Transaction) => {
      state = tr.state;
      editor.edit(state.doc.toString());
    };
    expect(undo({ state, dispatch })).toBe(true);
    await editor.flush();
    expect(editor.committed).toBe(source);
    expect(activate()).toBeUndefined();
    expect(redo({ state, dispatch })).toBe(true);
    await editor.flush();
    expect(editor.committed).toBe(source + batch);
    expect(activate()).toBeUndefined();
    expect(invoke.mock.calls.map(([req]) => [req.action, req.id, req.expected_generation])).toEqual(
      [
        ['save', 'note-a', '1'],
        ['save', 'note-a', '2'],
      ],
    );
    await editor.open(null);
    expect(editor.documentId).not.toBe(draft);
    expect(cache.activate(editor.documentId, 'draft', '', false, state, 0, 0)).toBeNull();
    editor.dispose();
  });

  it('gives a rescue copy its own identity after an image created the original note', async () => {
    const { editor, invoke } = setup(async (req) => {
      if (req.action === 'save') throw new Error('write failed');
      return { ...note(String(req.content)), id: 'copy' };
    });
    await editor.open(null);
    const draft = editor.documentId;
    editor.acceptSavedAttachment(note('![](djhx:attachment/sha256/' + 'a'.repeat(64) + ')'));
    const rescued = editor.content + '\n\nNew text';
    editor.edit(rescued);
    await expect(editor.flush()).rejects.toThrow('write failed');
    await editor.saveAsCopy();
    expect(editor.documentId).toBe('local:copy');
    expect(editor.draftDocumentId).not.toBe(draft);
    expect(invoke.mock.calls[1][0]).toMatchObject({ action: 'create', content: rescued });
    editor.dispose();
  });

  it.each(['local', 'account-a'])(
    'keeps only the creating draft identity across a delayed save in %s',
    async (profile) => {
      let acknowledge!: (result: Note) => void;
      const firstSave = new Promise<Note>((resolve) => (acknowledge = resolve));
      const { editor, invoke } = setup(async (req) =>
        req.action === 'create' ? firstSave : note(String(req.content), '2'),
      );
      editor.profileId = profile;
      await editor.open(null);
      const draft = editor.documentId;
      editor.edit('first');
      const saving = editor.flush();
      editor.edit('first中文');
      acknowledge(note('first'));
      await saving;
      expect(editor.draftDocumentId).toBe(draft);
      expect(editor.documentId).toBe(`${profile}:note-a`);
      expect(editor.content).toBe('first中文');
      expect(invoke.mock.calls[1][0]).toMatchObject({ action: 'save', content: 'first中文' });
      await editor.open(null);
      expect(editor.documentId).not.toBe(draft);
      const nextDraft = editor.documentId;
      await editor.open(note('first中文'));
      expect(editor.draftDocumentId).not.toBe(nextDraft);
      editor.dispose();
    },
  );

  it('serializes preview task writes before a navigation or a lifecycle flush completes', async () => {
    const { editor, invoke } = setup(async (request) => note(request.content as string, '2'));
    await editor.open(note());
    editor.edit('- [ ] task');
    let release!: () => void;
    const delayed = new Promise<void>((resolve) => {
      release = resolve;
    });
    const writes: string[] = [];
    const first = editor.runPreviewTask(async (flushEdits) => {
      await flushEdits();
      writes.push('first');
      await delayed;
    });
    const second = editor.runPreviewTask(async () => {
      writes.push('second');
      throw new Error('stale task');
    });
    const rejecting = expect(second).rejects.toThrow('stale task');
    const finishing = editor.finishLifecycle(async () => {
      writes.push('finish');
    });
    await vi.waitFor(() => expect(writes).toEqual(['first']));
    expect(invoke).toHaveBeenCalledOnce();
    expect(editor.committed).toBe('- [ ] task');
    release();
    await first;
    await rejecting;
    await finishing;
    expect(writes).toEqual(['first', 'second', 'finish']);
    editor.dispose();
  });
  it('exports the unsaved snapshot after storage failure without adopting later input', async () => {
    const { editor } = setup(async () => {
      throw new Error('fixture storage failure');
    });
    await editor.open(note());
    const text = '# 导出😀\n\n```rust\nfn main() {}\n```\n- [ ] task\n';
    editor.edit(text);
    await expect(editor.flush()).rejects.toThrow('fixture storage failure');
    const snapshot = editor.exportSnapshot();
    editor.edit('later text');
    expect(snapshot).toBe(text);
    editor.setComposing(true);
    expect(() => editor.exportSnapshot()).toThrow(InvokeError);
    editor.setComposing(false);
    expect(editor.exportSnapshot()).toBe('later text');
    editor.dispose();
  });
  it('refuses ordinary export of a pending permanent deletion', async () => {
    const { editor } = setup(async () => note());
    await editor.open({ ...note('old'), purge_state: 'pending' });
    expect(() => editor.exportSnapshot()).toThrow(InvokeError);
    editor.dispose();
  });
  it('keeps an input barrier through a delayed native close acknowledgement', async () => {
    const { editor } = setup(async (req) => note(req.content as string, '2'));
    await editor.open(note());
    editor.edit('final text');
    let release: () => void = () => {};
    const finish = vi.fn(
      () =>
        new Promise<void>((resolve) => {
          release = resolve;
        }),
    );
    const closing = editor.finishLifecycle(finish);
    await vi.waitFor(() => expect(finish).toHaveBeenCalledOnce());
    expect(editor.inputLocked).toBe(true);
    editor.edit('input after the final flush');
    expect(editor.content).toBe('final text');
    expect(editor.unsaved).toBe(false);
    release();
    await closing;
    expect(editor.inputLocked).toBe(false);
    editor.dispose();
  });
  it('drains newer text after retrying a create whose original response was lost', async () => {
    const { editor, invoke } = setup(async (req) => {
      if (invoke.mock.calls.length === 1) throw new Error('response lost after commit');
      if (req.action === 'create') return note('A', '1');
      return note(req.content as string, '2');
    });
    const draft = editor.documentId;
    editor.edit('A');
    await expect(editor.flush()).rejects.toThrow('response lost');
    expect(editor.documentId).toBe(draft);
    editor.edit('AB');
    await editor.flush();
    expect(editor.draftDocumentId).toBe(draft);
    expect(invoke.mock.calls[1][0].request_id).toBe(invoke.mock.calls[0][0].request_id);
    expect(invoke.mock.calls[2][0]).toMatchObject({
      action: 'save',
      content: 'AB',
      expected_generation: '1',
    });
    expect(editor.committed).toBe('AB');
    expect(editor.unsaved).toBe(false);
    editor.dispose();
  });
  it('keeps the original generation during IME composition and retains text on concurrent change', async () => {
    const { editor, invoke } = setup(async () => {
      throw new InvokeError({
        code: 'LOCAL_GENERATION_CONFLICT',
        message: 'changed',
        retryable: false,
      });
    });
    await editor.open(note('old', '1'));
    editor.setComposing(true);
    editor.acceptRemote(note('remote body', '9'));
    expect(editor.note?.generation).toBe('1');
    expect(editor.committed).toBe('old');
    editor.edit('old 中文组合完成');
    const flushing = editor.flush();
    await Promise.resolve();
    expect(invoke).not.toHaveBeenCalled();
    editor.setComposing(false);
    await expect(flushing).rejects.toThrow('changed');
    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({ expected_generation: '1', content: 'old 中文组合完成' }),
    );
    expect(editor.content).toBe('old 中文组合完成');
    expect(editor.generationConflict).toBe(true);
    editor.dispose();
  });
  it('commits at 300ms and cannot be replaced by a refresh before commit', async () => {
    vi.useFakeTimers();
    const { editor, invoke } = setup(async (req) => note(req.content as string, '2'));
    await editor.open(note());
    editor.edit('中文新输入');
    editor.acceptRemote(note('remote', '8'));
    expect(editor.content).toBe('中文新输入');
    await vi.advanceTimersByTimeAsync(299);
    expect(invoke).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(editor.status).toBe('已保存到本机');
    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({
        content: '中文新输入',
        expected_generation: '1',
        profile_id: 'local',
      }),
    );
    editor.dispose();
  });
  it('commits continuous input within one second', async () => {
    vi.useFakeTimers();
    const { editor, invoke } = setup(async (req) =>
      note(req.content as string, String(invoke.mock.calls.length + 1)),
    );
    await editor.open(note());
    for (let i = 0; i < 5; i++) {
      editor.edit(`typing ${i}`);
      await vi.advanceTimersByTimeAsync(200);
    }
    expect(invoke).toHaveBeenCalledTimes(1);
    expect(editor.committed).toBe('typing 4');
    editor.dispose();
  });
  it('serializes edits typed during a commit with the returned generation', async () => {
    let release: (value: Note) => void = () => {};
    const { editor, invoke } = setup(async (req) =>
      invoke.mock.calls.length === 1
        ? new Promise<Note>((resolve) => {
            release = resolve;
          })
        : note(req.content as string, '3'),
    );
    await editor.open(note());
    editor.edit('first');
    const flushing = editor.flush();
    editor.edit('second');
    release(note('first', '2'));
    await flushing;
    expect(invoke.mock.calls[1][0]).toMatchObject({ expected_generation: '2', content: 'second' });
    expect(editor.content).toBe('second');
    expect(editor.unsaved).toBe(false);
    editor.dispose();
  });
  it.each(['create', 'save'])(
    'waits for IME confirmation when composition starts during %s',
    async (action) => {
      vi.useFakeTimers();
      let release!: (value: Note) => void;
      const first = new Promise<Note>((resolve) => {
        release = resolve;
      });
      const { editor, invoke } = setup(async (req) =>
        invoke.mock.calls.length === 1 ? first : note(String(req.content), '3'),
      );
      if (action === 'save') await editor.open(note());
      editor.edit('first');
      const saving = editor.flush();
      expect(invoke.mock.calls[0][0].action).toBe(action);
      editor.setComposing(true);
      editor.edit('firstzhong');
      release(note('first', '2'));
      await vi.advanceTimersByTimeAsync(1001);
      expect(invoke).toHaveBeenCalledTimes(1);
      expect(editor.committed).toBe('first');
      editor.edit('first中');
      editor.setComposing(false);
      await saving;
      expect(invoke).toHaveBeenCalledTimes(2);
      expect(invoke.mock.calls[1][0]).toMatchObject({
        action: 'save',
        expected_generation: '2',
        content: 'first中',
      });
      expect(editor.unsaved).toBe(false);
      editor.dispose();
    },
  );
  it('keeps navigation pending when an in-flight save settles before the first IME edit', async () => {
    vi.useFakeTimers();
    let release!: (value: Note) => void;
    const { editor, invoke } = setup(
      () =>
        new Promise<Note>((resolve) => {
          release = resolve;
        }),
    );
    await editor.open(note());
    editor.edit('first');
    const switching = editor.open({ ...note('second'), id: 'note-b' });
    editor.setComposing(true);
    release(note('first', '2'));
    await vi.advanceTimersByTimeAsync(0);
    expect(editor.note?.id).toBe('note-a');
    editor.setComposing(false);
    await switching;
    expect(editor.note?.id).toBe('note-b');
    expect(invoke).toHaveBeenCalledTimes(1);
    editor.dispose();
  });
  it('retains memory text on storage failure and blocks note switching', async () => {
    const { editor } = setup(async () => {
      throw new Error('DISK_FULL');
    });
    await editor.open(note());
    editor.edit('must survive');
    await expect(editor.open({ ...note('next'), id: 'next' })).rejects.toThrow('DISK_FULL');
    expect(editor.content).toBe('must survive');
    expect(editor.note?.id).toBe('note-a');
    expect(editor.status).toBe('保存失败');
    editor.dispose();
  });
  it('updates sync status for the exact commit without replacing the composition buffer', async () => {
    const { editor, invoke } = setup(async () => note('unexpected'));
    const saved = { ...note('body', '4'), sync_state: 'pending' };
    await editor.open(saved);
    editor.setComposing(true);
    editor.edit('body 输入');
    const revision = editor.inputRevision;
    for (const update of [
      { ...saved, id: 'another' },
      { ...saved, generation: '3' },
      { ...saved, content: 'not the same document' },
      { ...saved, deleted: true },
    ])
      editor.acceptRemote({ ...update, sync_state: 'synced' });
    expect(editor.note).toBe(saved);
    editor.acceptRemote({ ...saved, sync_state: 'synced' });
    expect(editor.note).toEqual({ ...saved, sync_state: 'synced' });
    expect(editor.content).toBe('body 输入');
    expect(editor.committed).toBe('body');
    expect(editor.inputRevision).toBe(revision);
    expect(editor.composing).toBe(true);
    expect(editor.unsaved).toBe(true);
    expect(invoke).not.toHaveBeenCalled();
    editor.dispose();
  });

  it('can publish the saved generation when only its acknowledgement advances', async () => {
    const { editor } = setup(async () => ({ ...note('current', '5'), sync_state: 'pending' }));
    await editor.open(note('old', '4'));
    editor.edit('current');
    await editor.flush();
    expect(editor.note?.sync_state).toBe('pending');
    editor.acceptRemote({ ...note('current', '5'), sync_state: 'synced' });
    expect(editor.note?.sync_state).toBe('synced');
    expect(editor.note?.generation).toBe('5');
    expect(editor.unsaved).toBe(false);
    editor.dispose();
  });

  it('ignores a late list response from before the latest committed generation', async () => {
    const { editor } = setup(async (req) => note(req.content as string, '5'));
    await editor.open(note());
    editor.edit('new commit');
    await editor.flush();
    editor.acceptRemote(note('stale response', '3'));
    expect(editor.content).toBe('new commit');
    expect(editor.note?.generation).toBe('5');
    editor.dispose();
  });
  it('does not overwrite a changed generation and supports explicit rescue as a new note', async () => {
    const { editor, invoke } = setup(async (req) => {
      if (req.action === 'save')
        throw new InvokeError({
          code: 'LOCAL_GENERATION_CONFLICT',
          message: 'changed',
          retryable: false,
        });
      return { ...note(req.content as string), id: 'rescue' };
    });
    await editor.open(note());
    editor.edit('buffer');
    await expect(editor.flush()).rejects.toThrow('changed');
    editor.acceptRemote(note('authoritative', '20'));
    expect(editor.content).toBe('buffer');
    await editor.saveAsCopy();
    expect(editor.note?.id).toBe('rescue');
    expect(invoke.mock.calls[1][0].action).toBe('create');
    editor.dispose();
  });
  it('does not create a whitespace draft, but preserves an existing empty note', async () => {
    const { editor, invoke } = setup(async (req) => note(req.content as string, '2'));
    editor.edit('  \n');
    await editor.flush();
    expect(invoke).not.toHaveBeenCalled();
    await editor.open(note());
    editor.edit('');
    await editor.flush();
    expect(invoke.mock.calls[0][0]).toMatchObject({ action: 'save', content: '' });
    editor.dispose();
  });
});

describe('close document session', () => {
  it('closes a saved note without another save and clears the session', async () => {
    const { editor, invoke } = setup(async (req) => note(req.content as string, '2'));
    await editor.open(note());
    expect(editor.note?.id).toBe('note-a');
    await editor.closeDocument();
    expect(invoke).not.toHaveBeenCalled();
    expect(editor.note).toBeNull();
    expect(editor.content).toBe('');
    editor.dispose();
  });
  it('commits unsaved content before clearing the session on close', async () => {
    const { editor, invoke } = setup(async (req) => note(req.content as string, '2'));
    await editor.open(note('old'));
    editor.edit('final');
    await editor.closeDocument();
    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({ action: 'save', content: 'final' }),
    );
    expect(editor.note).toBeNull();
    editor.dispose();
  });
  it('closes a whitespace-only draft without creating a note', async () => {
    const { editor, invoke } = setup(async (req) => note(req.content as string, '1'));
    editor.edit('   \n');
    await editor.closeDocument();
    expect(invoke).not.toHaveBeenCalled();
    expect(editor.note).toBeNull();
    editor.dispose();
  });
  it('closes an existing empty note without saving or deleting it', async () => {
    const { editor, invoke } = setup(async (req) => note(req.content as string, '2'));
    await editor.open(note(''));
    await editor.closeDocument();
    expect(invoke).not.toHaveBeenCalled();
    expect(editor.note).toBeNull();
    editor.dispose();
  });
  it('keeps the buffer, note and error when the close commit fails', async () => {
    const { editor } = setup(async () => {
      throw new Error('DISK_FULL');
    });
    await editor.open(note('old'));
    editor.edit('must survive');
    await expect(editor.closeDocument()).rejects.toThrow('DISK_FULL');
    expect(editor.note?.id).toBe('note-a');
    expect(editor.content).toBe('must survive');
    expect(editor.status).toBe('保存失败');
    editor.dispose();
  });
  it('freezes input through the close and restores it afterwards', async () => {
    const { editor } = setup(async (req) => note(req.content as string, '2'));
    await editor.open(note('old'));
    editor.edit('final');
    const closing = editor.closeDocument();
    expect(editor.inputLocked).toBe(true);
    editor.edit('input after close started');
    expect(editor.content).toBe('final');
    await closing;
    expect(editor.inputLocked).toBe(false);
    editor.dispose();
  });
});

describe('remote permanent deletion', () => {
  it('retains uncommitted text, stops old writes and requires explicit rescue with a new ID', async () => {
    const { editor, invoke } = setup(async (req) => ({
      ...note(req.content as string, '1'),
      id: 'new-note',
    }));
    await editor.open(note('saved', '1'));
    editor.edit('unsaved rescue text');
    editor.acceptRemote({ ...note('', '2'), deleted: true, purge_state: 'purged' });
    expect(editor.content).toBe('unsaved rescue text');
    expect(editor.generationConflict).toBe(true);
    await expect(editor.flush()).rejects.toBeInstanceOf(InvokeError);
    expect(invoke).not.toHaveBeenCalled();
    await editor.saveAsCopy();
    expect(invoke).toHaveBeenCalledWith(
      expect.objectContaining({ action: 'create', content: 'unsaved rescue text' }),
    );
    expect(editor.note?.id).toBe('new-note');
    editor.dispose();
  });
});
