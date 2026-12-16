import { expect, type Page } from '@playwright/test';
import { account } from './support';

export async function loginUI(page: Page, user = account()) {
  await page.goto('/app/');
  await page.getByTestId('auth-user').fill(user.username);
  await page.getByTestId('auth-password').fill(user.password);
  await page.getByTestId('auth-submit').click();
  await expect(page.getByTestId('new-note')).toBeVisible();
}

export function nextSave(page: Page, text: string) {
  return page.waitForResponse((response) => {
    const request = response.request();
    if (new URL(response.url()).pathname !== '/web-api/v1/sync/push' || request.method() !== 'POST')
      return false;
    const submitted = request.postDataJSON() as { ops: { content: string }[] };
    return submitted.ops.some(({ content }) => content === text);
  });
}
