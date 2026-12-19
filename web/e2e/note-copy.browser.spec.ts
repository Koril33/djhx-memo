import { expect, test } from '@playwright/test';
import { randomUUID } from 'node:crypto';
import { loginUI, nextSave } from './notebook-support';
import { mkdir } from 'node:fs/promises';
import { join } from 'node:path';

test('exports a snapshot in five formats without publishing or fetching external images', async ({
  page,
}, info) => {
  test.skip(process.env.DJHX_WEB_TEST_EXPECT_SHARING !== '1', 'Needs enabled private attachments');
  await loginUI(page);
  const forbidden: string[] = [];
  await page.route('https://image.invalid/**', (route) => {
    forbidden.push('external');
    return route.abort();
  });
  page.on('request', (request) => {
    if (request.method() === 'POST' && new URL(request.url()).pathname.endsWith('/share'))
      forbidden.push('publish');
  });
  await page.getByTestId('new-note').click();
  const editor = page.getByTestId('editor-source').locator('.cm-content');
  const source = [
    '# 早安城市 · ' + randomUUID().slice(0, 8),
    '**重点** *斜体*',
    '- [x] 三端测试',
    '![外部图](https://image.invalid/sample.png)',
    '| 任务 | 日期 |',
    '| --- | --- |',
    '| 阅读 | 明天 |',
    '```ts',
    'const marker = 1',
    '```',
    '最后一行',
  ].join('\n');
  const saved = nextSave(page, source);
  await editor.fill(source);
  await editor.press('Control+s');
  expect((await saved).ok()).toBeTruthy();
  await editor.press('Control+End');
  const png = Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGPQTlrzHwAELgI5+NDgWAAAAABJRU5ErkJggg==',
    'base64',
  );
  const pick = page.waitForEvent('filechooser');
  await page.getByTestId('attach-image').click();
  const file = { name: 'pixel.png', mimeType: 'image/png', buffer: png };
  await (await pick).setFiles([file, file]);
  await expect(editor).toContainText('djhx:attachment/');
  await editor.press('Control+s');
  await expect(page.getByTestId('save-status')).toHaveText(/Saved to server|已保存/);
  await page.getByTestId('share-note').click();
  await page.getByTestId('copy-tab').click();
  const panel = page.locator('.copy-panel');
  await expect(panel).toBeVisible();
  for (const [label, ext] of [
    ['TXT', 'txt'],
    ['Markdown', 'md'],
    ['ZIP', 'zip'],
    ['PNG', 'png'],
    ['PDF', 'pdf'],
  ]) {
    await panel.getByRole('button', { name: label, exact: true }).click();
    const download = page.waitForEvent('download', { timeout: 10000 });
    await panel.getByRole('button', { name: /保存副本|Save copy/ }).click();
    const item = await download;
    expect(item.suggestedFilename()).toMatch(new RegExp('\\.' + ext + '$'));
    const dst = process.env.DJHX_WEB_TEST_COPY_OUTPUT;
    if (dst) {
      await mkdir(dst, { recursive: true });
      await item.saveAs(join(dst, info.project.name + '.' + ext));
    }
    const stream = await item.createReadStream();
    const chunks: Buffer[] = [];
    for await (const b of stream) chunks.push(Buffer.from(b));
    const bytes = Buffer.concat(chunks);
    if (ext === 'txt') {
      expect(bytes.toString()).toContain('最后一行');
      expect(bytes.toString()).not.toMatch(/djhx:attachment|https:\/\/image\.invalid/);
    } else if (ext === 'md') expect(bytes.toString()).toContain('djhx:attachment');
    else if (ext === 'png') expect(bytes.subarray(1, 4).toString()).toBe('PNG');
    else if (ext === 'zip') {
      expect(bytes.subarray(0, 2).toString()).toBe('PK');
      const zip = bytes.toString('utf8');
      expect(zip.match(/!\[[^\]]*\]\(attachments\//g)).toHaveLength(2);
    } else {
      expect(bytes.subarray(0, 5).toString()).toBe('%PDF-');
      expect(bytes.includes('/ToUnicode')).toBe(true);
    }
  }
  // An HTML example is literal text in the product. Add it only to the ZIP
  // regression fixture, separately from the hidden-destination text check.
  await page.keyboard.press('Escape');
  await expect(panel).toBeHidden();
  const original = await editor.innerText();
  const image = original.match(/!\[[^\]]*\]\(djhx:attachment\/sha256\/[^)]+\)/)?.[0];
  if (!image) throw Error('Expected a local image reference');
  const example = '<!-- ' + image + ' -->';
  // On mobile WebKit, Home may land inside a wrapped image URL. Verify the
  // complete fixture independently of the platform's navigation shortcuts.
  const expected = example + '\n\n' + original;
  const savedExample = nextSave(page, expected);
  await editor.fill(expected);
  await editor.press('Control+s');
  expect((await savedExample).ok()).toBeTruthy();
  await expect(page.getByTestId('save-status')).toHaveText(/Saved to server|已保存/);
  await page.getByTestId('share-note').click();
  await page.getByTestId('copy-tab').click();
  await panel.getByRole('button', { name: 'ZIP', exact: true }).click();
  const transfer = page.waitForEvent('download');
  await panel.getByRole('button', { name: /保存副本|Save copy/ }).click();
  const stream = await (await transfer).createReadStream();
  const chunks: Buffer[] = [];
  for await (const b of stream) chunks.push(Buffer.from(b));
  const archive = Buffer.concat(chunks).toString('utf8');
  expect(archive.includes(example)).toBeTruthy();
  expect(archive.match(/!\[[^\]]*\]\(attachments\//g)).toHaveLength(2);
  expect(forbidden).toEqual([]);
});
