import {
  h,
  t,
  labels,
  time,
  num,
  save,
  toggle,
  title,
  btn,
  jump,
  icon,
  bytes,
  submit,
} from './ui.js';

const input = (label, key, value = '', type = 'text', attrs = '', note = '') =>
  h`<label class="field"><span>${label}</span><input name="${key}" type="${type}" value="${value}" ${attrs}>${note && h`<small>${note}</small>`}</label>`;
const select = (label, key, value, options) =>
  h`<label class="field"><span>${label}</span><select name="${key}">${options.map(([k, text]) => h`<option value="${k}" ${k === value ? 'selected' : ''}>${text}</option>`)}</select></label>`;

export function appearance(d) {
  const s = d.site;
  return h`${title(t('欢迎页', 'Welcome page'), h`<a href="/" target="_blank" rel="noopener">${t('查看本站首页', 'View homepage')}</a>`)}
 <form id="site">
 ${select(t('首页模式', 'Homepage'), 'mode', s.mode, [
   ['welcome', t('实例欢迎页', 'Welcome page')],
   ['web', t('直接打开网页版', 'Open web app')],
   ['external', t('由反向代理接管', 'External site')],
 ])}
 <small>${t('直达网页版需要部署 Web。由反向代理接管时，服务端根路径返回 404。', 'Direct access requires web assets. External mode returns 404 at the root.')}</small>
 ${input(t('公开站名', 'Public name'), 'name', s.name, 'text', h`maxlength="64" placeholder="${t('阳墨随记', 'DJHX MEMO')}"`)}
 <div class="logo-picker"><img width="52" height="52" alt="" id="site-mark" src="${s.logo ? 'data:image/' + (s.logo.startsWith('iVB') ? 'png' : 'jpeg') + ';base64,' + s.logo : './mark.svg'}"><label class="field">${t('站点标志', 'Site logo')}<input type="file" id="logo" accept="image/png,image/jpeg"><small>PNG / JPEG · 128 KiB · 1024 × 1024</small></label></div>
 ${toggle(t('恢复默认标志', 'Restore default logo'), 'resetLogo', false)}
 ${input(t('站点简介', 'Description'), 'intro', s.intro, 'text', h`maxlength="180"`)}
 <label class="field"><span>${t('站点公告', 'Announcement')}</span><textarea name="notice" maxlength="1000" rows="4" placeholder="${t('公开显示在首页，留空隐藏', 'Public, leave blank to hide')}">${s.notice}</textarea></label>
 ${input(t('自定义帮助链接', 'Help link'), 'help', s.help, 'url', h`placeholder="https://" maxlength="1024"`)}
 ${select(t('默认主题', 'Default theme'), 'theme', s.theme, [
   ['auto', t('跟随系统', 'System')],
   ['light', t('浅色', 'Light')],
   ['dark', t('深色', 'Dark')],
 ])}
 ${toggle(t('显示官网、下载和 GitHub 链接', 'Show project links and downloads'), 'showLinks', s.showLinks)}
 ${toggle(t('显示同源管理入口', 'Show same-origin admin link'), 'showAdmin', s.showAdmin)}
 <small>${t('以上内容对访客公开。隐藏入口不改变访问权限。页脚始终保留 Powered by 阳墨随记。', 'Public content. Hiding a link does not change permissions. The footer keeps Powered by 阳墨随记.')}</small>
 ${save()}</form>`;
}
export function inviteNav(d, filter) {
  const c = d.cleanup;
  const options = [
    ['active', t('可用', 'Available') + ' (' + d.stats.invites + ')'],
    ['history', t('历史', 'History') + ' (' + c.history + ')'],
    ['used', t('已使用', 'Used')],
    ['expired', t('已过期', 'Expired')],
    ['revoked', t('已撤销', 'Revoked')],
  ];
  return h`<nav class="subnav">${options.map(([key, label]) => h`<a aria-current="${key === filter ? 'page' : 'false'}" href="#invites?filter=${key}">${label}</a>`)}</nav>
 ${filter !== 'active' && h`<details class="retention"><summary>${t('历史记录清理', 'Retention')} (${c.prunable})</summary><form id="cleanup">${toggle(t('自动清理已过期或撤销满 90 天的未使用邀请', 'Automatically remove unused invitations expired or revoked for 90 days'), 'enabled', c.enabled)}<div class="actions">${save()} ${c.prunable > 0 && btn('prune', labels().prune, 'danger')}</div></form></details>`}`;
}
const issues = () => ({
  invalid: [
    'images',
    t(
      '有图片不可用，请核对对象存储。',
      'Some images are unavailable. Check object storage.',
    ),
  ],
  capacity: [
    'images',
    t(
      '图片容量已达到 95%，请尽快扩容。',
      'Image storage is at least 95% full.',
    ),
  ],
  warning: [
    'images',
    t(
      '图片用量达到告警阈值，请检查剩余容量。',
      'Image usage reached the warning threshold.',
    ),
  ],
  disk: [
    'resources',
    t(
      '数据库所在磁盘剩余空间不足 256 MiB。',
      'Less than 256 MiB of free disk space.',
    ),
  ],
  password: [
    'audit',
    t(
      '管理员密码近期有变更，请确认操作。',
      'Administrator password changed. Review the audit log.',
    ),
  ],
  login: [
    'access',
    t(
      '管理员登录失败达到限制，请检查访问情况。',
      'Admin login failure limit reached.',
    ),
  ],
  registered: [
    'users',
    t('最近一小时有新账号注册。', 'A new account registered in the last hour.'),
  ],
});
export function alerts(d) {
  const dict = issues(),
    items = [];
  for (const [k, state] of Object.entries(d.incidents)) {
    if (k === 'registered' && !d.notify.form.events.includes('registration'))
      continue;
    if (k === 'server' || k === 'recentErrors') {
      items.push([null, k]);
      continue;
    }
    const detail =
      k === 'warning' || k === 'capacity'
        ? ' ' + bytes(d.stats.bytes) + ' / ' + bytes(d.capacity)
        : '';
    const [page, description] = dict[k] || [
      k === 'backup' || k === 'offsite' ? 'backup' : 'tasks',
      labels()[k] +
        (state === 'failed'
          ? t('失败，请检查主机任务。', ' failed. Check the host job.')
          : t(
              '未按时报告结果，请检查任务是否运行。',
              ' report overdue. Check the scheduled job.',
            )),
    ];
    items.push([page, description + detail]);
  }
  for (const [k, channel] of Object.entries(d.delivery))
    if (channel.failed && d.notify.form[k])
      items.push([
        'alerts?tab=channels',
        (k === 'mail' ? 'SMTP' : 'Webhook') +
          t(' 投递失败，请核对通知渠道。', ' delivery failed. Check settings.'),
      ]);
  return items;
}
export const bell = (d) =>
  h`<a id="bell" href="#alerts" aria-label="${labels().alerts} (${alerts(d).length})" title="${labels().alerts}">${icon('bell')}${alerts(d).length > 0 && h`<b>${alerts(d).length}</b>`}</a>`;

