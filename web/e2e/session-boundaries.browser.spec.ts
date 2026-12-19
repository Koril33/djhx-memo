import { randomUUID } from 'node:crypto';
import { expect, test, type BrowserContext, type Page } from '@playwright/test';
import {
  account,
  authenticate,
  operation,
  readNote,
  send,
  status,
  testContextOptions,
  type Session,
} from './support';

const setDeleted = '/web-api/notes/set-deleted';
const purge = '/web-api/v1/notes/purge';
const push = '/web-api/v1/sync/push';

async function openSeeded(page: Page, context: BrowserContext, session: Session, trash = false) {
  const id = randomUUID();
  const content = '- [ ] QA ' + id;
  const [saved] = await send(context.request, session, [operation(id, '0', content)]);
  expect(saved.status).toBe('accepted');
  if (trash) {
    const [removed] = await send(context.request, session, [
      operation(id, saved.rev!, content, true),
    ], setDeleted);
    expect(removed.status).toBe('accepted');
  }
  await page.goto(trash ? '/app/?view=trash' : '/app/');
  await page.getByTestId('note-row').filter({ hasText: id }).click();
  if (trash) {
    await expect(page.getByTestId('note-preview')).toContainText(id);
    await expect(page.getByTestId('editor-source')).toBeHidden();
  } else {
    await expect(page.getByTestId('editor-source').locator('.cm-content')).toBeVisible();
  }
  return { id, content };
}

async function changeNote(page: Page, action: 'delete' | 'restore' | 'purge') {
  if (!await page.getByTestId(action + '-note').isVisible())
    await page.getByTestId('note-actions').click();
  await page.getByTestId(action + '-note').click();
  if (action === 'purge') await page.getByTestId('confirm-purge').click();
}

async function receiptCount(page: Page) {
  return page.evaluate(() => new Promise<number>((resolve, reject) => {
    const open = indexedDB.open('djhx-memo.web.operations');
    open.onerror = () => reject(open.error);
    open.onsuccess = () => {
      const db = open.result;
      const read = db.transaction('pending').objectStore('pending').count();
      read.onsuccess = () => resolve(read.result);
      read.onerror = () => reject(read.error);
      db.close();
    };
  }));
}

for (const action of ['delete', 'restore', 'purge'] as const) {
  test('retires a rejected ' + action + ' both before and after reload', async ({
    context, page,
  }) => {
    const session = await authenticate(context);
    const { id, content } = await openSeeded(page, context, session, action !== 'delete');
    const isPurge = action === 'purge';
    const path = isPurge ? purge : setDeleted;
    const ids: string[] = [];
    const failed = page.locator('.workspace-feedback .error-message');
    await page.route('**' + path, async (route) => {
      const body = route.request().postDataJSON();
      const op = isPurge ? body : body.ops[0];
      ids.push(op.op_id);
      if (ids.length === 1) {
        const error = { code: isPurge ? 'PURGE_CONFLICT' : 'WEB_NOTE_CHANGED', retryable: false };
        await route.fulfill(isPurge ? { status: 409, json: { error } } : {
          json: { epoch: body.epoch, results: [{ op_id: op.op_id, status: 'error', error }] },
        });
      } else if (ids.length === 2) {
        await route.abort();
      } else {
        await route.continue();
      }
    });
    await changeNote(page, action);
    await expect(failed).toBeVisible();
    expect(await receiptCount(page)).toBe(0);
    await changeNote(page, action);
    await expect(failed).toBeVisible();
    expect(ids.length === 2 && ids[0] !== ids[1]).toBe(true);
    expect(await receiptCount(page)).toBe(1);

    // Advance the authority while the second request is unconfirmed. On
    // reload, the real server rejects that frozen revision definitively.
    const current = await readNote(context.request, session, id);
    const [advanced] = await send(context.request, session, [
      operation(id, current.rev, current.deleted ? content : content + ' changed'),
    ], current.deleted ? setDeleted : push);
    expect(advanced.status).toBe('accepted');
    const response = page.waitForResponse('**' + path);
    await page.reload();
    const rejected = await response;
    expect(rejected.status()).toBe(isPurge ? 409 : 200);
    const receipt = await rejected.json();
    expect((isPurge ? receipt : receipt.results[0]).error.code)
      .toBe(isPurge ? 'PURGE_CONFLICT' : 'WEB_NOTE_CHANGED');
    await expect(failed).toBeVisible();
    expect(ids.length === 3 && ids[2] === ids[1]).toBe(true);
    expect(await receiptCount(page)).toBe(0);
    await page.reload();
    await expect(page.getByTestId('account-settings')).toBeVisible();
    await authenticate(context);
    await page.reload();
    await expect(page.getByTestId('account-settings')).toBeVisible();
    await expect(page.locator('.workspace-feedback')).toHaveCount(0);
    expect(ids).toHaveLength(3);
  });

  test('does not replay a pending ' + action + ' after the same account signs in again', async ({
    context, page,
  }) => {
    const session = await authenticate(context);
    const { id } = await openSeeded(page, context, session, action !== 'delete');
    const path = action === 'purge' ? purge : setDeleted;
    let requests = 0;
    await page.route('**' + path, async (route) => {
      requests++;
      await route.abort();
    });
    await changeNote(page, action);
    await expect(page.locator('.workspace-feedback .error-message')).toBeVisible();
    expect(requests).toBe(1);

    const next = await authenticate(context);
    expect(session.session_tag === next.session_tag).toBe(false);
    expect(session.epoch === next.epoch).toBe(true);
    await page.reload();
    await expect(page.locator('.workspace-feedback')).toContainText(/earlier session|较早会话/);
    expect(requests).toBe(1);
    const authoritative = await readNote(context.request, next, id);
    expect(authoritative.deleted).toBe(action !== 'delete');
  });
}

