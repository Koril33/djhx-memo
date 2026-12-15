import { createHash, randomBytes, randomUUID } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { expect, test, type Page } from '@playwright/test';
import {
  account,
  authenticate,
  operation,
  send,
  status,
  testContextOptions,
  writeHeaders,
  type Session,
} from './support';

async function loginUI(page: Page) {
  await page.goto('/app/');
  const user = account();
  await page.getByTestId('auth-user').fill(user.username);
  await page.getByTestId('auth-password').fill(user.password);
  await page.getByTestId('auth-submit').click();
  await expect(page.getByTestId('new-note')).toBeVisible();
}

function nextSave(page: Page, text: string) {
  return page.waitForResponse((response) => {
    const request = response.request();
    if (new URL(response.url()).pathname !== '/web-api/v1/sync/push' || request.method() !== 'POST')
      return false;
    const submitted = request.postDataJSON() as { ops: { content: string }[] };
    return submitted.ops.some(({ content }) => content === text);
  });
}

test('signs in, saves Markdown and previews tasks without loading external images', async ({
  page,
}) => {
  await loginUI(page);
  await page.getByTestId('new-note').click();
  const title = `浏览器笔记 ${randomBytes(6).toString('hex')}`;
  const rawHTML = '<em>Trusted as text only</em>';
  const source = `# ${title}\n\n- [ ] Verify CJK 字词\n\n${rawHTML}\n\n![External](https://image.example.invalid/never.png)`;
  let externalAttempt = false;
  await page.route('https://image.example.invalid/**', async (route) => {
    externalAttempt = true;
    await route.abort();
  });

  const saved = nextSave(page, source);
  await page.getByTestId('editor-source').locator('.cm-content').fill(source);
  const response = await saved;
  expect(response.status()).toBe(200);
  expect((await response.json()).results[0].status).toBe('accepted');
  await expect(page.getByTestId('save-status')).toHaveText(/Saved to server|已保存到服务器/);

  await page.getByTestId('preview-mode').click();
  const preview = page.getByTestId('note-preview');
  await expect(preview.getByRole('heading', { name: title })).toBeVisible();
  await expect(preview.getByText(rawHTML, { exact: true })).toBeVisible();
  await expect(preview.locator('em')).toHaveCount(0);
  await expect(preview.locator('img[src*="image.example.invalid"]')).toHaveCount(0);
  expect(externalAttempt).toBe(false);

  const task = preview.getByRole('checkbox');
  await expect(task).not.toBeChecked();
  const completed = nextSave(page, source.replace('- [ ]', '- [x]'));
  await task.click();
  const changed = await completed;
  expect((await changed.json()).results[0].status).toBe('accepted');
  await expect(task).toBeChecked();
});

test('searches account text and moves a note to and from trash', async ({ context, page }) => {
  const signal = `e2e${randomBytes(7).toString('hex')}`;
  const title = `笔记功能验收 ${signal}`;
  const session = await authenticate(context);
  const [result] = await send(context.request, session, [
    operation(randomUUID(), '0', `# ${title}\n\n${signal}`),
  ]);
  expect(result.status).toBe('accepted');
  await page.goto('/app/');
  await expect(page.getByTestId('search-notes')).toBeVisible();
  await page.getByTestId('search-notes').fill(signal);
  const row = page.getByTestId('note-row').filter({ hasText: title });
  await expect(row).toHaveCount(1);
  await row.click();
  await page.getByTestId('note-actions').click();
  await page.getByTestId('delete-note').click();
  await expect(page.getByTestId('undo-delete')).toBeVisible();
  await expect(row).toHaveCount(0);
  await page.getByTestId('show-trash').click();
  await expect(row).toBeVisible();
  await page.getByTestId('undo-delete').click();
  await expect(row).toHaveCount(0);
  await page.getByTestId('show-trash').click();
  await expect(row).toBeVisible();
});