function channelStatus(d, key) {
  const s = d.delivery[key];
  return h`<small>${!s.last ? t('暂无自动投递记录', 'No automatic deliveries yet') : (s.failed ? t('上次投递失败', 'Last delivery failed') : t('投递成功', 'Delivered')) + ' ' + time(s.last)}</small>`;
}

function channels(d) {
  const n = d.notify,
    p = n.form;
  const options = [
    ['storage', t('容量与磁盘风险', 'Storage risks')],
    ['jobs', t('备份与维护异常', 'Job failures')],
    ['service', t('持续服务错误', 'Repeated service errors')],
    ['security', t('站长安全事件', 'Admin security events')],
    [
      'warning',
      t('容量预警及偶发服务错误', 'Early warnings and isolated errors'),
    ],
    ['registration', t('新用户注册', 'Registrations')],
  ];
  return h`${title(t('通知渠道', 'Delivery channels'))}
 <p>${t('先保存配置，再发送测试。仅连接公网 TLS 服务。外发内容不含笔记和用户信息。', 'Save before testing. Public TLS destinations only. Messages omit notes and account data.')}</p>
 ${n.reset && h`<p class="notice">${t('从备份恢复后，需重新验证邮箱并填写 Webhook 地址。', 'Re-verify mail and re-enter the webhook after restoring.')}</p>`}
 <form id="channels" autocomplete="off">
 ${toggle(t('启用邮件通知', 'Enable email'), 'mail', p.mail, true, t('收到测试邮件并完成验证后才会自动投递。', 'Automatic delivery requires verification.'))}
 ${input(t('SMTP 服务器', 'SMTP host'), 'host', p.host, 'text', h`maxlength="253"`)}
 <div class="pair">${num(t('端口', 'Port'), 'port', p.port, 1, 65535)}${select(
   t('加密', 'Security'),
   'tls',
   p.tls,
   [
     ['starttls', 'STARTTLS'],
     ['tls', t('直接 TLS', 'Implicit TLS')],
   ],
 )}</div>
 <small id="smtp-hint" ${p.host.toLowerCase() !== 'smtp.163.com' ? 'hidden' : ''}>${t('网易 163 邮箱可使用 587 或 465 端口和直接 TLS，登录账号填写完整邮箱，密码填写客户端授权码。', 'For 163 Mail, use implicit TLS on port 587 or 465, your full email address and an app password.')}</small>
 ${input(t('发件邮箱', 'From'), 'from', p.from, 'email')}
 <div class="smtp-account">${input(t('SMTP 登录账号', 'SMTP username'), 'user', p.user, 'text', h`autocomplete="off" autocapitalize="none" spellcheck="false"`)}
 ${btn('useSender', t('使用发件邮箱', 'Use sender address'), 'quiet')}</div>
 <small>${t('通常填写完整邮箱地址。仅在邮件服务器允许免登录时，账号和密码都留空。', 'Most providers require the full email address. Leave both fields empty only for a relay without authentication.')}</small>
 ${input(t('密码或授权码', 'Password or app password'), 'secret', '', 'password', h`autocomplete="new-password"`, n.hasSecret ? t('已保存。留空保留。更换服务器、端口、加密方式或账号后须重新输入。', 'Saved. Enter again when changing the host, port, security or username.') : '')}
 ${input(t('收件邮箱', 'To'), 'recipient', p.recipient || d.email, 'email', '', n.verified ? t('已验证', 'Verified') : t('尚未验证', 'Not verified'))}
 ${p.host && toggle(t('清除邮件配置', 'Clear email configuration'), 'eraseMail', false)}
 ${title('Webhook')}
 ${toggle(t('启用 Webhook', 'Enable webhook'), 'hook', p.hook)}
 ${input(t('接收地址', 'Endpoint'), 'endpoint', '', 'password', h`placeholder="https://" autocomplete="new-password"`, n.hasHook ? t('已保存。留空保留地址。', 'Saved. Leave blank to keep.') : 'HTTPS POST · JSON')}
 ${n.hasHook && toggle(t('清除 Webhook 地址', 'Forget endpoint'), 'eraseHook', false)}
 ${title(t('订阅事件', 'Subscriptions'))}
 <div class="subscriptions"><strong>${t('事件', 'Event')}</strong><strong>SMTP</strong><strong>Webhook</strong>
 ${options.map(
   ([k, l]) =>
     h`<span>${l}</span>${[
       ['event-', p.events, 'SMTP'],
       ['hook-', p.hookEvents, 'Webhook'],
     ].map(
       ([prefix, values, channel]) =>
         h`<input type="checkbox" aria-label="${channel} ${l}" name="${prefix + k}" ${values.includes(k) ? 'checked' : ''}>`,
     )}`,
 )}</div>
 ${save()}</form>
 ${title(t('测试已保存的渠道', 'Test saved channels'))}
 <div id="test-feedback" role="status"></div>
 <div class="checks"><div class="actions">${p.host ? btn('mailTest', t('发送测试邮件', 'Send test email')) : t('邮件未配置', 'No mail server')}${channelStatus(d, 'mail')}</div>
 ${n.pending && h`<form id="verifyMail">${input(t('邮件验证码（10 分钟有效）', 'Email code (10 min)'), 'code', '', 'text', h`autocomplete="one-time-code" required pattern="[0-9]{6}" inputmode="numeric"`)}${submit(t('验证邮箱', 'Verify email'))}</form>`}
 <div class="actions">${n.hasHook ? btn('hookTest', t('测试 Webhook', 'Test webhook')) : t('Webhook 未配置', 'No webhook')}${channelStatus(d, 'hook')}</div></div>`;
}

