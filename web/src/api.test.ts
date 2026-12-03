import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { forgetSession, getImage, getNote, login, saveNote, subscribe } from './api';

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