test('lists browser devices and returns to sign-in after another device revokes this session', async ({
  browser,
  context,
  page,
}) => {
  await loginUI(page);
  const info = await context.request.get('/web-api/session');
  status(info, 200);
  const local = (await info.json()) as Session;
  await page.getByTestId('account-settings').click();
  await page.getByTestId('account-open').click();
  await page.getByTestId('devices-tab').click();
  await expect(page.getByTestId('device-list')).toBeVisible();

  const managing = await browser.newContext(testContextOptions());
  try {
    const peer = await authenticate(managing);
    status(
      await managing.request.delete(`/web-api/v1/devices/${local.device_id}`, {
        headers: writeHeaders(peer),
      }),
      204,
    );
    status(await context.request.get('/web-api/session'), 401);
    await page.reload();
    await expect(page.getByTestId('login-form')).toBeVisible();
    await expect(page.getByTestId('new-note')).toHaveCount(0);
  } finally {
    await managing.close();
  }
});

test('imports one UTF-8 Markdown file and downloads its exact source', async ({ page }) => {
  await loginUI(page);
  const source = `# 导入 ${randomBytes(6).toString('hex')}\n\nMarkdown 文本 📝\n`;
  const saved = nextSave(page, source);
  await page.getByTestId('import-file').setInputFiles({
    name: 'synthetic.md',
    mimeType: 'text/markdown',
    buffer: Buffer.from(source),
  });
  expect((await (await saved).json()).results[0].status).toBe('accepted');
  await expect(page.getByTestId('save-status')).toHaveText(/Saved to server|已保存到服务器/);
  await page.getByTestId('note-actions').click();
  const downloading = page.waitForEvent('download');
  await page.getByTestId('export-note').click();
  const download = await downloading;
  expect(download.suggestedFilename()).toMatch(/\.md$/);
  expect(await readFile(await download.path(), 'utf8')).toBe(source);
});

test('keeps an unconfirmed account draft across refresh and replays the same operation', async ({
  page,
}) => {
  await loginUI(page);
  await page.getByTestId('new-note').click();
  const source = `# 未确认 ${randomBytes(6).toString('hex')}\n\n能够恢复`;
  let originalBody = '';
  const pushPath = '**/web-api/v1/sync/push';
  await page.route(pushPath, async (route) => {
    originalBody = route.request().postData() ?? '';
    await route.abort();
  });
  await page.getByTestId('editor-source').locator('.cm-content').fill(source);
  await expect(page.getByTestId('save-status')).toHaveText(/Save failed|保存失败/i);
  expect(originalBody.length).toBeGreaterThan(0);
  await page.unroute(pushPath);
  page.once('dialog', (dialog) => dialog.accept());
  await page.reload();
  await page.getByTestId('view-drafts').click();
  await page.getByRole('button', { name: /Open draft|打开恢复稿/ }).click();
  const confirmed = nextSave(page, source);
  await page.getByTestId('editor-source').locator('.cm-content').press('Control+s');
  const response = await confirmed;
  expect(response.request().postData()).toBe(originalBody);
  expect((await response.json()).results[0].status).toBe('accepted');
});

test('uploads a selected picture, previews it privately and exports a single-note ZIP', async ({
  page,
}) => {
  test.skip(
    process.env.DJHX_WEB_TEST_EXPECT_SHARING !== '1',
    'Enable attachments in the isolated harness',
  );
  await loginUI(page);
  await page.getByTestId('new-note').click();
  const chooser = page.waitForEvent('filechooser');
  await page.getByTestId('attach-image').click();
  const uploading = page.waitForResponse(
    (response) =>
      response.request().method() === 'PUT' && response.url().includes('/attachments/sha256/'),
  );
  const image = Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGPQTlrzHwAELgI5+NDgWAAAAABJRU5ErkJggg==',
    'base64',
  );
  await (await chooser).setFiles({ name: 'pixel.png', mimeType: 'image/png', buffer: image });
  expect([200, 201]).toContain((await uploading).status());
  await expect(page.getByTestId('save-status')).toHaveText(/Saved to server|已保存到服务器/);
  await page.getByTestId('preview-mode').click();
  const previews = page.getByTestId('note-preview').locator('img.attachment-image-content');
  await expect(previews).toHaveCount(1);
  await expect
    .poll(() => previews.evaluate((image) => (image as HTMLImageElement).naturalWidth))
    .toBe(1);
  await page.getByTestId('note-actions').click();
  const downloading = page.waitForEvent('download');
  await page.getByTestId('export-note').click();
  const download = await downloading;
  expect(download.suggestedFilename()).toMatch(/\.zip$/);
  expect((await readFile(await download.path())).subarray(0, 2).toString()).toBe('PK');
});

