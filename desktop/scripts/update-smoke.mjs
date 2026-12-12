// Run only against an isolated debug WebView2 with remote debugging explicitly enabled.
// No browser packages or privileged test commands are added to the shipped application.
import assert from 'node:assert/strict';
import { mkdir, writeFile, readFile } from 'node:fs/promises';

const endpoint = process.env.DJHX_WEBVIEW_TEST_URL ?? 'http://127.0.0.1:9224';
assert.equal(new URL(endpoint).hostname, '127.0.0.1');
const targets = await (await fetch(`${endpoint}/json/list`)).json();
const target = targets.find((item) => item.url === 'http://tauri.localhost/');
assert.ok(target, 'start the isolated native debug application first');
const socket = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((resolve, reject) => {
  socket.addEventListener('open', resolve, { once: true });
  socket.addEventListener('error', reject, { once: true });
});
let sequence = 0;
const pending = new Map();
socket.addEventListener('message', ({ data }) => {
  const message = JSON.parse(data);
  const task = pending.get(message.id);
  if (!task) return;
  pending.delete(message.id);
  clearTimeout(task.timeout);
  if (message.error) task.reject(new Error(JSON.stringify(message.error)));
  else task.resolve(message.result);
});
function send(method, params = {}) {
  return new Promise((resolve, reject) => {
    const id = ++sequence;
    const timeout = setTimeout(() => {
      pending.delete(id);
      reject(new Error(`${method} timed out`));
    }, 10000);
    pending.set(id, { resolve, reject, timeout });
    socket.send(JSON.stringify({ id, method, params }));
  });
}
async function evaluate(expression) {
  const result = await send('Runtime.evaluate', {
    expression,
    awaitPromise: true,
    returnByValue: true,
  });
  assert.ok(!result.exceptionDetails, result.exceptionDetails?.text);
  return result.result.value;
}
async function core(request) {
  const result = await evaluate(
    `window.__TAURI_INTERNALS__.invoke('core_invoke',{requestJson:${JSON.stringify(JSON.stringify(request))}}).then(JSON.parse)`,
  );
  assert.equal(result.ok, true, result.error?.code);
  return result.data;
}
async function until(expression) {
  for (let attempt = 0; attempt < 450; attempt++) {
    if (await evaluate(expression)) return;
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  throw new Error(`condition timed out: ${expression}`);
}
async function setMode(mode, expected) {
  await until(`!!document.querySelector('[data-option="policy"]:enabled')`);
  await evaluate(`(()=>{
    const selector=document.querySelector('[data-option="policy"]');
    selector.value=${JSON.stringify(mode)};
    selector.dispatchEvent(new Event('change',{bubbles:true}));
  })()`);
  await until(
    `window.__TAURI_INTERNALS__.invoke('update_invoke',{action:'snapshot'}).then(JSON.parse).then(s=>!s.operation_pending && (${expected}))`,
  );
}
let fixture;
let priorPreferences;
try {
  await until(
    `!!document.querySelector('.app-shell[aria-busy="false"] .rail-bottom .rail-button[aria-label]')`,
  );
  const runtime = await evaluate(`window.__TAURI_INTERNALS__.invoke('runtime_info')`);
  const expectedVersion = JSON.parse(
    await readFile(new URL('../../config/release.json', import.meta.url), 'utf8'),
  ).version;
  assert.equal(runtime.version, expectedVersion);
  assert.equal(runtime.linux, false);
  assert.equal(runtime.debug_http, true, 'use the isolated debug build');
  priorPreferences = await evaluate(
    `window.__TAURI_INTERNALS__.invoke('update_invoke',{action:'snapshot'}).then(JSON.parse)`,
  );
  const current = await core({ action: 'state' });
  assert.equal(current.profile.kind, 'local');
  assert.equal(current.profiles.length, 1, 'use an isolated empty profile');
  assert.equal((await core({ action: 'list', deleted: true })).length, 0);
  const managed = priorPreferences.target === 'system-managed';
  if (!managed) assert.equal(priorPreferences.target, 'windows-x86_64-nsis');
  assert.ok(priorPreferences.service_id && Number.isSafeInteger(priorPreferences.revision));
  assert.equal((await core({ action: 'list' })).length, 0, 'use a fresh isolated identifier');
  fixture = await core({
    action: 'create',
    request_id: crypto.randomUUID(),
    content: 'Windows updater synthetic note 中文😀',
  });
  await evaluate(`document.querySelector('.rail-bottom .rail-button[aria-label]').click()`);
  await until(`!!document.querySelector('.settings-dialog')`);
  await evaluate(`(()=>{
    const row=document.querySelector('[data-category="updates"]');
    if(row.getClientRects().length) row.click();
    else {
      const selector=document.querySelector('.compact-settings[aria-label]');
      selector.value='updates';
      selector.dispatchEvent(new Event('change',{bubbles:true}));
    }
  })()`);
  await until(`!!document.querySelector('[data-page="updates"] .update-overview')`);
  if (managed) {
    await until(`!!document.querySelector('[data-channel="system-managed"]')`);
    assert.equal(
      await evaluate(
        `!!document.querySelector('select[data-option="policy"], [data-action="install-update"], [data-action="check-update"], [data-action="restart-update"]')`,
      ),
      false,
    );
    assert.equal(
      await evaluate(`document.querySelector('.update-identity').textContent.includes('Linux')`),
      false,
    );
  } else {
    await setMode('notify', "s.auto_check && s.download_policy==='notify'");
    await setMode('manual', "!s.auto_check && s.download_policy==='notify'");
    await until(
      `!!document.querySelector('[data-page="updates"] [data-action="check-update"]:enabled')`,
    );
    // Never invoke a primary action by position. The ready action would run an installer.
    await evaluate(`document.querySelector('[data-action="check-update"]:enabled').click()`);
    await until(`!!document.querySelector('[data-action="check-update"]:enabled')`);
    await until(
      `window.__TAURI_INTERNALS__.invoke('update_invoke',{action:'snapshot'}).then(JSON.parse).then(s=>!s.operation_pending && s.phase!=='checking')`,
    );
  }
  const state = await evaluate(
    `window.__TAURI_INTERNALS__.invoke('update_invoke',{action:'snapshot'}).then(JSON.parse)`,
  );
  assert.equal((await core({ action: 'get', id: fixture.id })).content, fixture.content);
  assert.equal(state.service_id, priorPreferences.service_id);
  assert.ok(state.revision > priorPreferences.revision);
  if (managed) {
    assert.equal(state.target, 'system-managed');
    assert.equal(state.operation_pending, false);
    assert.equal(state.can_install, false);
    assert.equal(state.can_download, false);
    assert.equal(state.automatic_action, null);
    assert.equal(state.auto_check, priorPreferences.auto_check);
    assert.equal(state.download_policy, priorPreferences.download_policy);
  } else {
    assert.ok(['failed', 'up_to_date', 'available', 'ready'].includes(state.phase));
  }
  assert.equal(await evaluate(`document.documentElement.scrollWidth<=innerWidth`), true);
  const image = await send('Page.captureScreenshot', { format: 'png' });
  const folder = new URL('../../.local/update-smoke/', import.meta.url);
  await mkdir(folder, { recursive: true });
  await writeFile(new URL('windows-updates.png', folder), Buffer.from(image.data, 'base64'));
  console.log(
    (managed
      ? 'PASS isolated WebView2: externally managed channel, no automatic check or install, local note preserved. '
      : 'PASS isolated WebView2: update settings, persisted preferences, manual check and local note preservation. ') +
      state.phase +
      '/' +
      state.error,
  );
} finally {
  if (priorPreferences?.target === 'windows-x86_64-nsis' && fixture)
    await evaluate(
      `window.__TAURI_INTERNALS__.invoke('update_invoke',{action:'preferences',autoCheck:${priorPreferences.auto_check},downloadPolicy:${JSON.stringify(priorPreferences.download_policy)}})`,
    );
  if (fixture) {
    const n = await core({ action: 'get', id: fixture.id });
    const t = await core({
      action: 'set_deleted',
      id: n.id,
      expected_generation: n.generation,
      deleted: true,
    });
    await core({ action: 'purge', id: t.id, expected_generation: t.generation });
  }
  socket.close();
}
