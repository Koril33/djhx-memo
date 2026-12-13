import {
  h,
  render,
  t,
  theme,
  preference,
  pages,
  listPages,
  btn,
  http,
  time,
} from './ui.js';
import {
  welcome,
  frame,
  screen,
  list,
  confirmation,
  invitation,
} from './views.js';
const $ = (q) => document.querySelector(q);
const app = $('#app'),
  dialog = $('#dialog');
let session = '',
  binding = '',
  timer,
  setup = false,
  active = false,
  busy = false,
  pending,
  model,
  result,
  view,
  serial = 0;
function message(failure) {
  return (
    {
      denied: t(
        '凭据不正确或已失效，请核对后重试。',
        'Check your credentials and try again.',
      ),
      expired: t(
        '管理会话已失效，请重新登录。',
        'Session expired. Sign in again.',
      ),
      invalid: t(
        '请检查填写的格式和数值范围。',
        'Check formats and allowed ranges.',
      ),
      changed: t(
        '记录已变化，请刷新核对后再操作。',
        'Record changed. Refresh before continuing.',
      ),
      limited: t(
        '尝试过多，请稍后再试。',
        'Too many attempts. Try again later.',
      ),
      origin: t(
        '请从配置的管理地址访问。',
        'Use the configured admin address.',
      ),
    }[failure?.code] ||
    t(
      '无法确认结果，请刷新核对后再操作。',
      'Result unknown. Refresh and verify before retrying.',
    )
  );
}
async function api(action, data = {}) {
  const headers = { 'Content-Type': 'application/json', 'X-Memo-Admin': '1' };
  if (session) headers['X-Memo-Admin-Session'] = session;
  if (binding) headers['X-Memo-Admin-Binding'] = binding;
  const response = await fetch('./api/' + action, {
    method: 'POST',
    headers,
    body: JSON.stringify(data),
    credentials: http ? 'omit' : 'same-origin',
    redirect: 'error',
    cache: 'no-store',
    signal: AbortSignal.timeout(15000),
  });
  const out = await response.json();
  if (!response.ok) throw { code: out.error };
  return out;
}
function close(refresh = false) {
  const issued = !!$('#code');
  dialog.close();
  dialog.replaceChildren();
  pending = null;
  if (issued && refresh) load();
}
function signIn(err = '') {
  serial++;
  active = false;
  model = result = null;
  session = binding = '';
  clearTimeout(timer);
  close();
  render(app, welcome(setup, err));
}
function enter(out) {
  setup = false;
  active = true;
  session = out.session || '';
  binding = out.binding || '';
  clearTimeout(timer);
  timer = setTimeout(
    () => signIn(message({ code: 'expired' })),
    http ? 1800000 : 28800000,
  );
}
function route() {
  const [key, params] = location.hash.slice(1).split('?');
  const query = new URLSearchParams(params);
  return {
    page: pages.includes(key) ? key : 'home',
    query: (query.get('q') || '').slice(0, 64),
    offset:
      Math.max(0, Math.min(400000, parseInt(query.get('p'), 10) || 0)) * 25,
  };
}
function search(query, offset) {
  const target =
    '#' + view.page + '?' + new URLSearchParams({ q: query, p: offset / 25 });
  if (location.hash === target) load();
  else location.hash = target;
}
async function load(feedback = '', error = false) {
  const id = ++serial;
  close();
  app.setAttribute('aria-busy', 'true');
  try {
    if (!active) {
      setup = !(await api('state')).ready;
      if (id !== serial) return;
      if (setup || http) {
        signIn();
        return;
      }
      const info = await api('bind');
      if (id !== serial) return;
      enter(info);
    }
    const current = route();
    const d = await api('overview');
    const rows = listPages.includes(current.page)
      ? await api(current.page, {
          query: current.query,
          offset: current.offset,
        })
      : null;
    if (serial !== id) return;
    view = current;
    model = d;
    result = rows;
    render(app, frame(view.page, d));
    render(
      $('#view'),
      rows
        ? list(view.page, d, rows, view.query, view.offset)
        : screen(view.page, d),
    );
    $('#feedback').textContent = feedback;
    if (error) $('#feedback').setAttribute('role', 'alert');
    $('h1').focus({ preventScroll: true });
    window.scrollTo(0, 0);
  } catch (failure) {
    if (serial !== id) return;
    if (failure.code === 'expired') signIn(active ? message(failure) : '');
    else
      render(
        app,
        h`<main class="waiting" role="alert">${message(failure)}${btn('refresh', t('重新读取', 'Reload'))}</main>`,
      );
  } finally {
    if (id === serial || !active) app.removeAttribute('aria-busy');
  }
}
function openConfirm(action, index) {
  const row = result?.rows[index];
  const data = {};
  if (row) {
    if (action === 'cancel') data.id = row.id;
    else {
      data.version = row.version;
      data.user = row.user || row.id;
      if (row.user) data.id = row.id;
    }
  }
  if (action === 'revokeAll')
    Object.assign(data, {
      version: String(model.policy.revision),
      value: model.stats.shares,
    });
  pending = { action, data };
  render(dialog, confirmation(action, row, model));
  dialog.showModal();
}
async function execute(action, data) {
  if (busy) return;
  busy = true;
  const id = serial;
  const submit =
    $('dialog[open] button:not([type=button])') ||
    $('main button[type=submit]');
  if (submit) submit.disabled = true;
  try {
    const out = await api(action, data);
    if (id !== serial) return;
    switch (action) {
      case 'setup':
      case 'login':
        enter(out);
        await load();
        break;
      case 'logout':
        signIn();
        break;
      case 'password':
        signIn(
          t('密码已更新，请重新登录。', 'Password changed. Sign in again.'),
        );
        break;
      case 'diagnose':
        $('#diagnosis').textContent =
          (out.ok
            ? t('快速检查通过', 'Quick check passed')
            : t(
                '检查异常，请在主机复核数据库。',
                'Check failed. Inspect the database on the host.',
              )) +
          ' · ' +
          time(out.time);
        break;
      case 'issue':
        // Show the single-use secret immediately, even if refreshing the list fails.
        pending = null;
        render(dialog, invitation(out));
        $('#code').select();
        break;
      default:
        await load(t('已保存', 'Saved'));
    }
  } catch (failure) {
    if (id !== serial) return;
    if (failure.code === 'expired') signIn(message(failure));
    else if (
      ['changed', 'unavailable', undefined].includes(failure.code) &&
      active
    ) {
      await load(message(failure), true);
    } else {
      const el = $('dialog[open] [role=alert]') || $('#feedback');
      if (el) {
        el.setAttribute('role', 'alert');
        el.textContent = message(failure);
      }
    }
  } finally {
    busy = false;
    if (submit) submit.disabled = false;
  }
}
document.addEventListener('submit', (e) => {
  e.preventDefault();
  if (busy) return;
  const form = e.target,
    fields = Object.fromEntries(new FormData(form));
  if (form.id === 'search') {
    search(fields.query.trim(), 0);
    return;
  }
  if (form.id === 'policy') {
    const policy = { ...model.policy };
    for (const el of form.elements) {
      if (!el.name || el.disabled) continue;
      policy[el.name] =
        el.type === 'checkbox'
          ? el.checked
          : el.type === 'number'
            ? el.valueAsNumber
            : el.value.trim();
    }
    execute('settings', { policy });
  } else if (form.id === 'confirm') {
    const { action, data } = pending;
    if ('value' in fields) data.value = Number(fields.value);
    execute(action, data);
  } else if (form.id === 'password' || form.id === 'auth') {
    if (fields.email) fields.email = fields.email.trim();
    if (fields.code) fields.code = fields.code.trim();
    if (
      (setup || form.id === 'password') &&
      ([...fields.password].length < 12 || [...fields.password].length > 128)
    ) {
      $('#feedback').textContent = t(
        '密码长度应为 12 至 128 个字符。',
        'Use 12 to 128 characters.',
      );
      return;
    }
    execute(
      form.id === 'password' ? 'password' : setup ? 'setup' : 'login',
      fields,
    );
  }
});
document.addEventListener('click', async (e) => {
  const button = e.target.closest('[data-action]');
  if (!button) {
    if (!e.target.closest('#sidebar') || e.target.closest('a'))
      $('#sidebar')?.classList.remove('show');
    return;
  }
  const [key, i] = button.dataset.action.split('/');
  if (busy) return;
  switch (key) {
    case 'theme':
      preference(key);
      break;
    case 'language':
      preference(key);
      if (active) load();
      else signIn();
      break;
    case 'menu':
      $('#sidebar').classList.toggle('show');
      break;
    case 'refresh':
      load();
      break;
    case 'logout':
    case 'diagnose':
      execute(key, {});
      break;
    case 'prev':
    case 'next':
      search(view.query, view.offset + (key === 'next' ? 25 : -25));
      break;
    case 'close':
      close(true);
      break;
    case 'copy': {
      const code = $('#code'),
        status = $('dialog [role=status]');
      code.select();
      try {
        await navigator.clipboard.writeText(code.value);
        status.textContent = t('已复制', 'Copied');
      } catch {
        status.textContent = t(
          '已选中，请手动复制。',
          'Selected. Copy manually.',
        );
      }
      break;
    }
    default:
      openConfirm(key, i);
  }
});
dialog.addEventListener('cancel', (event) => {
  event.preventDefault();
  if (!busy) close(true);
});
document.addEventListener('keydown', (event) => {
  if (event.key === 'Escape') $('#sidebar')?.classList.remove('show');
});
window.addEventListener('hashchange', () => {
  if (active) load();
});
window.addEventListener('pagehide', () => {
  signIn();
  app.replaceChildren();
});
window.addEventListener('pageshow', (event) => {
  if (event.persisted) load();
});
// Refresh read-only panels without taking focus, moving the page, dismissing
// dialogs or replacing an editable form. Never replay an administrative write.
function canRefresh() {
  return (
    active &&
    !busy &&
    !document.hidden &&
    !dialog.open &&
    !app.hasAttribute('aria-busy') &&
    !!$('#view') &&
    ['home', 'sync', 'status', 'resources'].includes(view?.page) &&
    !$('#view').contains(document.activeElement) &&
    !window.getSelection()?.toString()
  );
}
setInterval(async () => {
  if (!canRefresh()) return;
  const id = serial;
  try {
    const d = await api('overview');
    if (id !== serial || !canRefresh()) return;
    model = d;
    render($('#view'), screen(view.page, d));
    $('.refresh small').textContent =
      t('更新于 ', 'Updated ') + time(d.now, true);
    $('.bar strong').textContent = d.policy.name;
    if ($('#feedback').dataset.stale) $('#feedback').textContent = '';
  } catch (failure) {
    if (id !== serial || !active) return;
    if (failure.code === 'expired') {
      signIn(message(failure));
      return;
    }
    const note = $('#feedback');
    if (note) {
      note.dataset.stale = 'true';
      note.setAttribute('role', 'alert');
      note.textContent = t(
        '刷新失败，仍显示上次读取的数据。',
        'Refresh failed. Showing previous data.',
      );
    }
  }
}, 30000);
theme();
load();
