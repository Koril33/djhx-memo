import { createHash, randomBytes, randomUUID } from 'node:crypto';
import { expect, test } from '@playwright/test';
import {
  account,
  authenticate,
  operation,
  readNote,
  send,
  sessionHeaders,
  status,
  testContextOptions,
  testOrigin,
  writeHeaders,
} from './support';

const strictDelete = '/web-api/notes/set-deleted';

test('isolates browser sessions, native credentials and account notes', async ({ context }) => {
  const request = context.request;
  status(await request.get('/web-api/session'), 401);
  const current = await authenticate(context);
  const bootstrap = await request.get('/web-api/session');
  status(bootstrap, 200);
  const publicSession = await bootstrap.json();
  expect(
    publicSession.user_id === current.user_id && publicSession.session_tag === current.session_tag,
  ).toBe(true);
  expect(Object.hasOwn(publicSession, 'token')).toBe(false);

  const authCookies = (await context.cookies()).filter((cookie) =>
    cookie.name === '__Host-djhx_memo_web' || cookie.name === 'djhx_memo_web_dev',
  );
  expect(authCookies.length).toBe(1);
  expect(authCookies[0].path).toBe(authCookies[0].secure ? '/' : '/web-api');
  const [cookie] = authCookies;
  expect(cookie.httpOnly).toBe(true);
  if (testOrigin().startsWith('https:')) {
    expect(cookie.sameSite).toBe('Strict');
    expect(cookie.secure).toBe(true);
  } else {
    expect(['Lax', 'Strict']).toContain(cookie.sameSite);
  }

  status(await request.get('/web-api/notes'), 401);
  status(await request.get('/v1/sync/status'), 401);
  status(
    await request.post('/web-api/logout', {
      headers: {
        ...sessionHeaders(current),
        Origin: 'https://different-origin.test',
      },
    }),
    403,
  );
  status(await request.get('/web-api/session'), 200);

  const noteID = randomUUID();
  const [created] = await send(request, current, [
    operation(noteID, '0', 'Synthetic account-isolation note'),
  ]);
  expect(created.status).toBe('accepted');
  const other = await authenticate(context, account(true));
  expect(other.user_id === current.user_id).toBe(false);
  status(await request.get('/web-api/notes', { headers: sessionHeaders(current) }), 401);
  status(
    await request.get(`/web-api/notes/${noteID}`, {
      headers: sessionHeaders(other),
    }),
    404,
  );
  status(await request.post('/web-api/logout', { headers: writeHeaders(other) }), 204);
  status(await request.get('/web-api/session'), 401);
});

test('invitation registration creates a browser session', async ({ context }) => {
  const invitation = process.env.DJHX_WEB_TEST_INVITE;
  test.skip(!invitation, 'The isolated harness did not supply a fresh synthetic invitation');
  const session = await authenticate(
    context,
    {
      username: `e2e_${randomBytes(6).toString('hex')}`,
      password: randomBytes(24).toString('hex'),
    },
    invitation,
  );
  status(
    await context.request.get('/web-api/notes', {
      headers: sessionHeaders(session),
    }),
    200,
  );
});

test('native and browser writes converge through the same authoritative account', async ({
  context,
}) => {
  const request = context.request;
  const web = await authenticate(context);
  const nativeResponse = await request.post('/v1/auth/login', {
    data: {
      ...account(),
      device_id: randomUUID(),
      device_name: 'Isolated native-protocol test',
    },
  });
  status(nativeResponse, 200);
  const native = (await nativeResponse.json()) as {
    token: string;
    epoch: string;
  };
  const headers = {
    Authorization: `Bearer ${native.token}`,
    'X-Memo-Protocol': '2',
  };
  const noteID = randomUUID();
  const first = '# Native synthetic note';
  const second = '# Browser synthetic update';
  const pushed = await request.post('/v1/sync/push', {
    headers,
    data: { epoch: native.epoch, ops: [operation(noteID, '0', first)] },
  });
  status(pushed, 200);
  const created = (await pushed.json()).results[0] as {
    rev: string;
    seq: string;
    status: string;
  };
  expect(created.status).toBe('accepted');
  expect((await readNote(request, web, noteID)).content).toBe(first);
  const [edited] = await send(request, web, [operation(noteID, created.rev, second)]);
  expect(edited.status).toBe('accepted');
  const pull = await request.get('/v1/sync/pull', {
    headers,
    params: { epoch: native.epoch, cursor: created.seq },
  });
  status(pull, 200);
  expect((await pull.json()).changes).toEqual(
    expect.arrayContaining([expect.objectContaining({ id: noteID, content: second })]),
  );
});

