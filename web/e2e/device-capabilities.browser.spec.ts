import { expect, test } from '@playwright/test';

function gate() {
  let release!: () => void;
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  return { held, release };
}

for (const action of ['read', 'read error', 'remove', 'quota'] as const) {
  test('late permissions preserve the active settings request: ' + action, async ({ page }) => {
    const capabilities = gate();
    const device = gate();
    const current = { id: 'web', name: 'Current browser', last_seen_at: null, revoked_at: null };
    const revoked = {
      id: 'old',
      name: 'Old browser',
      last_seen_at: null,
      revoked_at: '2026-01-01T00:00:00Z',
      can_remove: true,
    };
    let reads = 0;
    let removed = false;
    await page.route('**/web-api/**', async (route) => {
      const path = new URL(route.request().url()).pathname;
      if (path === '/web-api/session') {
        return route.fulfill({
          json: {
            username: 'Reader',
            user_id: 'user',
            device_id: current.id,
            epoch: 'epoch',
            session_tag: 'session',
            protocol_version: 2,
          },
        });
      }
      if (path === '/web-api/notes') {
        return route.fulfill({ json: { notes: [], next_cursor: null } });
      }
      if (path === '/web-api/v1/sync/status') {
        await capabilities.held;
        return route.fulfill({
          json: { epoch: 'epoch', head_seq: '0', capabilities: ['note_share_v1', 'attachments_v1'] },
        });
      }
      if (path === '/web-api/v1/attachments/limits') {
        return route.fulfill({ json: { quota_bytes: 8192, stored_bytes: 4096, uploads_enabled: true } });
      }
      if (path === '/web-api/v1/devices' && route.request().method() === 'GET') {
        const first = ++reads === 1;
        if (first && action !== 'remove') await device.held;
        if (first && action === 'read error') {
          return route.fulfill({
            status: 503,
            json: { error: { code: 'UNAVAILABLE', retryable: true } },
          });
        }
        return route.fulfill({ json: { devices: removed ? [current] : [current, revoked] } });
      }
      if (path === '/web-api/v1/devices/old/record' && route.request().method() === 'DELETE') {
        await device.held;
        removed = true;
        return route.fulfill({ status: 204 });
      }
      return route.abort();
    });

    try {
      await page.goto('/app/');
      await page.getByTestId('account-settings').click();
      await page.getByTestId('account-open').click();
      if (action === 'quota') {
        const meter = page.getByRole('dialog').locator('meter');
        await expect(page.getByTestId('devices-tab')).toBeVisible();
        await expect(meter).toHaveCount(0);
        capabilities.release();
        await expect(meter).toHaveAttribute('value', '4096');
        await expect(meter).toHaveAttribute('max', '8192');
        return;
      }
      const pending = page.waitForRequest(
        action === 'remove' ? '**/web-api/v1/devices/old/record' : '**/web-api/v1/devices',
      );
      await page.getByTestId('devices-tab').click();
      const dialog = page.getByRole('dialog');
      const rows = dialog.getByTestId('device-list').getByRole('listitem');
      if (action === 'remove') {
        await expect(rows).toHaveCount(2);
        page.once('dialog', (prompt) => prompt.accept());
        await dialog.getByRole('button', { name: /^(Remove record|删除记录)$/ }).click();
      }
      await pending;
      const refresh = dialog.getByRole('button', { name: /^(Refresh|刷新)$/ });
      await expect(refresh).toBeDisabled();
      capabilities.release();
      // The header updates in the same render that propagates the new share permissions.
      await expect(page.locator('.account-status')).toHaveText(/Connected|已连接/);
      await expect(refresh).toBeDisabled();
      device.release();
      if (action === 'read error') {
        const error = dialog.getByRole('alert');
        await expect(error).toBeVisible();
        await error.getByRole('button', { name: /Retry|重试/ }).click();
        await expect(error).toHaveCount(0);
      }
      if (action === 'remove') {
        await expect(dialog.getByRole('status')).toContainText(/Device record removed|设备记录已删除/);
      }
      await expect(rows).toHaveCount(action === 'remove' ? 1 : 2);
      await expect(rows.first()).toContainText(current.name);
      await expect(refresh).toBeEnabled();
      expect(reads).toBe(action === 'read' ? 1 : 2);
    } finally {
      capabilities.release();
      device.release();
    }
  });
}