test('locks only the pending note, unlocks after failure and reconciles the same session', async ({
  context, page,
}) => {
  const session = await authenticate(context);
  const { id, content } = await openSeeded(page, context, session);
  const editor = page.getByTestId('editor-source').locator('.cm-content');
  let release!: () => void;
  const held = new Promise<void>((resolve) => { release = resolve; });
  let original: string | null = null;
  await page.route('**' + setDeleted, async (route) => {
    original = route.request().postData();
    await held;
    await route.abort();
  }, { times: 1 });
  const sent = page.waitForRequest('**' + setDeleted);
  await changeNote(page, 'delete');
  await sent;
  try {
    await expect(editor).toHaveAttribute('aria-readonly', 'true');
    await editor.click();
    await editor.press('a');
    await expect(editor).toHaveText(content);
  } finally {
    release();
  }
  await expect(page.locator('.workspace-feedback .error-message')).toBeVisible();
  await expect(editor).not.toHaveAttribute('aria-readonly', 'true');
  const response = page.waitForResponse('**' + setDeleted);
  await page.reload();
  const retried = await response;
  expect(original !== null && retried.request().postData() === original).toBe(true);
  expect(retried.status()).toBe(200);
  expect((await readNote(context.request, session, id)).deleted).toBe(true);
});

test('keeps trash source and preview tasks read-only', async ({ context, page }) => {
  const session = await authenticate(context);
  const { id, content } = await openSeeded(page, context, session, true);
  const editor = page.getByTestId('editor-source').locator('.cm-content');
  await expect(editor).toHaveAttribute('aria-readonly', 'true');
  await expect(page.getByTestId('preview-mode')).toHaveCount(0);
  await expect(page.getByTestId('restore-note')).toBeVisible();
  await page.getByTestId('note-preview').focus();
  await page.keyboard.press('a');
  await expect(editor).toHaveText(content);
  const task = page.getByTestId('note-preview').getByRole('checkbox');
  await expect(task).toHaveAttribute('aria-readonly', 'true');
  await task.click();
  await expect(task).not.toBeChecked();
  expect((await readNote(context.request, session, id)).content === content).toBe(true);
});

test('a panel opened during this save follows its own acknowledgement without publishing', async ({
  context, page,
}) => {
  test.skip(process.env.DJHX_WEB_TEST_EXPECT_SHARING !== '1', 'Requires isolated public sharing');
  const session = await authenticate(context);
  const { id, content } = await openSeeded(page, context, session);
  let release!: () => void;
  const hold = new Promise<void>((resolve) => { release = resolve; });
  const started = page.waitForRequest('**' + push);
  await page.route('**' + push, async (route) => {
    await hold;
    await route.continue();
  }, { times: 1 });
  const reads: string[] = [];
  page.on('request', request => {
    if (new URL(request.url()).pathname === '/web-api/v1/notes/' + id + '/share')
      reads.push(request.method());
  });
  const editor = page.getByTestId('editor-source').locator('.cm-content');
  const create = page.getByTestId('create-share');
  try {
    await editor.fill(content + ' with my changes');
    await editor.press('Control+s');
    await started;
    await page.getByTestId('share-note').click();
    await page.getByTestId('public-tab').click();
    await expect(create).toBeVisible();
    await expect(create).toBeDisabled();
    await expect(page.getByRole('dialog')).toContainText(/Saving your changes|正在保存当前内容/);
  } finally {
    release();
  }
  await expect(create).toBeEnabled();
  await page.getByRole('dialog').locator('.setting-heading button').click();
  await expect.poll(() => reads.length).toBeGreaterThanOrEqual(3);
  await expect(create).toBeEnabled();
  await expect(page.getByRole('dialog')).not.toContainText(/Review it before sharing|请返回查看/);
  expect(reads.every(method => method === 'GET')).toBe(true);
});