test('retains conflict copies, rejects stale restore and prevents revival after purge', async ({
  context,
}) => {
  const request = context.request;
  const session = await authenticate(context);
  const id = randomUUID();
  const wording = '# Authoritative version';
  const [created] = await send(request, session, [operation(id, '0', '# Original version')]);
  const [updated] = await send(request, session, [operation(id, created.rev!, wording)]);
  const stale = operation(id, created.rev!, '# Concurrent draft');
  const [conflict] = await send(request, session, [stale]);
  expect(conflict.status).toBe('conflict');
  expect(await send(request, session, [stale])).toEqual([conflict]);
  expect((await readNote(request, session, id)).content).toBe(wording);
  expect(await readNote(request, session, conflict.conflict_note_id!)).toMatchObject({
    content: stale.content,
    conflict: { source_note_id: id, reason: 'stale_edit' },
  });

  const [deleted] = await send(
    request,
    session,
    [operation(id, updated.rev!, wording, true)],
    strictDelete,
  );
  expect(deleted.status).toBe('accepted');
  expect((await readNote(request, session, id)).deleted).toBe(true);
  const [restored] = await send(
    request,
    session,
    [operation(id, deleted.rev!, wording)],
    strictDelete,
  );
  expect(restored.status).toBe('accepted');
  const [deletedAgain] = await send(
    request,
    session,
    [operation(id, restored.rev!, wording, true)],
    strictDelete,
  );
  expect(deletedAgain.status).toBe('accepted');
  const [staleUndo] = await send(
    request,
    session,
    [operation(id, deleted.rev!, wording)],
    strictDelete,
  );
  expect(staleUndo).toMatchObject({
    status: 'error',
    error: { code: 'WEB_NOTE_CHANGED' },
  });
  expect((await readNote(request, session, id)).deleted).toBe(true);

  status(
    await request.post('/web-api/v1/notes/purge', {
      headers: writeHeaders(session),
      data: {
        epoch: session.epoch,
        op_id: randomUUID(),
        note_id: id,
        base_rev: deletedAgain.rev,
      },
    }),
    200,
  );
  status(
    await request.get(`/web-api/notes/${id}`, {
      headers: sessionHeaders(session),
    }),
    404,
  );
  expect(
    (await send(request, session, [operation(id, deletedAgain.rev!, wording)]))[0],
  ).toMatchObject({
    status: 'error',
    error: { code: 'NOTE_PURGED' },
  });
});

test('finds a one-character literal match, pages by opaque cursor and exports an explicit selection', async ({
  context,
}) => {
  const request = context.request;
  const session = await authenticate(context);
  const query = `e2e${randomBytes(8).toString('hex')}`;
  const ids = [randomUUID(), randomUUID()];
  const writes = ids.map((id, index) =>
    operation(id, '0', `# ${query} ${index}\n\n正文包含龘字。`),
  );
  const created = await send(request, session, writes);
  expect(created.map(({ status }) => status)).toEqual(['accepted', 'accepted']);

  const headers = sessionHeaders(session);
  const first = await request.get('/web-api/notes', {
    headers,
    params: { query, limit: 1, deleted: 'false' },
  });
  status(first, 200);
  const page = await first.json();
  expect(page.notes).toHaveLength(1);
  expect(typeof page.next_cursor === 'string' && page.next_cursor.length > 0).toBe(true);
  const second = await request.get('/web-api/notes', {
    headers,
    params: { query, limit: 1, deleted: 'false', cursor: page.next_cursor },
  });
  status(second, 200);
  const next = await second.json();
  expect(next.notes).toHaveLength(1);
  expect([page.notes[0].id, next.notes[0].id].sort()).toEqual([...ids].sort());

  const deleted = await send(
    request,
    session,
    [operation(ids[1], created[1].rev!, writes[1].content, true)],
    strictDelete,
  );
  expect(deleted[0].status).toBe('accepted');
  const chinese = await request.get('/web-api/notes', {
    headers,
    params: { query: '龘', deleted: 'true' },
  });
  status(chinese, 200);
  expect((await chinese.json()).notes).toEqual(
    expect.arrayContaining([expect.objectContaining({ id: ids[1], deleted: true })]),
  );

  const zip = await request.get('/web-api/export', {
    headers: writeHeaders(session),
    params: { note_id: ids[0] },
  });
  status(zip, 200);
  expect(zip.headers()['content-type']).toContain('application/zip');
  expect(zip.headers()['cache-control']).toContain('no-store');
  const bytes = await zip.body();
  expect(bytes.subarray(0, 4).toString('hex')).toBe('504b0304');
  expect(bytes.includes(Buffer.from(`${ids[0]}.md`))).toBe(true);
  expect(bytes.includes(Buffer.from(`${ids[1]}.md`))).toBe(false);
});