test('views private picture occurrences and downloads stored bytes without editing', async ({
  context, page, isMobile,
}) => {
  test.skip(process.env.DJHX_WEB_TEST_EXPECT_SHARING !== '1', 'Enable private attachments');
  const session = await authenticate(context);
  const png = Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGPQTlrzHwAELgI5+NDgWAAAAABJRU5ErkJggg==',
    'base64',
  );
  const digest = createHash('sha256').update(png).digest('hex');
  const uploaded = await context.request.put('/web-api/v1/attachments/sha256/' + digest, {
    headers: { ...writeHeaders(session), 'Content-Type': 'image/png' }, data: png,
  });
  expect([200,201]).toContain(uploaded.status());
  const title = 'viewer' + randomBytes(6).toString('hex');
  const ref = 'djhx:attachment/sha256/' + digest + '?h=120&w=120';
  const source = [
    '# ' + title,
    '[![First](' + ref + ')](https://example.org)',
    '![External](https://example.invalid/not.png)',
    '`![Code](' + ref + ')`',
    'Paragraph\n\n'.repeat(125),
    '![Repeat][second]',
    '[second]: ' + ref,
  ].join('\n\n');
  const [result] = await send(context.request, session, [operation(randomUUID(), '0', source)]);
  expect(result.status).toBe('accepted');
  await page.addInitScript(() => {
    Object.defineProperty(window, 'showSaveFilePicker', { value: undefined });
  });
  await page.goto('/app/');
  await page.getByTestId('search-notes').fill(title);
  await page.getByTestId('note-row').filter({hasText:title}).click();
  await page.getByTestId('preview-mode').click();
  const anchor = page.locator('.attachment-ready img[alt="First"]');
  await expect(anchor).toBeVisible();
  let writes = 0;
  page.on('request', request => {
    if (request.url().endsWith('/sync/push')) writes++;
  });
  if (!isMobile) {
    await anchor.press('Shift+F10');
    const menu = page.getByRole('dialog', {name:/Image actions|图片操作/});
    await expect(menu.getByRole('button', {name:/Open link|打开链接/})).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(anchor).toBeFocused();
  }
  await anchor.press('Enter');
  const viewer = page.getByRole('dialog', {name:/View full image|查看大图/});
  await expect(viewer.getByRole('img', {name:'First'})).toBeVisible();
  await expect(viewer.getByRole('button', {name:/Previous image|上一张/})).toBeDisabled();
  await viewer.getByRole('button', {name:/Next image|下一张/}).click();
  await expect(viewer.getByRole('img', {name:'Repeat'})).toBeVisible();
  await expect(viewer.getByRole('button', {name:/Next image|下一张/})).toBeDisabled();
  await viewer.getByRole('button', {name:/Image info|图片信息/}).click();
  await expect(page.getByRole('dialog', {name:/Image info|图片信息/})).toContainText('1 × 1');
  await page.keyboard.press('Escape');
  const downloading = page.waitForEvent('download');
  await viewer.getByRole('button',{name:/Download image|下载图片/}).click();
  const file = await downloading;
  expect(file.suggestedFilename()).toBe('image.png');
  expect(await readFile(await file.path())).toEqual(png);
  await page.keyboard.press('Escape');
  await expect(anchor).toBeFocused();

  // First is cached by the preview. Fetching the offscreen occurrence can
  // report an expired session or restored server before any background poll.
  await anchor.press('Enter');
  await expect(viewer.getByRole('img', { name: 'First' })).toBeVisible();
  await page.route('/web-api/v1/attachments/sha256/' + digest, (route) =>
    route.fulfill({
      status: isMobile ? 409 : 401,
      json: { error: { code: isMobile ? 'SYNC_EPOCH_MISMATCH' : 'AUTH_REQUIRED' } },
    }),
  );
  await viewer.getByRole('button', { name: /Next image|下一张/ }).click();
  await expect(viewer).toHaveCount(0);
  await expect(anchor).toHaveCount(0);
  if (isMobile) {
    await expect(page.getByText(/The server was restored|服务器数据已恢复/)).toBeVisible();
  } else {
    await expect(page.getByTestId('auth-user')).toBeVisible();
  }
  expect(writes).toBe(0);
});