test('hides a rotated share until an unknown response is reconciled', async ({
  context, page, browser,
}) => {
  test.skip(process.env.DJHX_WEB_TEST_EXPECT_SHARING !== '1', 'Requires isolated public sharing');
  const session = await authenticate(context);
  const { id } = await openSeeded(page, context, session);
  page.on('dialog', (dialog) => dialog.accept());
  await expect(page.getByTestId('share-note')).toBeVisible();
  await page.getByTestId('share-note').click();
  await expect(page.getByTestId('public-tab')).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByTestId('share-list').getByRole('button', { name: /^1 (day|天)$/ })).toBeVisible();
  await expect(page.getByTestId('share-list').getByRole('button', { name: /^7 (days|天)$/ })).toHaveAttribute('aria-pressed', 'true');
  await page.getByTestId('create-share').click();
  const row = page.getByTestId('share-list').getByRole('listitem');
  const input = row.getByRole('textbox');
  const previous = new URL(await input.inputValue()).pathname;
  const buttons = row.getByRole('button');
  const visitor = await browser.newContext(testContextOptions());
  try {
    status(await visitor.request.get(previous), 200);
    await page.route('**/web-api/v1/notes/' + id + '/share', async (route) => {
      const response = await route.fetch();
      status(response, 200);
      await route.abort();
    }, { times: 1 });
    await row.locator('[data-share-edit="rotate"]').click();
    await expect(input).toHaveCount(0);
    await row.getByRole('button', {name: /^1 (day|天)$/}).click();
    await page.getByTestId('confirm-rotate').click();
    await expect(page.getByRole('dialog').getByRole('alert')).toBeVisible();
    await expect(row).toContainText(/State unconfirmed|状态未确认/);
    await expect(input).toHaveCount(0);
    await expect(buttons).toHaveCount(3);
    for (const button of await buttons.all()) await expect(button).toBeDisabled();
    status(await visitor.request.get(previous), 404);
    await page.getByRole('dialog').locator('.setting-heading button').click();
    await expect(input).toBeVisible();
    const current = new URL(await input.inputValue()).pathname;
    expect(current !== previous).toBe(true);
    status(await visitor.request.get(current), 200);
    await expect(buttons.first()).toBeEnabled();
  } finally {
    await visitor.close();
  }
});

test('does not authorize an unseen revision after revoking a share', async ({ context, page }) => {
  test.skip(process.env.DJHX_WEB_TEST_EXPECT_SHARING !== '1', 'Requires isolated public sharing');
  // Separate these write-heavy cases from the first account's public-link
  // and lost-response checks so both stay within the real per-user budget.
  const session = await authenticate(context, account(true));
  const { id, content } = await openSeeded(page, context, session);
  page.on('dialog', (dialog) => dialog.accept());
  await expect(page.getByTestId('share-note')).toBeVisible();
  await page.getByTestId('share-note').click();
  const create = page.getByTestId('create-share');
  await create.click();
  const row = page.getByTestId('share-list').getByRole('listitem');
  await expect(row.getByRole('textbox')).toBeVisible();
  const current = await readNote(context.request, session, id);
  const [advanced] = await send(context.request, session, [
    operation(id, current.rev, content + ' changed'),
  ]);
  expect(advanced.status).toBe('accepted');
  await row.locator('[data-share-edit="revoke"]').click();
  await page.getByTestId('confirm-revoke').click();
  await expect(create).toBeVisible();
  await expect(create).toBeDisabled();
  await expect(page.getByRole('dialog')).toContainText(/Review it before sharing|请返回查看/);
});

test('keeps the copy tab under the pointer as the public link response arrives', async ({
  page, context,
}) => {
  test.skip(process.env.DJHX_WEB_TEST_EXPECT_SHARING !== '1', 'Requires isolated public sharing');
  const session = await authenticate(context, account(true));
  const { id } = await openSeeded(page, context, session);
  let resume!: () => void;
  const held = new Promise<void>((resolve) => { resume = resolve; });
  const request = page.waitForRequest('**/web-api/v1/notes/' + id + '/share');
  await page.route('**/web-api/v1/notes/' + id + '/share', async (route) => {
    const response = await route.fetch();
    status(response, 200);
    await held;
    await route.fulfill({ response });
  }, { times: 1 });
  const target = page.getByTestId('copy-tab');
  try {
    await page.getByTestId('share-note').click();
    await request;
    await target.hover();
    await page.mouse.down();
    const before = await target.boundingBox();
    resume();
    await expect(page.getByTestId('create-share')).toBeVisible();
    const after = await target.boundingBox();
    expect(after!.y).toBeCloseTo(before!.y, 0);
  } finally {
    resume();
    await page.mouse.up();
  }
  await expect(target).toHaveAttribute('aria-pressed', 'true');
  await expect(page.locator('.copy-panel')).toBeVisible();
});