test('uploads a private image and exposes it only through its active public share', async ({
  browser,
  context,
}) => {
  test.skip(
    process.env.DJHX_WEB_TEST_EXPECT_SHARING !== '1',
    'Enable attachments and sharing in the isolated harness',
  );
  const request = context.request;
  const session = await authenticate(context);
  const headers = writeHeaders(session);
  const png = Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGPQTlrzHwAELgI5+NDgWAAAAABJRU5ErkJggg==',
    'base64',
  );
  const digest = createHash('sha256').update(png).digest('hex');
  const attachment = `/web-api/v1/attachments/sha256/${digest}`;
  const uploaded = await request.put(attachment, {
    headers: { ...headers, 'Content-Type': 'image/png' },
    data: png,
  });
  expect([200, 201]).toContain(uploaded.status());
  const ownImage = await request.get(attachment, { headers });
  status(ownImage, 200);
  expect((await ownImage.body()).equals(png)).toBe(true);

  const id = randomUUID();
  const [created] = await send(request, session, [
    operation(
      id,
      '0',
      `# Synthetic share\n\n![Local image](djhx:attachment/sha256/${digest}?h=1&w=1)`,
    ),
  ]);
  expect(created.status).toBe('accepted');
  const sharing = `/web-api/v1/notes/${id}/share`;
  const issued = await request.post(sharing, {
    headers,
    data: {
      action: 'create',
      request_id: randomUUID(),
      expected_version: '0',
      expected_note_rev: created.rev,
    },
  });
  status(issued, 200);
  const state = (await issued.json()) as {
    version: string;
    share: { url: string };
  };
  const publicURL = new URL(state.share.url);
  expect(
    publicURL.host === new URL(testOrigin()).host && /^\/s\/[A-Za-z0-9]+$/.test(publicURL.pathname),
  ).toBe(true);

  const visitor = await browser.newContext(testContextOptions());
  try {
    status(await visitor.request.get(attachment), 401);
    const shown = await visitor.request.get(publicURL.pathname);
    status(shown, 200);
    const html = await shown.text();
    const route = html.match(/src="(\/s\/[A-Za-z0-9]+\/i\/[a-z0-9]+)"/)?.[1];
    expect(Boolean(route?.startsWith(`${publicURL.pathname}/i/`))).toBe(true);
    expect(html.includes(digest)).toBe(false);
    const image = await visitor.request.get(route!);
    status(image, 200);
    expect((await image.body()).equals(png)).toBe(true);
    const revoked = await request.post(sharing, {
      headers,
      data: {
        action: 'revoke',
        request_id: randomUUID(),
        expected_version: state.version,
      },
    });
    status(revoked, 200);
    status(await visitor.request.get(publicURL.pathname), 404);
    status(await visitor.request.get(route!), 404);
  } finally {
    await visitor.close();
  }
});

test('separates the UTF-8 note limit from Unicode search and pagination limits', async ({
  context,
}) => {
  const session = await authenticate(context);
  const id = randomUUID();
  const query = '界🙂'.repeat(64);
  const limit = 1024 * 1024;
  const content = query + '\n' + 'x'.repeat(limit - Buffer.byteLength(query) - 1);
  const [accepted] = await send(context.request, session, [operation(id, '0', content)]);
  expect(accepted.status).toBe('accepted');
  const [rejected] = await send(context.request, session, [
    operation(id, accepted.rev!, content + 'a'),
  ]);
  expect(rejected).toMatchObject({ status: 'error', error: { code: 'NOTE_TOO_LARGE' } });
  expect((await readNote(context.request, session, id)).content === content).toBe(true);

  const search = (term: string, count: number) => context.request.get('/web-api/notes', {
    headers: sessionHeaders(session),
    params: { query: term, limit: count },
  });
  const matching = await search(query, 100);
  status(matching, 200);
  expect((await matching.json()).notes.some((note: { id: string }) => note.id === id)).toBe(true);
  status(await search(query + '字', 1), 400);
  status(await search('', 0), 400);
  status(await search('', 101), 400);
});
