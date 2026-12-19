import { randomBytes, randomUUID } from 'node:crypto';
import { mkdir, writeFile } from 'node:fs/promises';
import { expect, test, type Page } from '@playwright/test';
import { loginUI, nextSave } from './notebook-support';
import { account } from './support';

async function openImageNote(page: Page) {
  // Reuse the two isolated accounts. A single user can hit the real 30 PUT/min
  // limit when the four browser projects run back-to-back on a fast machine.
  await loginUI(page, account(test.info().project.name !== 'chromium'));
  await page.getByTestId('new-note').click();
  const editor = page.getByTestId('editor-source').locator('.cm-content');
  const text = 'Before ' + randomBytes(5).toString('hex');
  const saved = nextSave(page, text);
  await editor.fill(text);
  await editor.press('Control+s');
  expect((await saved).ok()).toBeTruthy();
  await editor.press('Control+End');
  const images = await page.evaluate(() =>
    [16, 27].map((width) => {
      const canvas = document.createElement('canvas');
      canvas.width = width;
      canvas.height = 12;
      const paint = canvas.getContext('2d')!;
      paint.fillStyle = '#408269';
      paint.fillRect(0, 0, width, 12);
      return canvas.toDataURL().split(',')[1];
    }),
  );
  const files = images.map((data, index) => ({
    name: 'picture' + index + '.png',
    mimeType: 'image/png',
    buffer: Buffer.from(data, 'base64'),
  }));
  const pick = async (items: typeof files) => {
    const chooser = page.waitForEvent('filechooser');
    await page.getByTestId('attach-image').click();
    const input = await chooser;
    expect(input.isMultiple()).toBeTruthy();
    await input.setFiles(items);
  };
  const contents = async () => (await editor.locator('.cm-line').allTextContents()).join('\n');
  return { editor, text, files, pick, contents };
}