test('a remote edit cannot move Stop sharing between press and release', async ({ context, page }) => {
  test.skip(process.env.DJHX_WEB_TEST_EXPECT_SHARING !== '1', 'Requires isolated public sharing');
  const session = await authenticate(context, account(true));
  await page.setViewportSize({ width: 358, height: 900 });
  const { id, content } = await openSeeded(page, context, session);
  const current = await readNote(context.request, session, id);
  // Supply only an existing link. The revision and event stream come from
  // the isolated server and no link is created or stopped by this test.
  await page.route('**/web-api/v1/notes/' + id + '/share', async (route) => {
    expect(route.request().method()).toBe('GET');
    const response = await route.fetch();
    status(response, 200);
    await route.fulfill({ response, json: {
      ...await response.json(),
      share: {
        url: 'https://example.invalid/s/link',
        created_at: '2026-01-01T00:00:00Z',
        expires_at: '2027-01-01T00:00:00Z',
      },
    } });
  });
  await page.getByTestId('share-note').click();
  const stop = page.locator('[data-share-edit="revoke"]');
  await expect(stop).toBeVisible();
  await stop.hover();
  await page.mouse.down();
  try {
    const pressed = await stop.boundingBox();
    const [advanced] = await send(context.request, session, [
      operation(id, current.rev, content + ' changed'),
    ]);
    expect(advanced.status).toBe('accepted');
    await expect(page.getByRole('dialog')).toContainText(/Review it before sharing|请返回查看/);
    const after = await stop.boundingBox();
    expect(after!.y).toBeCloseTo(pressed!.y, 0);
    expect(after!.x).toBeCloseTo(pressed!.x, 0);
  } finally {
    await page.mouse.up();
  }
  await expect(page.getByTestId('confirm-revoke')).toBeVisible();
});

test('waits for a rotating link across settings tabs and dialog remounts', async ({
  context, page,
}) => {
  test.skip(process.env.DJHX_WEB_TEST_EXPECT_SHARING !== '1', 'Requires isolated public sharing');
  const session = await authenticate(context, account(true));
  const { id } = await openSeeded(page, context, session);
  page.on('dialog', (dialog) => dialog.accept());
  async function open() {
    await expect(page.getByTestId('share-note')).toBeVisible();
    await page.getByTestId('share-note').click();
  }
  await open();
  await page.getByTestId('create-share').click();
  const row = page.getByTestId('share-list').getByRole('listitem');
  const input = row.getByRole('textbox');
  const previous = await input.inputValue();
  const path = '/web-api/v1/notes/' + id + '/share';
  const events: string[] = [];
  let release!: () => void;
  const held = new Promise<void>((resolve) => { release = resolve; });
  await page.route('**' + path, async (route) => {
    await held;
    const response = await route.fetch();
    status(response, 200);
    events.push('rotated');
    await route.fulfill({ response });
  }, { times: 1 });
  page.on('request', (request) => {
    const pathname = new URL(request.url()).pathname;
    if (request.method() === 'GET' && [path, '/web-api/v1/shares'].includes(pathname))
      events.push('read');
  });
  const started = page.waitForRequest('**' + path);
  await row.locator('[data-share-edit="rotate"]').click();
  await page.getByTestId('confirm-rotate').click();
  await started;
  try {
    await page.getByTestId('shares-tab').click();
    await expect(input).toHaveCount(0);
    await expect(row.getByRole('button').first()).toBeDisabled();
    await page.getByRole('dialog').locator('.dialog-header button').click();
    await open();
    await expect(page.getByRole('dialog')).toBeVisible();
    await expect(input).toHaveCount(0);
  } finally {
    release();
  }
  await expect(input).toBeVisible();
  expect((await input.inputValue()) !== previous).toBe(true);
  expect(events).toEqual(['rotated', 'read']);
});

test('keeps offline drafts private across accounts and requires manual recovery on re-login', async ({
  context, page,
}) => {
  const first = await authenticate(context);
  await page.goto('/app/');
  await page.getByTestId('new-note').click();
  const source = 'QA ' + randomUUID();
  let writes = 0;
  await page.route('**' + push, async (route) => {
    writes++;
    await route.abort();
  });
  await page.getByTestId('editor-source').locator('.cm-content').fill(source);
  await expect(page.getByTestId('save-status')).toHaveText(/Save failed|保存失败/i);
  const second = await authenticate(context, account(true));
  expect(second.user_id !== first.user_id).toBe(true);
  // The other tab changed the cookie. Simulate its normal session notice
  // while the old tab still has the unsaved editor and queued draft writes.
  await page.evaluate(() => {
    const channel = new BroadcastChannel('djhx-memo.web.session');
    channel.postMessage('changed');
    channel.close();
  });
  await expect(page.getByTestId('login-form')).toBeVisible();
  await page.reload();
  await expect(page.getByTestId('account-settings')).toContainText(second.username);
  await expect(page.getByTestId('view-drafts')).toHaveCount(0);
  await expect(page.getByText(source)).toHaveCount(0);
  const original = await authenticate(context);
  expect(original.user_id === first.user_id).toBe(true);
  await page.reload();
  await page.getByTestId('view-drafts').click();
  await expect(page.locator('.recovery-list li')).toHaveCount(1);
  await expect(page.locator('.recovery-list')).toContainText(source);
  await expect(page.getByRole('button', { name: /Open draft|打开恢复稿/ })).toHaveCount(0);
  expect(writes).toBe(1);
});

