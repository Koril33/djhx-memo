import { randomUUID } from 'node:crypto';
import { expect, test } from '@playwright/test';
import { authenticate, operation, send } from './support';

test('long split snapshots preserve unrelated blocks, current task offsets and cross-block definitions', async ({
  page,
  context,
}) => {
  test.setTimeout(60_000);
  const session = await authenticate(context);
  const name = 'Long ' + randomUUID();
  const source = [
    '# ' + name,
    'Editable start',
    '- [ ] Task',
    '[global][ref]',
    '~~~md\n# hidden\n~~~',
    'A | B\n--- | ---\nC | D',
    ...Array.from(
      { length: 660 },
      (_, i) => '## Section ' + i + '\n\n' + '复核长文 🪴 mixed text. '.repeat(10),
    ),
    'Conclusion\n===',
    '[ref]: https://example.invalid/local',
  ].join('\n\n');
  const [created] = await send(context.request, session, [operation(randomUUID(), '0', source)]);
  expect(created.status).toBe('accepted');
  const workers: string[] = [];
  page.on('worker', (w) => workers.push(w.url()));
  await page.goto('/app/');
  await page.getByTestId('note-row').filter({ hasText: name }).click();
  await page.locator('.mode-switch .split-button').click();
  const article = page.locator('article.markdown-preview');
  const end = article.locator('h1').last();
  await expect(end).toHaveText('Conclusion');
  expect(workers.some((url) => url.includes('projection-worker'))).toBeTruthy();
  await expect(article.locator('a')).toHaveAttribute('href', 'https://example.invalid/local');
  const saved = await article.locator('table').elementHandle();
  const p = article.locator('p').filter({ hasText: 'Editable start' });
  const task = article.locator('[data-task-line]');
  const version = await task.getAttribute('data-preview-version');
  const from = await end.getAttribute('data-source-from');
  const line = page.locator('.cm-line').filter({ hasText: 'Editable start' });
  await line.click();
  await page.keyboard.press('End');
  await page.keyboard.insertText('plus');
  await expect(p).toHaveText('Editable startplus');
  await expect(end).toHaveAttribute('data-source-from', String(Number(from) + 4));
  await expect(task).not.toHaveAttribute('data-preview-version', version!);
  await expect(task).toHaveAttribute('data-task-line', '4');
  expect(await saved?.evaluate((node) => node.isConnected)).toBe(true);
  await page.keyboard.press('Control+z');
  await expect(p).toHaveText('Editable start');
  await expect(end).toHaveAttribute('data-source-from', from!);
  await task.click();
  await expect(task).toHaveAttribute('aria-checked', 'true');
  await page.getByRole('button', { name: /^(Outline|目录)$/ }).click();
  const headings = page.locator('.outline-heading');
  await expect(headings).toHaveCount(662);
  await expect(headings.last()).toHaveText('Conclusion');
  await headings.last().click();
  await expect(page.locator('.cm-line').filter({ hasText: 'Conclusion' })).toBeInViewport();
  await expect(end).toBeInViewport();
});
