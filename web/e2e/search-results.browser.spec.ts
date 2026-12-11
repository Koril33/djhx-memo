import { expect, test } from '@playwright/test';

test('account search renders server matches and supports keyboard navigation', async ({ page }) => {
  const titles = ['Checklist A', 'Checklist B'];
  const notes = titles.map((title, index) => ({
    id: `00000000-0000-4000-8000-00000000000${index}`,
    title,
    content: title + '\nCheck again',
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