test('preserves offline text and retries when the browser reconnects', async ({ page, context }) => {
  const session = await authenticate(context);
  await page.goto('/app/');
  await page.getByTestId('new-note').click();
  const editor = page.getByTestId('editor-source').locator('.cm-content');
  const source = '断网 ' + randomUUID();
  await context.setOffline(true);
  const retry = page.waitForResponse('**' + push);
  try {
    await editor.fill(source);
    await expect(page.getByTestId('save-status')).toHaveText(/Save failed|保存失败/i);
    await expect(editor).toHaveText(source);
  } finally {
    await context.setOffline(false);
  }
  const result = (await (await retry).json()).results[0];
  expect(result.status).toBe('accepted');
  await expect(page.getByTestId('save-status')).toHaveText(/Saved to server|已保存到服务器/);
  expect((await readNote(context.request, session, result.note_id)).content === source).toBe(true);
});

test('rejects malformed and oversized imports and starts a fresh operation after a hard rejection', async ({
  context, page,
}) => {
  const session = await authenticate(context);
  await page.goto('/app/');
  const file = page.getByTestId('import-file');
  for (const buffer of [Buffer.from([0xc3, 0x28]), Buffer.alloc(1024 * 1024 + 1, 65)]) {
    await file.setInputFiles({ name: 'synthetic.md', mimeType: 'text/markdown', buffer });
    await expect(page.locator('.workspace-feedback .error-message')).toBeVisible();
    await expect(page.getByTestId('editor-source')).toHaveCount(0);
    await page.locator('.dismiss-message').click();
  }
  await page.getByTestId('new-note').click();
  const editor = page.getByTestId('editor-source').locator('.cm-content');
  let rejectedId = '';
  await page.route('**' + push, async (route) => {
    const { epoch, ops } = route.request().postDataJSON();
    rejectedId = ops[0].op_id;
    await route.fulfill({
      json: {
        epoch,
        results: [
          {
            op_id: rejectedId,
            status: 'error',
            error: { code: 'NOTE_TOO_LARGE', retryable: false },
          },
        ],
      },
    });
  }, { times: 1 });
  await editor.fill('Original ' + randomUUID());
  await expect(page.locator('.save-feedback')).toContainText(/exceeds the size limit|超出允许/);
  await expect(editor).toContainText('Original');
  const corrected = 'Corrected ' + randomUUID();
  const retry = page.waitForResponse('**' + push);
  await editor.fill(corrected);
  const result = (await (await retry).json()).results[0];
  expect(result.status).toBe('accepted');
  expect(rejectedId && result.op_id !== rejectedId).toBe(true);
  expect((await readNote(context.request, session, result.note_id)).content === corrected).toBe(true);
});

for (const ime of [false, true]) {
  test('saves an edit made before an older rejection' + (ime ? ' during composition' : ''), async ({
    context, page, isMobile,
  }) => {
    const session = await authenticate(context);
    await page.goto('/app/');
    await page.getByTestId('new-note').click();
    const editor = page.getByTestId('editor-source').locator('.cm-content');
    let release!: () => void;
    const held = new Promise<void>((resolve) => { release = resolve; });
    await page.route('**' + push, async (route) => {
      const { epoch, ops } = route.request().postDataJSON();
      await held;
      await route.fulfill({ json: {
        epoch,
        results: [{
          op_id: ops[0].op_id,
          status: 'error',
          error: { code: 'NOTE_TOO_LARGE', retryable: false },
        }],
      } });
    }, { times: 1 });
    const sent = page.waitForRequest('**' + push);
    await editor.fill('rejected text');
    const frozen = (await sent).postDataJSON().ops[0];
    const corrected = '修正';
    const saved = page.waitForResponse((response) =>
      new URL(response.url()).pathname === push &&
      response.request().postDataJSON().ops[0].op_id !== frozen.op_id,
    );
    try {
      if (ime) {
        // Playwright fill can commit a composition while replacing the
        // selection in Firefox. Keep the replacement inside the IME session.
        // Mobile WebKit has no desktop Ctrl+A binding. In Firefox use
        // CodeMirror's select-all command so its model sees the selection.
        if (isMobile) await editor.evaluate((node) => window.getSelection()?.selectAllChildren(node));
        else await editor.press('Control+a');
        await editor.evaluate((node, text) => {
          node.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true }));
          document.execCommand('insertText', false, text);
        }, corrected);
      } else {
        await editor.fill(corrected);
      }
      await expect(editor).toHaveText(corrected);
      if (!ime) await editor.press('Control+s');
    } finally {
      release();
    }
    if (ime) {
      await expect(page.locator('.save-feedback')).toContainText(/exceeds the size limit|超出允许/);
      await editor.evaluate((node) =>
        node.dispatchEvent(new CompositionEvent('compositionend', { bubbles: true })),
      );
    }
    const result = (await (await saved).json()).results[0];
    expect(result).toMatchObject({ status: 'accepted', note_id: frozen.note_id, rev: '1' });
    await expect(page.getByTestId('save-status')).toHaveText(/Saved to server|已保存到服务器/);
    expect((await readNote(context.request, session, result.note_id)).content).toBe(corrected);
  });
}

