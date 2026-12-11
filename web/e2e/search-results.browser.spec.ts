import { expect, test } from '@playwright/test';

test.beforeEach(async ({ page }) => {
  const titles = ['Checklist A', 'Checklist B'];
  const notes = titles.map((title, index) => ({
    id: `00000000-0000-4000-8000-00000000000${index}`,
    title,
    content: [
      title,
      'Check again',
      ...Array.from({ length: 450 }, (_, i) => 'Paragraph ' + i),
    ].join('\n'),
    snippet: 'Check again',
    title_segments: [
      { text: 'Check', hit: true },
      { text: title.slice(5), hit: false },
    ],
    segments: [
      { text: 'Check', hit: true },
      { text: ' again', hit: false },
    ],
    hit_count: 2,
    rev: '1',
    seq: String(index + 1),
    deleted: false,
    purged: false,
    conflict: null,
    created_at: '2026-01-01T00:00:00Z',
    updated_at: '2026-01-01T00:00:00Z',
  }));
  await page.route('**/web-api/**', async (route) => {
    const url = new URL(route.request().url());
    const path = url.pathname;
    if (path === '/web-api/session') {
      await route.fulfill({
        json: {
          username: 'Reader',
          user_id: 'user',
          device_id: 'device',
          epoch: 'epoch',
          session_tag: 'session',
          protocol_version: 2,
        },
      });
    } else if (path === '/web-api/v1/sync/status') {
      await route.fulfill({ json: { epoch: 'epoch', head_seq: '2', capabilities: [] } });
    } else if (path === '/web-api/notes') {
      const rows = url.searchParams.get('query')
        ? notes
        : notes.map((note) => ({
            ...note,
            title_segments: [],
            segments: [],
            hit_count: 0,
          }));
      await route.fulfill({ json: { notes: rows, next_cursor: null } });
    } else {
      const note = notes.find((item) => path === '/web-api/notes/' + item.id);
      if (note) await route.fulfill({ json: note });
      else await route.abort();
    }
  });
});

test('account search renders server matches and supports keyboard navigation', async ({ page }) => {
  await page.goto('/app/');
  const search = page.getByTestId('search-notes');
  const rows = page.getByTestId('note-row');
  await expect(rows).toHaveCount(2);
  await expect(rows.locator('mark')).toHaveCount(0);
  await search.fill('Check');
  await expect(rows.first().locator('.note-row-title mark')).toHaveText('Check');
  await expect(rows.first().locator('.note-excerpt mark')).toHaveText('Check');
  await expect(rows.first().locator('.row-meta')).toContainText(/2 matches|2 条匹配/);
  await search.press('ArrowDown');
  await expect(rows.first()).toBeFocused();
  await rows.first().press('ArrowDown');
  await expect(rows.nth(1)).toBeFocused();
  await rows.nth(1).press('Enter');
  await expect(page.getByTestId('editor-source').locator('.cm-content')).toContainText(
    'Checklist B',
  );
});

for (const width of [1440, 390]) {
  test(`restores the source viewport and selection at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await page.goto('/app/');
    const rows = page.getByTestId('note-row');
    const content = page.locator('.cm-content');
    const back = page.getByTestId('back-to-list');
    const firstLine = () =>
      page.locator('.cm-scroller').evaluate((scroller) => {
        const top = scroller.getBoundingClientRect().top;
        return [...scroller.querySelectorAll('.cm-line')].find(
          (line) => line.getBoundingClientRect().bottom > top,
        )?.textContent;
      });
    await rows.first().click();
    await content.click();
    const scroller = page.locator('.cm-scroller');
    await scroller.evaluate((node) => {
      node.scrollTop = node.scrollHeight;
    });
    const last = content.locator('.cm-line').filter({ hasText: /^Paragraph 449$/ });
    await last.evaluate((line) => {
      const text = line.firstChild!;
      window.getSelection()!.setBaseAndExtent(text, text.textContent!.length, text, 0);
    });
    const selected = () => page.evaluate(() => window.getSelection()?.toString());
    await expect.poll(selected).toBe('Paragraph 449');
    await expect.poll(firstLine).toMatch(/^Paragraph 4\d\d$/);
    const anchor = await firstLine();
    if (width === 390) await back.click();
    await rows.nth(1).click();
    await expect(content).toContainText('Checklist B');
    if (width === 390) await back.click();
    await rows.first().click();
    await expect.poll(firstLine).toBe(anchor);
    await content.focus();
    await expect.poll(selected).toBe('Paragraph 449');
    expect(
      await page.evaluate(() => {
        const range = window.getSelection()!;
        return range.anchorOffset > range.focusOffset;
      }),
    ).toBe(true);
    await expect.poll(firstLine).toBe(anchor);
  });
}

test('restores the preview scroll and clears stale positions after a new revision', async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 800 });
  await page.goto('/app/');
  const rows = page.getByTestId('note-row');
  await rows.first().click();
  await page.getByTestId('preview-mode').click();
  const preview = page.getByTestId('note-preview');
  await preview.evaluate((node) => {
    node.scrollTop = 190;
  });
  const scroll = () => preview.evaluate((node) => node.scrollTop);
  await expect.poll(scroll).toBe(190);
  const back = page.getByTestId('back-to-list');
  await back.click();
  await rows.nth(1).click();
  await expect(preview).toContainText('Checklist B');
  await back.click();
  await rows.first().click();
  await expect.poll(scroll).toBe(190);
  await back.click();
  await rows.nth(1).click();
  await expect(preview).toContainText('Checklist B');
  await page.route('**/notes/00000000-0000-4000-8000-000000000000', (route) =>
    route.fulfill({
      json: {
        id: '00000000-0000-4000-8000-000000000000',
        rev: '2',
        content: 'New revision\n\n' + 'Long paragraph.\n\n'.repeat(450),
      },
    }),
  );
  await back.click();
  await rows.first().click();
  await expect(preview).toContainText('New revision');
  await expect.poll(scroll).toBe(0);
});