test.describe('batch images', () => {
  test.skip(process.env.DJHX_WEB_TEST_EXPECT_SHARING !== '1', 'Needs enabled image uploads');

  test('inserts a single ordered edit, with one undo and no partial changes on invalid input', async ({
    page,
  }) => {
    const { editor, text, files, pick, contents } = await openImageNote(page);
    const feedback = page.locator('.workspace-feedback');
    await pick(Array.from({ length: 10 }, () => files[0]));
    await expect(feedback).toContainText(/9/);
    expect(await contents()).toBe(text);
    await pick([files[0], { ...files[1], buffer: Buffer.from('not-a-real-image') }]);
    await expect(feedback).toContainText(/JPEG|PNG|image|图片/i);
    expect(await contents()).toBe(text);
    await pick(files);
    await expect
      .poll(contents)
      .toMatch(
        /Before [0-9a-f]+\n\n!\[\]\(djhx:attachment\/sha256\/[a-f0-9]{64}\?h=12&w=16\)\n\n!\[\]\(djhx:attachment\/sha256\/[a-f0-9]{64}\?h=12&w=27\)$/,
      );
    await expect(page.getByTestId('save-status')).toHaveText(/Saved to server|已保存到服务器/);
    const markdown = await contents();
    await editor.press('Control+z');
    await expect.poll(contents).toBe(text);

    // Reuse the real uploaded bytes. Ten duplicate occurrences must coexist,
    // and a trailing edit must not detach the first image or fetch it again.
    const image = markdown.split('\n\n')[1];
    await editor.fill([text, image.repeat(10), 'End'].join('\n\n'));
    await page.locator('.split-button').click();
    const preview = page.getByTestId('note-preview');
    const thumbnails = preview.locator('.attachment-ready img');
    await expect(thumbnails).toHaveCount(10);
    const first = await thumbnails.first().elementHandle();
    const src = await thumbnails.first().getAttribute('src');
    await editor.press('Control+End');
    await editor.pressSequentially('xyz', { delay: 100 });
    await expect(preview).toContainText('Endxyz');
    await expect(thumbnails).toHaveCount(10);
    expect(await first!.evaluate((image) => image.isConnected)).toBe(true);
    expect(await thumbnails.first().getAttribute('src')).toBe(src);
    await first!.dispose();
  });

  test('checks the batch limit against valid Markdown attachment nodes only', async ({ page }) => {
    const { editor, files, pick } = await openImageNote(page);
    const ref = '![](djhx:attachment/sha256/' + 'a'.repeat(64) + ')';
    let uploads = 0;
    page.on('request', (request) => {
      if (request.method() === 'PUT' && request.url().includes('/attachments/sha256/')) uploads++;
    });
    await editor.fill(ref.repeat(99));
    await editor.press('Control+End');
    await pick(files);
    await expect(page.locator('.workspace-feedback')).toContainText(/Too many images|图片节点太多/);
    expect(uploads).toBe(0);
    await editor.fill('~~~\n' + '!['.repeat(110) + '\n~~~\n');
    await editor.press('Control+End');
    await pick(files);
    await expect(editor).toContainText('?h=12&w=27)');
    expect(uploads).toBe(2);
  });

  test('does not overwrite an edit made while uploading the second file', async ({ page }) => {
    const { editor, files, pick, contents } = await openImageNote(page);
    let uploads = 0;
    await page.route('**/attachments/sha256/*', async (route) => {
      if (route.request().method() === 'PUT' && ++uploads === 2) {
        await editor.fill('Subsequent input');
      }
      await route.continue();
    });
    await pick(files);
    await expect.poll(() => uploads).toBe(2);
    await expect(page.getByTestId('attach-image')).toBeEnabled();
    expect(await contents()).toBe('Subsequent input');
  });

  test('keeps the original note intact on a rejected second upload', async ({ page }) => {
    const { files, text, pick, contents } = await openImageNote(page);
    let uploads = 0;
    await page.route('**/attachments/sha256/*', async (route) => {
      if (route.request().method() === 'PUT' && ++uploads === 2) {
        await route.fulfill({
          status: 503,
          contentType: 'application/json',
          body: JSON.stringify({
            error: { code: 'SERVER_BUSY', retryable: true, message: 'SERVER_BUSY' },
            request_id: randomUUID(),
          }),
        });
        return;
      }
      await route.continue();
    });
    await pick(files);
    await expect.poll(() => uploads).toBe(2);
    await expect(page.getByTestId('attach-image')).toBeEnabled();
    await expect(page.locator('.workspace-feedback')).toBeVisible();
    expect(await contents()).toBe(text);
  });

  test('cancels the remaining batch after switching notes', async ({ page, isMobile }) => {
    const { editor, files, pick, contents } = await openImageNote(page);
    let uploads = 0;
    let resume!: () => void;
    const paused = new Promise<void>((resolve) => (resume = resolve));
    await page.route('**/attachments/sha256/*', async (route) => {
      if (route.request().method() === 'PUT' && ++uploads === 1) await paused;
      await route.continue();
    });
    try {
      await pick(files);
      await expect.poll(() => uploads).toBe(1);
      if (isMobile) await page.getByTestId('back-to-list').click();
      await page.getByTestId('new-note').click();
      await expect(editor.locator('.cm-placeholder')).toBeVisible();
      await editor.fill('Separate note');
    } finally {
      resume();
    }
    await expect(page.getByTestId('attach-image')).toBeEnabled();
    expect(uploads).toBe(1);
    expect(await contents()).toBe('Separate note');
  });

  test('drops files at the caret with a source-only hint and retains selected text', async ({
    page,
    browserName,
  }, info) => {
    test.skip(browserName !== 'chromium', 'OS drag delivery via Chromium only');
    const { editor, text, files, contents } = await openImageNote(page);
    const paths = files.map(({ name }) => info.outputPath(name));
    await mkdir(info.outputDir, { recursive: true });
    for (const [index, file] of files.entries()) await writeFile(paths[index], file.buffer);
    const cdp = await page.context().newCDPSession(page);
    await page.locator('.split-button').click();
    await expect(page.getByTestId('note-preview')).toBeVisible();
    await editor.press('Control+a');
    const area = (await editor.boundingBox())!;
    const hint = page.locator('.image-drop-hint');
    const drag = async (
      type: 'dragEnter' | 'dragOver' | 'drop' | 'dragCancel',
      x = area.x + 8,
      y = area.y + 12,
    ) =>
      cdp.send('Input.dispatchDragEvent', {
        type,
        x,
        y,
        data: { items: [], files: paths, dragOperationsMask: 1 },
      });
    await drag('dragEnter');
    await drag('dragOver');
    await expect(hint).toBeVisible();
    await expect(hint).toContainText('JPEG');
    await expect(hint).toContainText('2');
    await page.locator('.sheet-panes').screenshot({ path: info.outputPath('hover.png') });
    const bounds = await hint.boundingBox();
    const scroller = await page.locator('.source-pane .cm-scroller').boundingBox();
    expect(bounds?.width).toBeCloseTo(scroller!.width, 0);
    expect(bounds?.height).toBeCloseTo(scroller!.height, 0);
    await expect(page.locator('.image-drop-caret')).toBeVisible();
    expect(await contents()).toBe(text);
    const preview = (await page.getByTestId('note-preview').boundingBox())!;
    await drag('dragOver', preview.x + 10, preview.y + 10);
    await expect(hint).toBeHidden();
    await drag('dragOver', 5, 5);
    await expect(hint).toBeHidden();
    await drag('dragOver');
    await drag('drop');
    await expect(hint).toBeHidden();
    await expect.poll(contents).toContain('h=12&w=27');
    expect((await contents()).replace(/!\[\]\([^)]+\)/g, '').replace(/\n/g, '')).toBe(text);
    await editor.press('Control+z');
    await expect.poll(contents).toBe(text);
    // Closing the last editor removes its capture listeners. A file released
    // on the welcome area must still leave the browser on this notebook.
    await page.locator('button.close-note').click();
    const blank = page.locator('.empty-editor');
    await expect(blank).toBeVisible();
    const url = page.url();
    const box = (await blank.boundingBox())!;
    const point = [box.x + 25, box.y + 25] as const;
    await drag('dragEnter', ...point);
    await drag('dragOver', ...point);
    await drag('drop', ...point);
    await expect(blank).toBeVisible();
    await expect(page).toHaveURL(url);
    await cdp.detach();
  });
});