test('uses one dismissible menu at a time and persists one undoable replacement', async ({
  page,
  isMobile,
}) => {
  await loginUI(page);
  const accountButton = page.getByTestId('account-settings');
  await page.locator('.index-popover summary').click();
  await expect(page.getByTestId('import-note')).toBeVisible();
  await accountButton.click();
  await expect(page.getByTestId('import-note')).toBeHidden();
  await expect(page.getByTestId('account-open')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(accountButton).toBeFocused();
  await page.getByTestId('new-note').click();
  const editor = page.getByTestId('editor-source').locator('.cm-content');
  await page.getByTestId('note-actions').click();
  await editor.click();
  await expect(page.getByTestId('export-note')).toBeHidden();
  await editor.fill('One one stone');
  await editor.press('Control+h');
  const panel = page.locator('.memo-find-panel');
  await expect(panel.locator('.memo-replace-row')).toBeVisible();
  const find = panel.locator('.memo-find-input');
  await find.pressSequentially('one');
  await expect(find).toHaveValue('one');
  await expect(panel.locator('.memo-find-count')).toContainText('1 / 3');
  await find.press('Enter');
  await expect(panel.locator('.memo-find-count')).toContainText('2 / 3');
  await find.press('ArrowLeft');
  await find.press('Backspace');
  await expect(find).toHaveValue('oe');
  await find.pressSequentially('n');
  await expect(find).toHaveValue('one');
  expect(
    await find.evaluate((el: HTMLInputElement) => [el.selectionStart, el.selectionEnd]),
  ).toEqual([2, 2]);
  await panel.locator('.memo-find-word').click();
  await expect(panel.locator('.memo-find-count')).toContainText('/ 2');
  await panel.locator('.memo-replace-row input').fill('two');
  await accountButton.click();
  await page.locator('.account-popover button').last().click({ trial: true });
  await page.keyboard.press('Escape');
  await expect(panel).toBeVisible();
  const saved = nextSave(page, 'two two stone');
  await panel.locator('.memo-replace-row button').last().click();
  await expect(editor).toHaveText('two two stone');
  expect((await saved).status()).toBe(200);
  await page.keyboard.press('Escape');
  await expect(panel).toBeHidden();
  await editor.press(isMobile ? 'Meta+z' : 'Control+z');
  await expect(editor).toHaveText('One one stone');
});

test('fits a tall screenshot, magnifies the clicked region and skips a missing file', async ({
  page,
}) => {
  test.skip(process.env.DJHX_WEB_TEST_EXPECT_SHARING !== '1', 'Enable private attachments');
  await page.addInitScript(() => {
    Object.defineProperty(window, 'showSaveFilePicker', { value: undefined });
    Object.defineProperty(navigator, 'clipboard', { value: undefined });
  });
  await loginUI(page);
  await page.getByTestId('new-note').click();
  const original = Buffer.from(await page.evaluate(() => {
    const canvas = document.createElement('canvas');
    canvas.width = 256;
    canvas.height = 3200;
    const paint = canvas.getContext('2d')!;
    paint.fillStyle = '#035';
    paint.fillRect(0, 0, 256, 1600);
    paint.fillStyle = '#d52';
    paint.fillRect(0, 1600, 256, 1600);
    return canvas.toDataURL().split(',')[1];
  }), 'base64');
  // Go through the real upload path. The stored image is scaled and stripped
  // of canvas metadata. Export must return those exact uploaded bytes.
  const chooser = page.waitForEvent('filechooser');
  await page.getByTestId('attach-image').click();
  const uploading = page.waitForResponse(
    (r) => r.request().method() === 'PUT' && r.url().includes('/attachments/sha256/'),
  );
  await (await chooser).setFiles({ name: 'tall.png', mimeType: 'image/png', buffer: original });
  const uploaded = await uploading;
  expect([200, 201]).toContain(uploaded.status());
  const digest = new URL(uploaded.url()).pathname.split('/').pop()!;
  expect(digest).toMatch(/^[a-f0-9]{64}$/);
  await expect(page.getByTestId('save-status')).toHaveText(/Saved to server|已保存到服务器/);
  const title = 'tall' + randomBytes(6).toString('hex');
  const ref = (id: string) => 'djhx:attachment/sha256/' + id + '?h=2048&w=164';
  const source = [
    '# ' + title, '![Tall](' + ref(digest) + ')', 'Paragraph\n\n'.repeat(120),
    '![Missing](' + ref(randomBytes(32).toString('hex')) + ')',
    '![Again](' + ref(digest) + ')',
  ].join('\n\n');
  const saving = nextSave(page, source);
  await page.getByTestId('editor-source').locator('.cm-content').fill(source);
  expect((await (await saving).json()).results[0].status).toBe('accepted');
  await page.getByTestId('preview-mode').click();
  await page.locator('.attachment-ready img[alt="Tall"]').press('Enter');
  const viewer = page.getByRole('dialog', { name: /View full image|查看大图/ });
  const image = viewer.getByRole('img', { name: 'Tall' });
  await expect(image).toBeVisible();
  const initial = (await image.boundingBox())!;
  const stage = (await viewer.locator('.canvas').boundingBox())!;
  expect(initial.y).toBeGreaterThanOrEqual(stage.y - 1);
  expect(initial.y + initial.height).toBeLessThanOrEqual(stage.y + stage.height + 1);
  const x = initial.x + initial.width / 2;
  const y = initial.y + initial.height * 0.8;
  await page.mouse.dblclick(x, y);
  await expect(viewer.locator('.scale')).toHaveText('100%');
  const detail = (await image.boundingBox())!;
  expect(detail.height).toBeCloseTo(2048, 0);
  expect((y - detail.y) / detail.height).toBeCloseTo(0.8, 2);
  const copy = viewer.getByRole('button', { name: /Copy image|复制图片/ });
  await copy.click();
  const fallback = page.waitForEvent('download');
  await viewer.locator('.feedback').getByRole('button', { name: /Download image|下载图片/ }).click();
  const stored = await readFile(await (await fallback).path());
  expect(createHash('sha256').update(stored).digest('hex')).toBe(digest);
  const next = viewer.getByRole('button', { name: /Next image|下一张/ });
  await next.click();
  await expect(viewer.getByRole('button', { name: /Retry|重试/ })).toBeVisible();
  await expect(viewer.getByRole('img')).toHaveCount(0);
  await expect(copy).toBeDisabled();
  await expect(viewer.getByRole('button', { name: /Download image|下载图片/ })).toBeDisabled();
  await next.click();
  await expect(viewer.getByRole('img', { name: 'Again' })).toBeVisible();
  await expect(next).toBeDisabled();
  await expect(viewer.locator('.scale')).not.toHaveText('100%');
  const download = page.waitForEvent('download');
  await viewer.getByRole('button', { name: /Download image|下载图片/ }).click();
  expect(await readFile(await (await download).path())).toEqual(stored);
});