export function alertPanel(d, notices, settings) {
  const n = d.notify.form,
    p = d.policy;
  const tab =
    new URLSearchParams(location.hash.split('?')[1]).get('tab') || 'current';
  return h`<nav class="subnav">${[
    ['current', t('当前告警', 'Active alerts')],
    ['rules', t('告警规则', 'Rules')],
    ['channels', t('通知渠道', 'Channels')],
  ].map(
    ([k, l]) =>
      h`<a href="#alerts?tab=${k}" aria-current="${tab === k ? 'page' : 'false'}">${l}</a>`,
  )}</nav>
 ${
   tab === 'channels'
     ? channels(d)
     : tab === 'rules'
       ? h`${title(t('用量与时限', 'Thresholds'))}
 ${settings(num(t('全局图片用量告警 (%)', 'Image usage (%)'), 'warning', p.warning, 1, 100), num(t('任务报告时限（小时）', 'Report deadline (hours)'), 'backupHours', p.backupHours, 1, 720))}
 ${title(t('需要定期报告的任务', 'Expected reports'))}<form id="jobs">${toggle(t('本地备份', 'Local backup'), 'backup', n.backup)}${toggle(t('异地备份验证', 'Offsite verification'), 'offsite', n.offsite)}
 <small>${t('请先在主机上配置任务。启用后超过时限未收到结果才会告警。明确报告失败会立即显示。', 'Set up host tasks first. Only enabled checks can become overdue. Explicit failures are always shown.')}</small>${save()}</form>`
       : h`${title(t('需要关注', 'Needs attention'))}${notices(d)}
 <p>${t('本站会合并持续故障，恢复后发送一次通知。整台服务器离线时，需要其他主机独立监测。', 'Ongoing incidents are grouped and recovery is sent once. Monitor outages from a separate host.')}</p>
 ${jump('alerts?tab=channels', t('配置邮件与 Webhook', 'Configure email and webhooks'))}`
 }`;
}
