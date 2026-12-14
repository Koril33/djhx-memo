// Only literal templates can create markup. All interpolated instance data,
// including host names and device labels, is text even in attributes.
class Fragment {
  constructor(value) {
    this.value = value;
  }
}
function escape(value) {
  if (value instanceof Fragment) return value.value;
  if (Array.isArray(value)) return value.map(escape).join('');
  if (value === false || value == null) return '';
  return String(value).replace(
    /[&<>"']/g,
    (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c],
  );
}
export function h(parts, ...values) {
  return new Fragment(parts.reduce((r, s, i) => r + escape(values[i - 1]) + s, ''));
}
export function render(element, fragment) {
  if (!(fragment instanceof Fragment)) throw new TypeError();
  element.innerHTML = fragment.value;
  // Stack cells with their column labels on small screens.
  for (const table of element.querySelectorAll('table')) {
    const headers = table.querySelectorAll('th');
    for (const cell of table.querySelectorAll('td')) {
      cell.dataset.label = headers[cell.cellIndex].textContent;
    }
  }
}
function prefer(k, fallback) {
  try {
    return localStorage.getItem('memo-admin-' + k) || fallback;
  } catch {
    return fallback;
  }
}
let lang = prefer('language', navigator.language.startsWith('zh') ? 'zh' : 'en');
export const t = (zh, en) => (lang === 'zh' ? zh : en);
export function theme(mode = prefer('theme', 'auto')) {
  document.documentElement.lang = t('zh-CN', 'en');
  document.documentElement.dataset.theme =
    mode === 'auto'
      ? matchMedia('(prefers-color-scheme: dark)').matches
        ? 'dark'
        : 'light'
      : mode;
}
export function preference(key) {
  if (key === 'language') lang = t('en', 'zh');
  const mode =
    key === 'theme' ? (document.documentElement.dataset.theme === 'dark' ? 'light' : 'dark') : null;
  try {
    localStorage.setItem('memo-admin-' + key, mode || lang);
  } catch {}
  if (mode) theme(mode);
  else document.documentElement.lang = t('zh-CN', 'en');
}
export const http = location.protocol === 'http:';
export const labels = () => ({
  home: t('概览', 'Overview'),
  accounts: t('用户管理', 'Accounts'),
  users: t('用户', 'Users'),
  devices: t('设备与会话', 'Devices & sessions'),
  invites: t('邀请码', 'Invitations'),
  services: t('服务管理', 'Services'),
  sync: t('同步服务', 'Sync'),
  images: t('图片与存储', 'Images & storage'),
  shares: t('公开分享', 'Public links'),
  monitor: t('监控', 'Monitoring'),
  status: t('服务状态', 'Service health'),
  resources: t('资源与趋势', 'Resources & trends'),
  alerts: t('告警与通知', 'Alerts'),
  ops: t('运维', 'Operations'),
  backup: t('备份与恢复', 'Backup & recovery'),
  tasks: t('维护任务', 'Maintenance'),
  diagnose: t('系统诊断', 'Diagnostics'),
  security: t('安全', 'Security'),
  access: t('访问控制', 'Access'),
  audit: t('管理审计', 'Audit log'),
  settings: t('实例设置', 'Instance settings'),
  site: t('站点外观', 'Site appearance'),
  forget: t('删除记录', 'Delete record'),
  prune: t('批量清理', 'Clean up'),
  cleanup: t('清理规则', 'Retention'),
  notify: t('通知设置', 'Notifications'),
  mailTest: t('测试邮件', 'Test email'),
  verifyMail: t('验证邮箱', 'Verify email'),
  hookTest: t('测试 Webhook', 'Test webhook'),
  basic: t('基本信息', 'General'),
  registration: t('注册与登录', 'Registration & login'),
  features: t('功能与限额', 'Features & quotas'),
  system: t('系统信息', 'System info'),
  offsite: t('异地验证', 'Offsite verification'),
  restore: t('恢复演练', 'Restore drill'),
  gc: t('图片回收', 'Image collection'),
  claim: t('签发认领码', 'Setup code issued'),
  setup: t('创建站长', 'Owner created'),
  login: t('管理员登录', 'Admin sign-in'),
  password: t('修改密码', 'Change password'),
  reset: t('主机重设密码', 'Host password reset'),
  issue: t('创建邀请码', 'Create invitation'),
  cancel: t('吊销邀请', 'Revoke invitation'),
  disconnect: t('吊销设备', 'Revoke device'),
  revoke: t('撤销分享', 'Revoke link'),
  revokeAll: t('撤销全部分享', 'Revoke all links'),
  suspend: t('暂停账号', 'Suspend account'),
  resume: t('恢复账号', 'Resume account'),
  quota: t('调整额度', 'Edit quota'),
  ok: t('任务成功', 'Task succeeded'),
  failed: t('任务失败', 'Task failed'),
  admin: t('站长', 'Owner'),
  host: t('主机', 'Host'),
  push: t('推送', 'Push'),
  pull: t('拉取', 'Pull'),
  sharing: t('分享', 'Sharing'),
  web: 'Web',
  other: t('其他请求', 'Other requests'),
});
export const menu = {
  home: ['home'],
  accounts: ['users', 'devices', 'invites'],
  services: ['sync', 'images', 'shares'],
  monitor: ['status', 'resources', 'alerts'],
  ops: ['backup', 'tasks', 'diagnose'],
  security: ['access', 'audit'],
  settings: ['basic', 'site', 'registration', 'features', 'system'],
};
export const listPages = ['users', 'devices', 'invites', 'shares', 'audit'];
export const pages = Object.values(menu).flat();
export function time(value, short = false) {
  if (!value) return '—';
  return new Intl.DateTimeFormat(t('zh-CN', 'en-GB'), {
    ...(short ? {} : { year: 'numeric', month: '2-digit', day: '2-digit' }),
    hour: '2-digit',
    minute: '2-digit',
    hourCycle: 'h23',
  }).format(new Date(value));
}
export function bytes(n) {
  if (n == null) return t('未知', 'Unknown');
  let unit = 0;
  while (n >= 1024 && unit < 4) {
    unit++;
    n /= 1024;
  }
  return Number(n.toFixed(unit ? 2 : 0)) + ' ' + ['B', 'KiB', 'MiB', 'GiB', 'TiB'][unit];
}
const icons = {
  home: 'M3 3h7v7H3z M14 3h7v7h-7z M3 14h7v7H3z M14 14h7v7h-7z',
  accounts:
    'M15 21v-2a6 6 0 0 0-12 0v2 M9 11a4 4 0 1 0 0-8 4 4 0 1 0 0 8 M16 4q6 4 0 7 M17 14q4 1 4 6',
  services: 'M3 4h18v6H3z M3 14h18v6H3z M6 7h1 M6 17h1',
  monitor: 'M2 12h5l3-9 4 18 3-9h5',
  ops: 'M3 6h18v4H3z M5 10v10h14V10 M9 14h6 M6 3h12',
  security: 'M12 2 3.5 6v5q0 7 8.5 11 8.5-4 8.5-11V6z M8 12l3 3 5-6',
  settings:
    'M3 7h5m4 0h9M3 17h9m4 0h5 M12 7a2 2 0 1 1-4 0 2 2 0 1 1 4 0M16 17a2 2 0 1 1-4 0 2 2 0 1 1 4 0',
  refresh: 'M20 10a8 8 0 1 0-1 7M20 4v6h-6',
  sun: 'M12 2v2m0 16v2M2 12h2m16 0h2M5 5l1.5 1.5m11 11L19 19M5 19l1.5-1.5m11-11L19 5M17 12a5 5 0 1 1-10 0 5 5 0 0 1 10 0',
  bell: 'M5 10a7 7 0 1 1 14 0v4l2 3H3l2-3z M10 20q2 2 4 0',
  theme: 'M20 14A9 9 0 0 1 10 4a9 9 0 1 0 10 10Z',
  logout: 'M10 4H4v16h6 M9 12h12m-5-5 5 5-5 5',
  menu: 'M3 5h18M3 12h18M3 19h18',
  right: 'm9 5 7 7-7 7',
  add: 'M12 4v16M4 12h16',
  warn: 'M12 3 2 20h20z M12 9v5m0 2.8v.2',
  check: 'm4 12 5 5L20 6',
  close: 'm6 6 12 12M6 18 18 6',
};
export const icon = (k) =>
  h`<svg aria-hidden="true" viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="${icons[k]}"/></svg>`;
export const btn = (action, label, kind = '', symbol = '') =>
  h`<button type="button" class="${kind}" data-action="${action}">${symbol && icon(symbol)}${label}</button>`;
export const tool = (action, label) =>
  h`<button type="button" class="icon quiet" data-action="${action}" aria-label="${label}" title="${label}">${icon(action)}</button>`;
export function themeButton() {
  const dark = document.documentElement.dataset.theme === 'dark';
  const label = dark ? t('切换至浅色', 'Switch to light') : t('切换至深色', 'Switch to dark');
  return h`<button type="button" class="icon quiet" data-action="theme" title="${label}" aria-label="${label}">${icon(dark ? 'sun' : 'theme')}</button>`;
}
export const tools = () =>
  h`<div class="tools">${btn('language', t('EN', '中文'), 'quiet')}${themeButton()}</div>`;
export const brand = (site) =>
  h`<div class="brand"><img src="${site?.logo ? 'data:image/' + (site.logo.startsWith('iVB') ? 'png' : 'jpeg') + ';base64,' + site.logo : './mark.svg'}" width="34" height="34" alt=""><strong>${site?.name || t('阳墨随记', 'DJHX MEMO')}</strong></div>`;
export const warning = () =>
  http
    ? h`<div class="notice">${icon('warn')}<span>${t('HTTP 明文连接，密码和会话可被截获。仅限可信网络，刷新后需重新登录。', 'Unencrypted HTTP exposes passwords and sessions. Use a trusted network. Reloading signs you out.')}</span></div>`
    : '';
export function pairs(rows) {
  return h`<dl>${rows.map(([key, val]) => h`<div><dt>${key}</dt><dd>${val}</dd></div>`)}</dl>`;
}
export function field(label, name, value = '', type = 'text', extra = '', help = '') {
  return h`<label class="field"><span>${label}</span><input type="${type}" name="${name}" value="${value}" required ${extra}>${help && h`<small>${help}</small>`}</label>`;
}
export const num = (label, name, value, min, max, help) =>
  field(label, name, value, 'number', h`min="${min}" max="${max}" inputmode="numeric"`, help);
export const password = (current = false) =>
  field(
    current ? t('当前密码', 'Current password') : t('新密码', 'New password'),
    current ? 'current' : 'password',
    '',
    'password',
    h`autocomplete="${current ? 'current-password' : 'new-password'}" maxlength="256"`,
    current ? '' : t('12 至 128 个字符', '12 to 128 characters'),
  );
export const submit = (label) => h`<button type="submit" class="primary">${label}</button>`;
export const save = () => submit(t('保存设置', 'Save settings'));
export const toggle = (label, key, on, editable = true, note = '') =>
  h`<label class="toggle"><input type="checkbox" name="${key}" ${on ? 'checked' : ''} ${editable ? '' : 'disabled'}><span>${label}<small>${!editable ? t('受启动配置限制', 'Restricted by deployment') : note}</small></span></label>`;
export const title = (label, act = '') => h`<div class="line"><h2>${label}</h2>${act}</div>`;
export const jump = (key, label = labels()[key]) =>
  h`<a class="jump" href="#${key}"><span>${label}</span>${icon('right')}</a>`;
