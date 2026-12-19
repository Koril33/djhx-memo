import { createHash, randomUUID } from 'node:crypto';
import { expect, test } from '@playwright/test';
import { authenticate, operation, send, writeHeaders } from './support';

test('folds nested headings and saves a numbered PNG archive in one action', async ({
  context,
  page,
}) => {
  const session = await authenticate(context);
  const name = 'Fold ' + randomUUID();
  const source = '# ' + name + '\n\n## A\n\n### Child\n\n' + 'text\n\n'.repeat(120) + '## B';
  const [result] = await send(context.request, session, [operation(randomUUID(), '0', source)]);
  expect(result.status).toBe('accepted');
  await page.goto('/app/');
  await page.getByTestId('note-row').filter({ hasText: name }).click();
  const toggle = page.getByRole('button', { name: /^(Outline|目录)$/ });
  await toggle.click();
  const headings = page.locator('.outline-heading');
  await expect(headings).toHaveCount(4);
  const fold = page.locator('.tree .fold').nth(1);
  await fold.click();
  await expect(fold).toHaveAttribute('aria-expanded', 'false');
  await expect(headings).toHaveText([name, 'A', 'B']);
  await fold.click();
  await expect(headings).toHaveCount(4);
  await headings.last().click();
  await expect(page.locator('.cm-line').filter({ hasText: '## B' })).toBeInViewport();
  if (await headings.first().isVisible()) {
    await expect(headings.last()).toHaveAttribute('aria-current', 'location');
    await toggle.click();
  }
  await page.getByTestId('share-note').click();
  await page.getByTestId('copy-tab').click();
  const panel = page.locator('.copy-panel');
  await panel.getByRole('button', { name: 'PNG', exact: true }).click();
  const dark = panel.getByRole('button', { name: /^(Dark|深色)$/ });
  await dark.click();
  await expect(dark).toHaveAttribute('aria-pressed', 'true');
  await expect(panel.locator('small').filter({ hasText: 'ZIP' })).toContainText('2');
  const download = page.waitForEvent('download');
  await panel.getByRole('button', { name: /Save copy|保存副本/ }).click();
  const item = await download;
  expect(item.suggestedFilename()).toMatch(/\.zip$/);
  const chunks: Buffer[] = [];
  for await (const chunk of await item.createReadStream()) chunks.push(Buffer.from(chunk));
  const bytes = Buffer.concat(chunks);
  expect(bytes.subarray(0, 2).toString()).toBe('PK');
  const first = bytes.indexOf('note-001.png');
  expect(first).toBeGreaterThan(0);
  expect(bytes.indexOf('note-002.png')).toBeGreaterThan(first);
  // Inspect actual pixels on both pages, including the cropped final page.
  let offset = 0;
  for (const name of ['note-001.png', 'note-002.png']) {
    expect(bytes.readUInt32LE(offset)).toBe(0x04034b50);
    expect(bytes.readUInt16LE(offset + 8)).toBe(0);
    const start = offset + 30 + bytes.readUInt16LE(offset + 26) + bytes.readUInt16LE(offset + 28);
    expect(bytes.subarray(offset + 30, offset + 30 + name.length).toString()).toBe(name);
    offset = start + bytes.readUInt32LE(offset + 18);
    const pixel = await page.evaluate(async (data) => {
      const img = new Image();
      const url = URL.createObjectURL(
        new Blob([Uint8Array.from(atob(data), (c) => c.charCodeAt(0))], { type: 'image/png' }),
      );
      img.src = url;
      await img.decode();
      URL.revokeObjectURL(url);
      const canvas = document.createElement('canvas');
      const ctx = canvas.getContext('2d')!;
      ctx.drawImage(img, 0, 0);
      return Array.from(ctx.getImageData(0, 0, 1, 1).data);
    }, bytes.subarray(start, offset).toString('base64'));
    expect(pixel).toEqual([31, 36, 33, 255]);
  }
});

test('keeps the visible picture after typing around repeated attachments', async ({
  context,
  page,
}) => {
  test.skip(process.env.DJHX_WEB_TEST_EXPECT_SHARING !== '1', 'Needs enabled private attachments');
  await page.setViewportSize({ width: 1440, height: 900 });
  const session = await authenticate(context);
  const png = Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGPQTlrzHwAELgI5+NDgWAAAAABJRU5ErkJggg==',
    'base64',
  );
  const digest = createHash('sha256').update(png).digest('hex');
  const path = '/web-api/v1/attachments/sha256/' + digest;
  const uploaded = await context.request.put(path, {
    headers: { ...writeHeaders(session), 'Content-Type': 'image/png' },
    data: png,
  });
  expect([200, 201]).toContain(uploaded.status());
  const name = 'Images ' + randomUUID();
  const source =
    '# ' +
    name +
    '\n\n' +
    ('![](djhx:attachment/sha256/' + digest + '?w=512&h=320)\n\n').repeat(10) +
    'Tail';
  const [result] = await send(context.request, session, [operation(randomUUID(), '0', source)]);
  expect(result.status).toBe('accepted');
  await page.goto('/app/');
  await page.getByTestId('note-row').filter({ hasText: name }).click();
  await page.locator('.mode-switch .split-button').click();
  const pane = page.getByTestId('note-preview');
  const targets = pane.locator('[data-attachment-url]');
  await expect(targets).toHaveCount(10);
  const tail = page.locator('.cm-line').filter({ hasText: 'Tail' });
  await tail.click();
  await page.keyboard.press('End');
  await pane.evaluate((el) => {
    el.dispatchEvent(new WheelEvent('wheel', { deltaY: 6500, bubbles: true }));
    el.scrollTop = el.scrollHeight;
  });
  const image = targets.last().locator('img');
  await expect(image).toBeInViewport();
  await expect.poll(() => image.evaluate((img: HTMLImageElement) => img.naturalWidth)).toBe(1);
  const saved = await image.elementHandle();
  await page.keyboard.insertText('ab');
  await expect(pane.locator('article')).toContainText('Tailab');
  await expect(image).toBeInViewport();
  expect(await image.evaluate((node, prior) => node === prior, saved)).toBe(true);
});