// A previous client can update the record without a per-write ID, even within
// the same timestamp. Both fixture strings are five bytes.
async function legacyDraft(page: Page, content: string) {
  await page.evaluate((text) => new Promise<void>((resolve, reject) => {
    const open = indexedDB.open('djhx-memo.web.unconfirmed');
    open.onerror = () => reject(open.error);
    open.onsuccess = () => {
      const db = open.result;
      const tx = db.transaction('drafts', 'readwrite');
      const store = tx.objectStore('drafts');
      const read = store.getAll();
      read.onsuccess = () => {
        const [row] = read.result;
        delete row.writeId;
        store.put({ ...row, content: text });
      };
      tx.oncomplete = () => resolve();
      tx.onabort = () => reject(tx.error);
      db.close();
    };
  }), content);
}

for (const action of ['save', 'discard']) {
  test('keeps a newer same-key draft when another tab requests ' + action, async ({
    page, context,
  }) => {
    await authenticate(context);
    await page.goto('/app/');
    await page.getByTestId('new-note').click();
    await page.route('**' + push, (route) => route.abort());
    const editor = page.getByTestId('editor-source').locator('.cm-content');
    await editor.fill('first');
    await expect(page.getByTestId('save-status')).toHaveText(/Save failed|保存失败/i);
    const other = await context.newPage();
    if (action === 'discard') await legacyDraft(page, 'first');
    await other.goto('/app/');
    await other.getByTestId('view-drafts').click();
    await expect(other.locator('.recovery-list')).toContainText('first');
    if (action === 'discard') {
      await legacyDraft(page, 'later');
      await other.getByRole('button', { name: /Discard|丢弃/ }).click();
    } else {
      await editor.fill('later');
      await expect.poll(() => draftState(page)).toMatchObject({ current: [{ content: 'later' }] });
      await other.getByRole('button', { name: /Open draft|打开恢复稿/ }).click();
      await other.getByTestId('editor-source').locator('.cm-content').press('Control+s');
      await expect(other.getByTestId('save-status')).toHaveText(/Saved to server|已保存到服务器/);
      await other.getByTestId('view-drafts').click();
    }
    await expect(other.locator('.recovery-list')).toContainText('later');
    expect(await draftState(page)).toMatchObject({ count: 1, current: [{ content: 'later' }] });
    if (action === 'discard') {
      await other.getByRole('button', { name: /Discard|丢弃/ }).click();
      await expect(other.getByTestId('view-drafts')).toHaveCount(0);
    }
  });
}

test('does not replace the current editor when a draft lookup returns after another edit', async ({
  page, context,
}) => {
  const session = await authenticate(context);
  const { id } = await openSeeded(page, context, session);
  await page.route('**' + push, (route) => route.abort());
  await page.getByTestId('editor-source').locator('.cm-content').fill('recoverable');
  await expect(page.getByTestId('save-status')).toHaveText(/Save failed|保存失败/i);
  const other = await context.newPage();
  await other.goto('/app/');
  await other.getByTestId('new-note').click();
  await other.getByTestId('view-drafts').click();
  const path = '**/web-api/notes/' + id;
  let release!: () => void;
  const held = new Promise<void>((resolve) => { release = resolve; });
  await other.route(path, async (route) => {
    await held;
    await route.continue();
  }, { times: 1 });
  const started = other.waitForRequest(path);
  const delayed = other.waitForResponse(path);
  const editor = other.getByTestId('editor-source').locator('.cm-content');
  try {
    await other.getByRole('button', { name: /Open draft|打开恢复稿/ }).click();
    await started;
    await editor.fill('current text');
    await expect(other.getByTestId('save-status')).toHaveText(/Saved to server|已保存到服务器/);
  } finally {
    release();
  }
  await (await delayed).finished();
  await other.evaluate(() => new Promise<void>((resolve) =>
    requestAnimationFrame(() => requestAnimationFrame(() => resolve())),
  ));
  await expect(editor).toHaveText('current text');
  await expect(other.getByTestId('view-drafts')).toBeVisible();
});

