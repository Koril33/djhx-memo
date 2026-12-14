import {
  h,
  themeButton,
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
import { bell } from './experience.js';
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
  if (failure?.code === 'delivery') {
    const hint = {
      resolve: t(
        '无法解析服务器地址，请核对主机名和实例 DNS。',
        'Cannot resolve the server. Check the host name and DNS.',
      ),
      destination: t(
        '目标解析到了非公网地址，无法连接。',
        'The destination resolves to a non-public address.',
      ),
      connect: t(
        '无法连接服务器，请核对端口及出站网络。',
        'Cannot connect. Check the port and outbound network.',
      ),
      smtp_greeting: t(
        '未收到 SMTP 欢迎消息。请核对端口是否要求直接 TLS。',
        'No SMTP greeting. Check whether this port requires implicit TLS.',
      ),
      smtp_tls: t(
        '直接 TLS 握手失败。请检查证书和端口，确认是否需要 STARTTLS。',
        'TLS handshake failed. Check the certificate and whether this port requires STARTTLS.',
      ),
      smtp_starttls: t(
        '无法升级到 STARTTLS。请检查证书和服务器的加密方式。',
        'STARTTLS failed. Check certificate and encryption settings.',
      ),
      smtp_auth: t(
        'SMTP 登录失败。请确认服务已开启，使用完整邮箱和客户端授权码，并检查是否支持 PLAIN 认证。',
        'SMTP login failed. Check SMTP access, the full email address, app password and PLAIN support.',
      ),
      smtp_from: t(
        '发件地址未获接受。请确认登录账号有权使用这个发件邮箱。',
        'Sender not accepted. Check that this account can send from this address.',
      ),
      smtp_recipient: t(
        '收件地址未获接受。请核对收件邮箱。',
        'Recipient not accepted. Check the destination address.',
      ),
      smtp_content: t(
        '服务器未允许提交邮件。请核对发信限制。',
        'Server did not accept message submission. Check sending limits.',
      ),
      smtp_submit: t(
        '未收到邮件提交成功的确认。请先检查收件箱及发信限制。',
        'Submission was not confirmed. Check your inbox and sending limits before retrying.',
      ),
    }[failure.stage];
    if (hint) return hint;
  }
  return (
    {
      delivery: t(
        '投递未成功，请核对公网地址、TLS、账号和服务端的接收设置。',
        'Delivery failed. Check public address, TLS, credentials and recipient.',
      ),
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
  if (!response.ok) throw { code: out.error, stage: out.stage };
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
    out.remainingMs,
  );
}
function route() {
  const [key, params] = location.hash.slice(1).split('?');
  const query = new URLSearchParams(params);
  return {
    filter: ['history', 'used', 'expired', 'revoked'].includes(
      query.get('filter'),
    )
      ? query.get('filter')
      : 'active',
    page: pages.includes(key) ? key : 'home',
    query: (query.get('q') || '').slice(0, 64),
    offset:
      Math.max(0, Math.min(400000, parseInt(query.get('p'), 10) || 0)) * 25,
  };
}
function search(query, offset) {
  const target =
    '#' +
    view.page +
    '?' +
    new URLSearchParams({ q: query, p: offset / 25, filter: view.filter });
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
      ? await api(
          current.page === 'invites' && current.filter !== 'active'
            ? 'inviteHistory'
            : current.page,
          {
            ...(current.page === 'invites' && current.filter !== 'active'
              ? { id: current.filter }
              : {}),
            query: current.query,
            offset: current.offset,
          },
        )
      : null;
    if (serial !== id) return;
    view = current;
    model = d;
    result = rows;
    render(app, frame(view.page, d));
    render(
      $('#view'),
      rows
        ? list(view.page, d, rows, view.query, view.offset, view.filter)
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
    if (action === 'cancel' || action === 'forget') data.id = row.id;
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
  if (action === 'prune') data.value = model.cleanup.prunable;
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
      case 'mailTest':
        await load(
          t(
            '已发送验证邮件，请输入邮件中的六位数字。',
            'Check your email for a six-digit code.',
          ),
        );
        $('#verifyMail input')?.focus();
        break;
      case 'hookTest':
        await load(t('Webhook 测试成功。', 'Webhook delivered.'));
        break;
      case 'verifyMail':
        await load(t('邮箱已验证。', 'Email verified.'));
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
    else if (failure.code === 'delivery' && $('#test-feedback')) {
      const feedback = $('#test-feedback');
      feedback.setAttribute('role', 'alert');
      feedback.textContent = message(failure);
      feedback.scrollIntoView({ block: 'nearest' });
    } else if (
      ['changed', 'unavailable', 'delivery', undefined].includes(
        failure.code,
      ) &&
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
function checkChannelEdits() {
  const form = $('#channels');
  const feedback = $('#test-feedback');
  if (!form || !feedback) return false;
  const dirty = [...form.elements].some((field) => {
    if (field instanceof HTMLSelectElement)
      return !field.selectedOptions[0]?.defaultSelected;
    if (!(field instanceof HTMLInputElement)) return false;
    return field.type === 'checkbox'
      ? field.checked !== field.defaultChecked
      : field.value !== field.defaultValue;
  });
  $('#smtp-hint').hidden =
    form.elements.host.value.trim().toLowerCase() !== 'smtp.163.com';
  for (const button of document.querySelectorAll(
    '[data-action=mailTest],[data-action=hookTest]',
  ))
    button.disabled = dirty;
  feedback.setAttribute('role', 'status');
  feedback.textContent = dirty
    ? t(
        '渠道设置已修改，请先保存再测试。',
        'Save your channel changes before testing.',
      )
    : '';
  return dirty;
}
document.addEventListener('input', (e) => {
  if (e.target.closest('#channels')) checkChannelEdits();
});
document.addEventListener('change', async (e) => {
  if (e.target.id !== 'logo') return;
  const file = e.target.files?.[0];
  if (!file) return;
  const preview = $('#site-mark');
  if (file.size > 131072 || !['image/jpeg', 'image/png'].includes(file.type)) {
    e.target.value = '';
    $('#feedback').textContent = t(
      '请上传 128 KiB 以内的 PNG 或 JPEG。',
      'Select a PNG or JPEG under 128 KiB.',
    );
    return;
  }
  const reader = new FileReader();
  reader.onload = () => {
    if (e.target.files?.[0] === file && preview.isConnected) {
      preview.src = reader.result;
      $('#site [name=resetLogo]').checked = false;
    }
  };
  reader.readAsDataURL(file);
});
document.addEventListener('submit', (e) => {
  e.preventDefault();
  if (busy) return;
  const form = e.target,
    fields = Object.fromEntries(new FormData(form));
  if (form.id === 'search') {
    search(fields.query.trim(), 0);
    return;
  }
  if (form.id === 'site') {
    const { name, intro, notice, mode, help, theme } = fields;
    const logo = fields.resetLogo
      ? ''
      : $('#site-mark').src.split(';base64,')[1] || '';
    execute('site', {
      version: model.siteVersion,
      site: {
        name: name.trim(),
        intro: intro.trim(),
        notice: notice.trim(),
        mode,
        help: help.trim(),
        theme,
        logo,
        showAdmin: !!fields.showAdmin,
        showLinks: !!fields.showLinks,
      },
    });
  } else if (form.id === 'cleanup')
    execute('cleanup', {
      version: model.cleanup.version,
      value: fields.enabled ? 1 : 0,
    });
  else if (form.id === 'verifyMail')
    execute('verifyMail', { version: model.notify.version, code: fields.code });
  else if (form.id === 'channels' || form.id === 'jobs') {
    const notify = { ...model.notify.form };
    if (form.id === 'jobs') {
      notify.backup = !!fields.backup;
      notify.offsite = !!fields.offsite;
    } else {
      for (const key of [
        'host',
        'tls',
        'user',
        'from',
        'recipient',
        'endpoint',
      ])
        notify[key] = fields[key].trim();
      notify.port = Number(fields.port);
      if (
        !fields.eraseMail &&
        !fields.secret &&
        model.notify.hasSecret &&
        ['host', 'port', 'tls', 'user'].some(
          (key) => notify[key] !== model.notify.form[key],
        )
      ) {
        const secret = form.elements.secret;
        secret.setCustomValidity(
          t(
            '连接设置已更改，请重新输入密码或授权码。',
            'Re-enter the password for the changed connection.',
          ),
        );
        secret.reportValidity();
        secret.setCustomValidity('');
        return;
      }
      notify.secret = fields.secret;
      for (const key of ['hook', 'mail', 'eraseMail', 'eraseHook'])
        notify[key] = !!fields[key];
      notify.hookEvents = Object.keys(fields)
        .filter((k) => k.startsWith('hook-'))
        .map((k) => k.slice(5));
      notify.events = Object.keys(fields)
        .filter((k) => k.startsWith('event-'))
        .map((k) => k.slice(6));
    }
    execute('notify', { version: model.notify.version, notify });
  } else if (form.id === 'policy') {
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
      const temp = document.createElement('div');
      render(temp, themeButton());
      button.replaceWith(temp.firstElementChild);
      $('[data-action="theme"]').focus({ preventScroll: true });
      break;
    case 'useSender': {
      const fields = $('#channels').elements;
      if (!fields.from.value.trim() || !fields.from.reportValidity()) {
        fields.from.focus();
        return;
      }
      fields.user.value = fields.from.value.trim();
      checkChannelEdits();
      fields.secret.focus();
      break;
    }
    case 'mailTest':
    case 'hookTest':
      if (checkChannelEdits()) return;
      execute(key, { version: model.notify.version });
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
    (['home', 'sync', 'status', 'resources'].includes(view?.page) ||
      (view?.page === 'alerts' &&
        $('.subnav [aria-current="page"]')?.hash === '#alerts?tab=current')) &&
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
    const expanded = $('.recent-failures')?.open;
    render($('#view'), screen(view.page, d));
    const failures = $('.recent-failures');
    if (failures && expanded !== undefined) failures.open = expanded;
    $('.refresh small').textContent =
      t('更新于 ', 'Updated ') + time(d.now, true);
    const bar = document.createElement('div');
    render(bar, bell(d));
    $('#bell').replaceWith(bar.firstElementChild);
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
