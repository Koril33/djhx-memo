// Run only against a disposable, unclaimed instance on the local loopback.
// The one-time proof comes from stdin. Never print it, a password or a DOM dump.
const { createRequire } = require('node:module');
const { resolve } = require('node:path');
const { randomBytes } = require('node:crypto');
const { readFileSync } = require('node:fs');
const { strict: assert } = require('node:assert');
const browserTypes = createRequire(
  resolve(__dirname, '../../web/package.json'),
)('playwright');
const screens = [
  'home',
  'users',
  'devices',
  'invites',
  'sync',
  'images',
  'shares',
  'status',
  'resources',
  'alerts',
  'alerts?tab=rules',
  'alerts?tab=channels',
  'invites?filter=history',
  'backup',
  'tasks',
  'diagnose',
  'access',
  'audit',
  'basic',
  'site',
  'registration',
  'features',
  'system',
];

async function run() {
  const address = new URL(process.argv[2]);
  assert(['http:', 'https:'].includes(address.protocol));
  assert(['127.0.0.1', '[::1]'].includes(address.hostname));
  assert.equal(address.href, address.origin + '/');
  assert(!process.stdin.isTTY);
  const claim = readFileSync(0, 'utf8').trim();
  assert(/^[A-Za-z0-9_-]{32,128}$/.test(claim));
  const password = randomBytes(24).toString('hex');
  const email = 'owner@example.test';
  for (const [engine, width, locale] of [
    ['chromium', 1440, 'zh-CN'],
    ['firefox', 1280, 'en-US'],
    ['webkit', 375, 'zh-CN'],
  ]) {
    const browser = await browserTypes[engine].launch();
    try {
      const context = await browser.newContext({
        viewport: { width, height: 900 },
        locale,
        ignoreHTTPSErrors: true,
      });
      const page = await context.newPage();
      page.setDefaultTimeout(12000);
      const errors = [];
      page.on('pageerror', (e) => errors.push(e.name));
      const waitForView = () => page.locator('#view').waitFor();
      const click = (key) =>
        page.locator('[data-action="' + key + '"]').click();
      const input = (k, value) =>
        page.locator('[name="' + k + '"]').fill(value);
      const login = async (username) => {
        await input('username', username);
        await input('password', password);
        await page.locator('#auth button').click();
        await waitForView();
      };
      await page.goto(address.origin + '/admin');
      await page.locator('#auth').waitFor();
      if (engine === 'chromium') {
        await input('code', claim);
        await input('email', email);
        await login('owner');
      } else await login(email);
      await page.reload();
      if (address.protocol === 'http:') await login('owner');
      else await waitForView();
      for (const key of screens) {
        const response = page.waitForResponse((r) =>
          r.url().endsWith('/api/overview'),
        );
        await page.goto(address.origin + '/admin/#' + key);
        assert((await response).ok());
        await page.waitForFunction(
          () =>
            !document.querySelector('#app').hasAttribute('aria-busy') &&
            !!document.querySelector('#view'),
        );
        assert((await page.locator('#view').innerText()).trim());
        assert(
          await page.evaluate(() =>
            [
              ...document.querySelectorAll(
                'main, .work, .scroll, form, table, td',
              ),
            ].every((node) => node.scrollWidth <= node.clientWidth + 3),
          ),
        );
      }
      const theme = page.locator('[data-action="theme"]');
      const oldLabel = await theme.getAttribute('aria-label');
      await click('theme');
      assert.notEqual(oldLabel, await theme.getAttribute('aria-label'));
      await click('language');
      await page.waitForFunction(
        () => !document.querySelector('#app').hasAttribute('aria-busy'),
      );
      await page.locator('a[href="#basic"]').last().click();
      await input('name', '<em>试用实例</em>');
      await page.locator('#policy button').click();
      await page.locator('#feedback:not(:empty)').waitFor();
      assert.equal(
        await page.locator('.bar strong').innerText(),
        '<em>试用实例</em>',
      );
      await page.goto(address.origin + '/admin/#invites');
      await click('issue');
      await page.locator('#confirm button:not([type=button])').click();
      await page.locator('#code').waitFor();
      await page.keyboard.press('Escape');
      await page.locator('#code').waitFor({ state: 'detached' });
      await page.locator('[data-action^="cancel/"]').first().click();
      await page.locator('#confirm button:not([type=button])').click();
      await page.locator('#feedback:not(:empty)').waitFor();
      await page.goto(address.origin + '/admin/#invites?filter=revoked');
      await page.locator('[data-action^="forget/"]').first().click();
      await page.locator('#confirm button:not([type=button])').click();
      await page.locator('#feedback:not(:empty)').waitFor();
      if (width < 600) await click('menu');
      await click('logout');
      await page.locator('#auth').waitFor();
      assert.equal(errors.length, 0);
      console.log(
        engine +
          ' passed ' +
          screens.length +
          ' screens, session, settings, invitation and logout checks',
      );
    } finally {
      await browser.close();
    }
  }
}
run().catch((error) => {
  // Playwright exception details can contain input values.
  const location =
    error.stack?.match(/admin-browser\.cjs:(\d+)/)?.[1] || 'startup';
  console.error(
    'Admin browser check failed at ' + location + ' (' + error.name + ')',
  );
  process.exitCode = 1;
});