// Use a real transaction so an aborted migration cannot pass on in-memory state.
async function draftState(page: Page, fill?: 'count' | 'bytes') {
  return page.evaluate((limit) => new Promise<{
    count: number;
    current: { id: string; content: string; frozenContent?: string }[];
  }>((resolve, reject) => {
    const open = indexedDB.open('djhx-memo.web.unconfirmed');
    open.onerror = () => reject(open.error);
    open.onsuccess = () => {
      const db = open.result;
      const tx = db.transaction('drafts', limit ? 'readwrite' : 'readonly');
      const store = tx.objectStore('drafts');
      const read = store.getAll();
      tx.onabort = () => reject(tx.error);
      read.onsuccess = () => {
        if (!limit) return;
        const [source] = read.result;
        // Keep the same note ID, including another session of this tab and
        // another tab of this session. Neither key belongs to the move.
        const others = limit === 'count' ? 31 : 8;
        for (let i = 0; i < others; i++) {
          const bytes = limit === 'count' ? 1 : 1024 * 1024 - (i === 0 ? source.bytes : 0);
          store.put({
            ...source,
            tabId: i === 0 ? source.tabId : 'fixture-tab-' + i,
            session: i === 1 ? source.session : 'fixture-session-' + i,
            opId: undefined,
            frozenContent: undefined,
            content: 'x'.repeat(bytes),
            bytes,
          });
        }
      };
      tx.oncomplete = () => resolve({
        count: read.result.length,
        current: read.result
          .filter((row) => !row.tabId.startsWith('fixture-') && !row.session.startsWith('fixture-'))
          .map(({ id, content, frozenContent }) => ({ id, content, frozenContent })),
      });
      db.close();
    };
  }), fill);
}

for (const limit of ['count', 'bytes'] as const) {
  test('keeps committed text through a conflict during composition at the draft ' + limit + ' limit', async ({
    context, page,
  }) => {
    const session = await authenticate(context);
    const { id } = await openSeeded(page, context, session);
    const editor = page.getByTestId('editor-source').locator('.cm-content');
    const first = 'first';
    const continued = 'committed after send';
    const reserved = limit === 'count' ? 31 : 8;
    let release!: () => void;
    const held = new Promise<void>((resolve) => { release = resolve; });
    await page.route('**' + push, async (route) => {
      await held;
      await route.continue();
    }, { times: 1 });
    const sent = page.waitForRequest('**' + push);
    const conflict = page.waitForResponse('**' + push);
    await editor.fill(first);
    await sent;
    try {
      const [remote] = await send(context.request, session, [operation(id, '1', 'remote')]);
      expect(remote.status).toBe('accepted');
      await draftState(page, limit);
      await editor.fill(continued);
      if (limit === 'bytes') {
        await expect(page.locator('.save-feedback')).toContainText(/recovery draft|恢复草稿/);
      } else {
        await expect.poll(() => draftState(page)).toMatchObject({
          count: 32, current: [{ id, content: continued, frozenContent: first }],
        });
      }
      await editor.evaluate((node) => {
        node.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true }));
        document.execCommand('insertText', false, 'pinyin');
      });
      await expect(editor).toContainText('pinyin');
    } finally {
      release();
    }
    const result = (await (await conflict).json()).results[0];
    expect(result.status).toBe('conflict');
    expect(result).not.toHaveProperty('seq');
    const copy = result.conflict_note_id;
    await expect(page.getByTestId('save-status')).toHaveText(/Editing|编辑中/);
    const drafts = await draftState(page);
    expect(drafts.count).toBe(reserved + 1);
    if (limit === 'bytes') {
      // The longer continuation cannot fit. The aborted move retains the
      // original frozen request and a smaller final edit will retry the move.
      expect(drafts.current).toEqual([{ id, content: first, frozenContent: first }]);
      await expect(page.locator('.save-feedback')).toContainText(/recovery draft|恢复草稿/);
    } else {
      expect(drafts.current).toEqual([{ id: copy, content: continued, frozenContent: undefined }]);
      await expect(page.locator('.save-feedback')).toHaveCount(0);
    }
    const saved = page.waitForResponse('**' + push);
    await editor.fill('中');
    await editor.evaluate((node) =>
      node.dispatchEvent(new CompositionEvent('compositionend', { bubbles: true })),
    );
    expect((await (await saved).json()).results[0]).toMatchObject({
      status: 'accepted', note_id: copy, rev: '2',
    });
    await expect(page.getByTestId('save-status')).toHaveText(/Saved to server|已保存到服务器/);
    await expect(page.locator('.save-feedback')).toHaveCount(0);
    expect(await draftState(page)).toEqual({ count: reserved, current: [] });
    expect((await readNote(context.request, session, id)).content).toBe('remote');
    expect((await readNote(context.request, session, copy)).content).toBe('中');
  });
}

