import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  forgetSession, getImage, getNote, login, manageShare, newerRevision, purgeNote, saveNote, setDeleted, subscribe,
} from './api';

const epoch = '013f06b2-cf79-4160-a6e0-aa3c670a9b9a';
const noteId = '093e9da2-98cf-4327-b86b-930af4be1caa';
const mockFetch = vi.fn<typeof fetch>();

beforeEach(() => {
  mockFetch.mockReset();
  vi.stubGlobal('fetch', mockFetch);
});
afterEach(() => {
  forgetSession();
  vi.unstubAllGlobals();
});

function connect(sessionTag = 'unit-test-binding') {
  mockFetch.mockResolvedValueOnce(
    Response.json({ protocol_version: 2, epoch, session_tag: sessionTag }),
  );
  return login({
    username: 'fixture',
    password: 'synthetic-passphrase',
    device_id: noteId,
    device_name: 'Unit test',
  });
}

describe('browser API adapter', () => {
  it('requires the exact next revision and never treats a normal edit as a deletion', async () => {
    await connect();
    const op = { id: noteId, epoch, opId: crypto.randomUUID(), baseRev: '3', content: 'fixture' };
    const receipt = { op_id: op.opId, note_id: noteId, seq: '9' };
    const invalid = { code: 'INVALID_WRITE_RESPONSE', retryable: true };
    const reply = (status: string, rev: string) =>
      mockFetch.mockResolvedValueOnce(Response.json({ epoch, results: [{ ...receipt, status, rev }] }));
    for (const rev of ['2', '3', '5']) {
      reply('accepted', rev);
      await expect(saveNote(op)).rejects.toMatchObject(invalid);
    }
    reply('already_deleted', '4');
    await expect(saveNote(op)).rejects.toMatchObject(invalid);
    for (const rev of ['2', '3']) {
      reply('already_deleted', rev);
      await expect(saveNote({ ...op, deleted: true })).rejects.toMatchObject(invalid);
    }
    reply('already_deleted', '5');
    await expect(saveNote({ ...op, deleted: true })).resolves.toMatchObject({ rev: '5' });
    reply('accepted', '9007199254740993');
    await expect(saveNote({ ...op, baseRev: '9007199254740992' })).resolves.toMatchObject({
      rev: '9007199254740993',
    });
  });

  it('checks the copy sequence on a conflict and the original sequence on acceptance', async () => {
    await connect();
    const op = { id: noteId, epoch, opId: crypto.randomUUID(), baseRev: '1', content: 'fixture' };
    const original = { op_id: op.opId, note_id: noteId, rev: '2' };
    const conflict = {
      ...original, status: 'conflict', conflict_note_id: crypto.randomUUID(),
      conflict_rev: '1', conflict_seq: '9',
    };
    for (const result of [
      { ...original, status: 'accepted' }, { ...original, status: 'already_deleted' },
      { ...conflict, note_id: crypto.randomUUID() }, { ...conflict, rev: '1' },
      { ...conflict, conflict_note_id: undefined }, { ...conflict, conflict_note_id: noteId },
      { ...conflict, conflict_note_id: 'invalid' }, { ...conflict, conflict_rev: '2' },
      { ...conflict, conflict_seq: undefined, seq: '9' }, { ...conflict, conflict_seq: '0' },
    ]) {
      mockFetch.mockResolvedValueOnce(Response.json({ epoch, results: [result] }));
      await expect(saveNote(op)).rejects.toMatchObject({
        code: 'INVALID_WRITE_RESPONSE', retryable: true,
      });
    }
    mockFetch.mockResolvedValueOnce(Response.json({ epoch, results: [conflict] }));
    await expect(saveNote(op)).resolves.toEqual(conflict);
  });

  it('orders valid revisions without losing precision or accepting malformed counters', () => {
    expect(newerRevision('1', '0')).toBe(true);
    expect(newerRevision('9007199254740993', '9007199254740992')).toBe(true);
    for (const rev of ['1', '2', '03', '9223372036854775808', 3, undefined])
      expect(newerRevision(rev, '2')).toBe(false);
  });

  it('requires a matching rejection before discarding a strict deletion', async () => {
    await connect();
    const op = { id: noteId, epoch, opId: crypto.randomUUID(), baseRev: '1', deleted: true, content: '' };
    const error = { code: 'WEB_NOTE_CHANGED', retryable: false };
    const rejected = { op_id: op.opId, status: 'error', error };
    const invalid = { code: 'INVALID_WRITE_RESPONSE', retryable: true };
    for (const item of [
      { ...rejected, op_id: crypto.randomUUID() },
      { ...rejected, status: 'accepted', note_id: noteId, rev: '2', seq: '9' },
      { ...rejected, error: { code: error.code } },
      { op_id: op.opId, status: 'already_deleted', note_id: noteId, rev: '2', seq: '9' },
    ]) {
      mockFetch.mockResolvedValueOnce(Response.json({ epoch, results: [item] }));
      await expect(setDeleted(op)).rejects.toMatchObject(invalid);
    }
    mockFetch.mockResolvedValueOnce(Response.json({ error }, { status: 409 }));
    await expect(setDeleted(op)).rejects.toMatchObject(invalid);
    mockFetch.mockResolvedValueOnce(Response.json({ epoch, results: [rejected] }));
    await expect(setDeleted(op)).rejects.toMatchObject(error);
  });

  it('does not acknowledge malformed permanent deletion receipts', async () => {
    await connect();
    const op = { id: noteId, epoch, opId: crypto.randomUUID(), baseRev: '1' };
    const snapshot = {
      id: noteId, purged: true, deleted: true, content: '', conflict: null, rev: '2', seq: '9',
    };
    const invalid = { code: 'INVALID_WRITE_RESPONSE', retryable: true };
    for (const mismatch of [
      { purged: 'false' }, { deleted: false }, { content: 'unexpected' }, { conflict: {} },
      { rev: '0' }, { seq: '9223372036854775808' }, { id: crypto.randomUUID() },
    ]) {
      mockFetch.mockResolvedValueOnce(Response.json({ epoch, note: { ...snapshot, ...mismatch } }));
      await expect(purgeNote(op)).rejects.toMatchObject(invalid);
    }
    mockFetch.mockResolvedValueOnce(Response.json({ error: { code: 'PURGE_CONFLICT' } }, { status: 409 }));
    await expect(purgeNote(op)).rejects.toMatchObject(invalid);
    mockFetch.mockResolvedValueOnce(Response.json({ epoch, note: snapshot }));
    await expect(purgeNote(op)).resolves.toMatchObject(snapshot);
  });

  it('binds share receipts to the intended note, version and action', async () => {
    await connect();
    const before = { action: 'rotate', expected_note_rev: '1', expected_version: '8' } as const;
    const next = { note_id: noteId, note_rev: '1', version: '9', share: { url: 'https://share.test/' } };
    for (const mismatch of [
      { note_id: crypto.randomUUID() }, { version: '7' }, { version: '09' },
      { note_rev: 1 }, { share: null }, { share: {} },
    ]) {
      mockFetch.mockResolvedValueOnce(Response.json({ ...next, ...mismatch }));
      await expect(manageShare(noteId, epoch, before)).rejects.toMatchObject({
        code: 'INVALID_WRITE_RESPONSE', retryable: true,
      });
    }
    const terminal = { ...next, version: '9223372036854775807', share: null };
    mockFetch.mockResolvedValueOnce(Response.json(terminal));
    await expect(manageShare(noteId, epoch, {
      action: 'revoke', expected_version: terminal.version,
    })).resolves.toMatchObject(terminal);
  });

  it('preserves the original operation ID and frozen payload through a timeout', async () => {
    await connect();
    mockFetch.mockRejectedValueOnce(new TypeError('lost response'));
    const write = {
      id: noteId,
      baseRev: '2',
      epoch,
      content: '仍待确认',
      opId: crypto.randomUUID(),
    };
    await expect(saveNote(write)).rejects.toMatchObject({ code: 'NETWORK_ERROR', retryable: true });
    mockFetch.mockResolvedValueOnce(
      Response.json({
        epoch,
        results: [{ op_id: write.opId, status: 'accepted', note_id: noteId, rev: '3', seq: '9' }],
      }),
    );
    await expect(saveNote(write)).resolves.toMatchObject({ status: 'accepted', rev: '3', seq: '9' });
    const [attempt, retry] = mockFetch.mock.calls.slice(-2).map(([, init]) => init);
    expect(attempt?.body).toBe(retry?.body);
    expect(JSON.parse(String(retry?.body)).ops[0]).toMatchObject({
      content: write.content,
      op_id: write.opId,
    });
    expect(new Headers(retry?.headers).get('X-Memo-Web-Session')).toBe('unit-test-binding');
    expect(retry).toMatchObject({
      redirect: 'error',
      credentials: 'same-origin',
      cache: 'no-store',
    });
  });

  it('discards late reads after the current session changes', async () => {
    await connect();
    let finish!: (response: Response) => void;
    mockFetch.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          finish = resolve;
        }),
    );
    const pending = getNote(noteId);
    await connect('replacement-session');
    finish(Response.json({ id: noteId, content: 'late original account response' }));
    await expect(pending).rejects.toMatchObject({ code: 'WEB_SESSION_CHANGED' });
  });

  it('parses fragmented SSE commits using the bound session', async () => {
    await connect();
    const encoding = new TextEncoder();
    const response = new ReadableStream({
      start(controller) {
        controller.enqueue(encoding.encode(': heartbeat\n\nevent: sy'));
        controller.enqueue(encoding.encode(`nc\ndata: {"epoch":"${epoch}","head_seq":"42"}\n\n`));
        controller.close();
      },
    });
    mockFetch.mockResolvedValueOnce(
      new Response(response, { headers: { 'Content-Type': 'text/event-stream' } }),
    );
    const signal = vi.fn();
    await subscribe(signal, new AbortController().signal);
    expect(signal).toHaveBeenCalledExactlyOnceWith({ epoch, head_seq: '42' });
    expect(new Headers(mockFetch.mock.calls.at(-1)?.[1]?.headers).get('X-Memo-Protocol')).toBe('2');
  });

  it('rejects an attachment with a digest mismatch before producing a display blob', async () => {
    await connect();
    mockFetch.mockResolvedValueOnce(
      new Response(new Uint8Array([1, 2, 3]), {
        headers: {
          'Content-Length': '3',
          'Content-Type': 'image/png',
          'X-Memo-Epoch': epoch,
          'X-Attachment-Width': '1',
          'X-Attachment-Height': '1',
        },
      }),
    );
    await expect(getImage('a'.repeat(64), epoch)).rejects.toMatchObject({
      code: 'ATTACHMENT_DIGEST_MISMATCH',
    });
  });
});