for (const reply of ['snapshot', 'NOT_FOUND']) {
  test('ignores a delayed refresh ' + reply + ' after the same document is saved', async ({
    context, page,
  }) => {
    const session = await authenticate(context);
    const { id } = await openSeeded(page, context, session);
    const previous = await readNote(context.request, session, id);
    const path = '**/web-api/notes/' + id;
    let release!: () => void;
    let started = false;
    const held = new Promise<void>((resolve) => { release = resolve; });
    await page.route(path, async (route) => {
      started = true;
      await held;
      await route.fulfill(reply === 'snapshot' ? { json: previous } : {
        status: 404, json: { error: { code: 'NOT_FOUND', retryable: false } },
      });
    }, { times: 1 });
    const editor = page.getByTestId('editor-source').locator('.cm-content');
    const delayed = page.waitForResponse(path);
    try {
      // The initial status call can still be pending on a slow browser.
      await expect.poll(async () => {
        if (!started) await page.evaluate(() => window.dispatchEvent(new Event('online')));
        return started;
      }).toBe(true);
      const saved = page.waitForResponse('**' + push);
      await editor.fill('newer local text');
      expect((await (await saved).json()).results[0]).toMatchObject({ status: 'accepted', rev: '2' });
      await expect(page.getByTestId('save-status')).toHaveText(/Saved to server|已保存到服务器/);
    } finally {
      release();
    }
    await (await delayed).finished();
    await page.evaluate(() => new Promise<void>((resolve) =>
      requestAnimationFrame(() => requestAnimationFrame(() => resolve())),
    ));
    await expect(editor).toHaveText('newer local text');
    const next = page.waitForRequest('**' + push);
    await editor.fill('subsequent edit');
    expect((await next).postDataJSON().ops[0]).toMatchObject({ note_id: id, base_rev: '2' });
    await expect(page.getByTestId('save-status')).toHaveText(/Saved to server|已保存到服务器/);
  });
}

test('keeps a second composition active when the first composition ends in the same turn', async ({
  context, page,
}) => {
  const session = await authenticate(context);
  await page.goto('/app/');
  await page.getByTestId('new-note').click();
  const editor = page.getByTestId('editor-source').locator('.cm-content');
  const submitted: string[] = [];
  page.on('request', (request) => {
    if (new URL(request.url()).pathname === push)
      submitted.push(request.postDataJSON().ops[0].content);
  });
  await editor.focus();
  await editor.evaluate(async (node) => {
    const compose = (type: string) =>
      node.dispatchEvent(new CompositionEvent(type, { bubbles: true }));
    compose('compositionstart');
    document.execCommand('insertText', false, 'zhong');
    compose('compositionend');
    compose('compositionstart');
    // Drain the intentionally deferred end handler before attempting a save.
    await new Promise((resolve) => setTimeout(resolve, 0));
  });
  await editor.press('Control+s');
  await expect(page.getByTestId('save-status')).toHaveText(/Editing|编辑中/);
  const confirmed = page.waitForResponse('**' + push);
  await editor.fill('中文');
  await editor.evaluate((node) =>
    node.dispatchEvent(new CompositionEvent('compositionend', { bubbles: true })),
  );
  const result = (await (await confirmed).json()).results[0];
  expect(submitted.length === 1 && submitted[0] === '中文').toBe(true);
  expect((await readNote(context.request, session, result.note_id)).content === '中文').toBe(true);
});

test('does not transfer a pending composition to an empty replacement editor', async ({
  context, page,
}) => {
  await authenticate(context);
  await page.goto('/app/');
  const create = page.getByTestId('new-note');
  await create.click();
  const editor = page.getByTestId('editor-source').locator('.cm-content');
  await editor.focus();
  const retained = await editor.evaluate(async (node) => {
    for (const type of ['compositionstart', 'compositionend'])
      node.dispatchEvent(new CompositionEvent(type, { bubbles: true }));
    document.querySelector<HTMLButtonElement>('[data-testid="new-note"]')!.click();
    await new Promise((resolve) => setTimeout(resolve, 0));
    return node.isConnected;
  });
  expect(retained).toBe(true);
  const back = page.getByTestId('back-to-list');
  if (await back.isVisible()) await back.click();
  await create.click();
  await editor.fill('After composition');
  await expect(page.getByTestId('save-status')).toHaveText(/Saved to server|已保存到服务器/);
});
