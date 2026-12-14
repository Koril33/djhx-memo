import {
  appearance,
  inviteNav,
  alerts as warnings,
  alertPanel,
  bell,
} from './experience.js';
import {
  h,
  t,
  labels,
  menu,
  time,
  bytes,
  btn,
  brand,
  tool,
  tools,
  icon,
  warning,
  field,
  num,
  password,
  submit,
  save,
  toggle,
  title,
  jump,
  pairs,
  http,
} from './ui.js';

export function welcome(setup, err) {
  return h`<div class="auth"><header>${brand()}${tools()}</header>
 <main><h1>${setup ? t('设置首位管理员', 'Set up the owner') : t('登录管理中心', 'Admin sign-in')}</h1>
 <p class="host">${location.host}</p>
 ${warning()}
 <form id="auth" autocomplete="on">
 ${
   setup
     ? [
         field(
           t('认领码', 'Setup code'),
           'code',
           '',
           'password',
           h`autocomplete="off"`,
           h`${t('在服务主机运行', 'On the host, run')} <code>memo-server admin-setup</code>${t('，20 分钟内有效。', ' with your storage flags. Valid for 20 minutes.')}`,
         ),
         field(
           t('用户名', 'Username'),
           'username',
           '',
           'text',
           h`autocomplete="username" autocapitalize="none" spellcheck="false" maxlength="32"`,
           t(
             '3 至 32 位小写字母、数字、下划线或短横线，首位为字母或数字。',
             '3–32 lowercase letters, digits, underscores or hyphens. Start with a letter or digit.',
           ),
         ),
         field(
           t('邮箱', 'Email'),
           'email',
           '',
           'email',
           h`autocomplete="email" maxlength="254"`,
         ),
         password(),
       ]
     : [
         field(
           t('用户名或邮箱', 'Username or email'),
           'username',
           '',
           'text',
           h`autocomplete="username" autocapitalize="none" spellcheck="false"`,
         ),
         field(
           t('密码', 'Password'),
           'password',
           '',
           'password',
           h`autocomplete="current-password"`,
         ),
       ]
 }
 <div id="feedback" role="alert">${err}</div>
 ${submit(setup ? t('创建管理员并进入', 'Create owner and continue') : t('登录', 'Sign in'))}
 </form></main></div>`;
}

export function frame(page, d) {
  const L = labels();
  const group = Object.keys(menu).find((k) => menu[k].includes(page));
  return h`<div class="shell">
 <aside id="sidebar">${brand(d.site)}<nav aria-label="${t('主导航', 'Main navigation')}">
 ${Object.entries(menu).map(([key, items]) => h`<a href="#${items[0]}" aria-current="${group === key ? 'page' : 'false'}">${icon(key)}${L[key]}</a>`)}
 </nav>
 <div class="identity"><a href="#access">${icon('accounts')}<span>${d.username}</span></a>${tool('logout', t('退出登录', 'Sign out'))}</div></aside>
 <div class="work">
 <header class="bar"><div>${tool('menu', t('导航', 'Navigation'))}<strong>${d.policy.name}</strong><span>${location.host}</span></div><div class="tools" id="right-tools">${bell(d)}${tools()}</div></header>
 <main>${warning()}<div class="line"><h1 tabindex="-1">${L[group]}</h1>
 <div class="tools refresh"><small>${t('更新于 ', 'Updated ')}${time(d.now, true)}</small>${tool('refresh', t('刷新', 'Refresh'))}</div></div>
 ${menu[group].length > 1 && h`<nav class="tabs" aria-label="${L[group]}">${menu[group].map((k) => h`<a href="#${k}" aria-current="${page === k ? 'page' : 'false'}">${L[k]}</a>`)}</nav>`}
 <div role="status" id="feedback"></div>
 <div id="view"></div></main></div></div>`;
}

const state = (active, paused = false) =>
  active
    ? paused
      ? t('已暂停', 'Paused')
      : h`<span class="good">${t('已启用', 'Enabled')}</span>`
    : t('未部署', 'Not deployed');
const scoped = (on, n) =>
  on
    ? n
      ? t('限指定账号', 'Selected users') + ' (' + n + ')'
      : t('所有账号', 'All users')
    : t('未部署', 'Not deployed');
function jobState(d, k) {
  const report = d.jobs.find((j) => j.job === k);
  if (d.incidents[k] === 'overdue')
    return h`<b class="warn">${t('未按时报告', 'Overdue')}</b>`;
  if (!report)
    return d.notify.form[k]
      ? t('等待首次报告', 'Waiting for first report')
      : ['backup', 'offsite'].includes(k)
        ? t('未接入', 'Not connected')
        : t('尚未执行', 'No report yet');
  if (report.status === 'failed')
    return h`<b class="bad">${t('失败', 'Failed')}</b>`;
  return h`<b class="good">${t('成功', 'Success')}</b>`;
}
function chart(d) {
  const history = d.history,
    total = history.reduce((a, b) => a + b.requests, 0);
  const high = Math.max(1, ...history.map((r) => r.requests));
  const end = history.at(-1)?.minute;
  return h`<div class="graph">
 <div class="line"><h2>${t('业务请求', 'Requests')}</h2> <small>${t('最近一小时，每分钟', 'Last hour, per minute')}</small></div>
 <div class="chart-num"><strong>${total}</strong><span>${t('次请求', 'requests')}</span><b>${history.reduce((a, b) => a + b.errors, 0)} ${t('次服务错误', 'server errors')}</b></div>
 ${
   total
     ? h`<svg class="plot" role="img" aria-label="${t('每分钟请求量，深色表示服务错误', 'Requests per minute with server errors')}" viewBox="0 0 600 106" preserveAspectRatio="none">
 <path class="grid" d="M0 4H600 M0 54H600 M0 104H600"/>
 ${history.map(
   (r) => h`<g><title>${time(r.minute * 60000, true)} / ${r.requests}</title>
 <rect x="${592 - (end - r.minute) * 10}" y="${104 - (100 * r.requests) / high}" width="7" height="${(100 * r.requests) / high}" rx="1"/>
 <rect class="fault" x="${592 - (end - r.minute) * 10}" y="${104 - (100 * r.errors) / high}" width="7" height="${(100 * r.errors) / high}"/></g>`,
 )}</svg>
 <div class="line"><small>${time((end - 59) * 60000, true)}</small><small>${t('峰值 ', 'Peak ')}${high}</small><small>${time(end * 60000, true)}</small></div>`
     : h`<p class="no-data">${t('尚无业务请求。连接笔记客户端后可查看流量。', 'No requests yet. Connect a note client to see activity.')}</p>`
 }
 <small>${t('从本次服务启动开始记录，不含健康检查、管理操作和长连接。', 'Collected since startup. Excludes health checks, admin calls and event streams.')}</small>
 </div>`;
}
function serviceTable(d) {
  const p = d.policy,
    f = d.flags,
    n = d.stats,
    L = labels();
  const { push, pull } = d.groups;
  const sync =
    push.errors + pull.errors > 0
      ? h`<span class="warn">${t('有错误记录', 'Errors recorded')}</span>`
      : push.requests + pull.requests > push.rejected + pull.rejected
        ? h`<span class="good">${t('有成功请求', 'Requests succeeded')}</span>`
        : t('暂无成功样本', 'No successes yet');
  const info = [
    ['sync', sync, d.streams + t(' 个实时连接', ' event streams')],
    [
      'images',
      state(f.images, p.uploadsPaused || !f.upload),
      bytes(n.bytes) + ' / ' + bytes(d.capacity),
    ],
    [
      'shares',
      state(f.share, p.sharesPaused),
      n.shares + t(' 个有效授权', ' active grants'),
    ],
    [
      'registration',
      !f.registration || p.registrationPaused
        ? t('已暂停', 'Paused')
        : t('仅邀请', 'Invite only'),
      n.invites + t(' 个可用邀请', ' open invitations'),
    ],
    [
      'backup',
      jobState(d, 'backup'),
      time(d.jobs.find((j) => j.job === 'backup')?.success),
    ],
  ];
  return h`<div class="service-table">${info.map(([k, v, detail]) => h`<a href="#${k}"><strong>${L[k]}</strong><span>${v}</span><small>${detail}</small>${icon('right')}</a>`)}</div>`;
}
function traffic(d, keys) {
  return h`<div class="scroll"><table><thead><tr><th>${t('服务', 'Service')}</th><th>${t('请求', 'Requests')}</th><th>4xx</th><th>5xx</th><th>${t('平均耗时', 'Mean time')}</th></tr></thead>
 <tbody>${keys.map((k) => {
   const r = d.groups[k];
   return h`<tr><td>${labels()[k]}</td><td>${r.requests}</td><td>${r.rejected}</td><td>${r.errors}</td><td>${r.requests ? (r.micros / 1000 / r.requests).toFixed(1) + ' ms' : '—'}</td></tr>`;
 })}</tbody></table></div>
 <p>${t('累计自 ', 'Since ')}${time(d.started)}</p>`;
}
function nextStep(reason, status) {
  switch (reason) {
    case 'ATTACHMENTS_DISABLED':
      return t(
        '检查图片服务是否已开启，以及账号是否在允许范围内。',
        'Check image service and account access settings.',
      );
    case 'ATTACHMENT_GC_DISABLED':
    case 'ATTACHMENT_INDEX_INCOMPLETE':
      return t(
        '检查图片回收任务和引用索引是否就绪。',
        'Check the image collection job and reference index.',
      );
    case 'ATTACHMENT_STORAGE_FULL':
      return t(
        '检查图片用量和磁盘剩余空间。',
        'Check image usage and free disk space.',
      );
    case 'SERVER_BUSY':
      return t(
        '服务暂时繁忙。稍后重试，持续失败时检查磁盘和数据库。',
        'Service busy. Retry shortly. If it persists, check disk and database health.',
      );
    default:
      return status === 503
        ? t(
            '服务暂不可用。稍后重试，持续失败时检查服务配置和运行日志。',
            'Service unavailable. Retry shortly, then check configuration and service logs.',
          )
        : t(
            '如再次发生，请按时间和服务类别检查主机上的服务日志。',
            'If it recurs, check the service logs on the host at the indicated time.',
          );
  }
}

function recentFailures(d, open = false) {
  const minutes = d.history.slice(-5);
  const count = minutes.reduce((sum, b) => sum + b.errors, 0);
  if (!count) return '';
  const groups = new Map();
  for (const minute of minutes) {
    for (const row of minute.failures || []) {
      const key = [row.group, row.status, row.reason].join('/');
      const prior = groups.get(key);
      groups.set(key, { ...row, count: row.count + (prior?.count || 0) });
    }
  }
  const rows = [...groups.values()].sort((a, b) =>
    b.last.localeCompare(a.last),
  );
  const names = [...new Set(rows.map((r) => labels()[r.group]))].join(
    t('、', ', '),
  );
  return h`<details class="recent-failures" ${open ? 'open' : ''}>
    <summary>${t('近 5 分钟有 ' + count + ' 次业务请求失败', count + ' failed requests in the last 5 minutes')}${names && ' · ' + names}</summary>
    ${rows.map(
      (r) => h`<div><strong>${labels()[r.group]} · HTTP ${r.status}</strong>
      <small>${r.count}${t(' 次，最近发生于 ', r.count === 1 ? ' occurrence, last at ' : ' occurrences, last at ')}${time(r.last, true)}</small>
      <p>${nextStep(r.reason, r.status)}</p></div>`,
    )}
    <small>${t('仅统计业务请求返回的 5xx，不含管理操作或通知测试。近 5 分钟无错误后告警自动解除。', 'Counts 5xx responses to application requests only. Admin calls and delivery tests are excluded. Clears after five error-free minutes.')}</small>
  </details>`;
}
function notices(d) {
  const items = warnings(d);
  return h`<div class="checks">${items.length ? items.map(([key, message]) => (key ? jump(key, message) : recentFailures(d))) : h`<p>${t('当前没有待处理的告警。', 'No active alerts.')}</p>`}</div>`;
}
function overview(d) {
  const L = labels(),
    n = d.stats;
  return h`<div class="summary">${[
    ['users', n.users],
    ['devices', n.devices],
    ['invites', n.invites],
    ['shares', n.shares],
  ].map(
    ([k, v]) =>
      h`<a href="#${k}"><span>${k === 'devices' ? t('有效会话', 'Valid sessions') : k === 'invites' ? t('可用邀请', 'Open invitations') : k === 'shares' ? t('有效分享授权', 'Share grants') : L.users}</span><strong>${v}</strong></a>`,
  )}</div>
 <div class="split"><section>${title(L.status, jump('diagnose'))}${serviceTable(d)}</section><section>${title(t('需要关注', 'Needs attention'), jump('alerts', t('查看全部', 'All alerts')))}${notices(d)}
 <div class="actions">${btn('issue', L.issue, 'primary', 'add')}</div></section></div>
 <div class="split"><section>${chart(d)}</section><section>${title(t('近期操作', 'Recent activity'), jump('audit'))}
 ${pairs(d.recent.map((r) => [L[r.action], time(r.time, true)]))}</section></div>`;
}

export function screen(k, d) {
  const L = labels(),
    p = d.policy,
    f = d.flags,
    n = d.stats;
  const opt = (label, key, enabled = true, info = '') =>
    toggle(label, key, p[key], enabled, info);
  const settings = (...parts) => h`<form id="policy">${parts}${save()}</form>`;
  const access = t('主机允许范围', 'Deployment scope');
  const disk = () =>
    pairs([
      [t('数据库大小', 'Database size'), bytes(n.dbBytes)],
      [t('数据库磁盘可用', 'Free on database disk'), bytes(d.host.free)],
      [
        t('已用图片额度', 'Stored images'),
        bytes(n.bytes) + ' / ' + bytes(d.capacity),
      ],
      [t('Go 堆内存', 'Go heap'), bytes(d.host.memory)],
      [t('处理器', 'Logical CPUs'), d.host.cpus],
      [t('运行平台', 'Platform'), d.host.platform],
    ]);
  switch (k) {
    case 'home':
      return overview(d);
    case 'sync':
      return h`${title(L.sync)}${pairs([
        ['SSE', d.streams + t(' 个连接', ' connected')],
        [
          t('首次同步快照', 'Bootstrap snapshots'),
          scoped(f.bootstrap, f.bootstrapScope),
        ],
        [t('同步协议', 'Protocol'), 2],
      ])}
 <p>${t('服务端只记录已收到的请求。设备上尚未发送的编辑无法在这里确认。', 'The server can only observe received requests. Edits waiting on offline devices are unknown.')}</p>${traffic(d, ['push', 'pull'])}`;
    case 'images':
      return h`${title(L.images, jump('users', L.quota))}${pairs([
        [access, scoped(f.images, f.imageScope)],
        [t('上传', 'Uploads'), state(f.images, !f.upload || p.uploadsPaused)],
        [
          t('已用图片额度', 'Stored images'),
          bytes(n.bytes) + ' / ' + bytes(d.capacity),
        ],
        [t('不可用对象', 'Unavailable objects'), n.invalid],
      ])}
 <progress value="${n.bytes}" max="${d.capacity}" aria-label="${L.images}"></progress>
 ${settings(opt(t('暂停新上传', 'Pause uploads'), 'uploadsPaused', f.upload, t('原有图片仍可读取和导出。', 'Existing images remain readable and exportable.')), num(t('默认账号额度 (MiB)', 'Default quota (MiB)'), 'quota', p.quota, 1, 2560, t('降低额度会限制新上传，保留原有数据。', 'A lower quota limits new uploads and preserves stored files.')))}`;
    case 'status':
      return h`${title(L.status)}${recentFailures(d, true)}${serviceTable(d)}${title(t('累计请求统计', 'Requests since startup'))}${traffic(d, Object.keys(d.groups))}`;
    case 'resources':
      return h`${chart(d)}${title(t('资源使用', 'Resource usage'))}${disk()}${title(t('外部监控', 'External monitoring'))}${pairs([['Prometheus', state(f.metrics)]])}<p>${t('主机可配置 --metrics-token-file，供本机采集器访问 /admin/metrics。', 'Set --metrics-token-file on the host for a local collector at /admin/metrics.')}</p>`;
    case 'site':
      return appearance(d);
    case 'alerts':
      return alertPanel(d, notices, settings);
    case 'backup':
    case 'tasks': {
      const keys =
        k === 'tasks'
          ? ['backup', 'offsite', 'restore', 'gc']
          : ['backup', 'offsite', 'restore'];
      return h`${title(k === 'backup' ? t('数据保护', 'Data protection') : t('主机任务回执', 'Host reports'))}
 <div class="scroll"><table><thead><tr><th>${t('任务', 'Job')}</th><th>${t('结果', 'Result')}</th><th>${t('收到回执', 'Reported')}</th><th>${t('上次成功', 'Last success')}</th></tr></thead><tbody>
 ${keys.map((key) => {
   const r = d.jobs.find((j) => j.job === key);
   return h`<tr><td>${L[key]}</td><td>${jobState(d, key)}</td><td>${time(r?.time)}</td><td>${time(r?.success)}</td></tr>`;
 })}
 </tbody></table></div>
 ${
   k === 'backup'
     ? h`<p>${t('时间来自主机任务报告。创建了本机备份并不能证明异地副本可用。', 'Times come from host reports. Local backups cannot establish off-site recoverability.')}</p>
 ${jump('alerts?tab=rules', t('配置任务报告时限', 'Configure expected reports'))}
 ${title(t('在主机执行恢复', 'Recover on the host'))}
 <ol><li>${t('核对部署租约，停写并保全当前数据。', 'Check the deployment lease, stop writes and preserve the current data.')}</li>
 <li>${t('将已验证的数据库和图片成套恢复至独立位置，轮换恢复代次。', 'Restore the verified database and images together to an isolated target. Rotate the recovery epoch.')}</li>
 <li>${t('复核站长凭据、站点策略和旧分享失效，再验证同步和图片。', 'Review owner credentials and policies. Verify old links are invalid, then test sync and images.')}</li></ol>${jump('tasks')}`
     : h`<p>${t('仅展示当前恢复代次的回执。请让主机脚本在实际作业结束后执行 admin-report，选择对应任务及 ok 或 failed。', 'Only reports for this recovery epoch are shown. Have host scripts run admin-report after the job with the actual outcome, ok or failed.')}</p>${pairs(keys.map((k) => [L[k], k]))}`
 }`;
    }
    case 'diagnose':
      return h`${title(L.diagnose)}${pairs([
        [
          t('管理连接', 'Admin transport'),
          http ? t('明文 HTTP', 'Plain HTTP') : 'HTTPS',
        ],
        [t('数据库连接', 'Database connection'), t('可用', 'Available')],
        [L.images, scoped(f.images, f.imageScope)],
        [L.shares, scoped(f.share, f.shareScope)],
        ['Web', state(f.web)],
      ])}
 <p>${t('仅检查本机 SQLite，无法验证外部代理、证书或备份。检查期间可能增加磁盘负载。', 'Checks local SQLite only. Proxy, certificates and backups require separate checks. May increase disk activity.')}</p>
 ${btn('diagnose', t('运行快速检查', 'Run quick check'), 'primary')}<p id="diagnosis" role="status"></p>`;
    case 'access':
      return h`${title(L.admin)}${pairs([
        [t('用户名', 'Username'), d.username],
        [t('邮箱', 'Email'), d.email],
        [
          t('会话时限', 'Session lifetime'),
          http ? t('30 分钟', '30 minutes') : t('8 小时', '8 hours'),
        ],
      ])}
 <form id="password">${password(true)}${password()}<p>${t('修改后所有管理会话失效，需重新登录。', 'Changing your password signs out all admin sessions.')}</p>${submit(L.password)}</form>`;
    case 'basic':
      return h`${title(L.basic)}${settings(field(t('实例名称', 'Instance name'), 'name', p.name, 'text', h`maxlength="60" autocomplete="off"`, t('显示在本站管理中心。', 'Displayed in this console.')))}${pairs(
        [
          [t('管理地址', 'Admin address'), location.origin + '/admin/'],
          [t('配置修订', 'Revision'), p.revision],
        ],
      )}`;
    case 'registration':
      return h`${title(L.registration)}${settings(
        opt(
          t('暂停邀请码注册', 'Pause registration'),
          'registrationPaused',
          f.registration,
          t(
            '恢复后，尚未过期且未使用的邀请仍可使用。',
            'Unused valid invitations work again after resuming.',
          ),
        ),
        num(
          t('默认邀请有效期（小时）', 'Default invite lifetime (hours)'),
          'hours',
          p.hours,
          1,
          720,
        ),
        num(
          t('每 15 分钟登录失败上限', 'Failed logins per 15 minutes'),
          'login',
          p.login,
          0,
          100,
          t('0 沿用启动值 ', '0 inherits ') + f.login,
        ),
        num(
          t(
            '每小时每 IP 注册尝试上限',
            'Registration attempts per IP per hour',
          ),
          'register',
          p.register,
          0,
          100,
          t('0 沿用启动值 ', '0 inherits ') + f.register,
        ),
      )}<p>${t('本站只支持邀请注册。上述限制适用于笔记账号。', 'Only invited users can register. Limits apply to notebook accounts.')}</p>`;
    case 'features':
      return h`${title(L.features)}${settings(
        opt(
          t('暂停新图片上传', 'Pause image uploads'),
          'uploadsPaused',
          f.upload,
        ),
        opt(
          t('暂停公开分享', 'Pause public sharing'),
          'sharesPaused',
          f.share,
          t(
            '再次开放时，未过期且未撤销的链接可以恢复访问。',
            'Unexpired links that have not been revoked can work again when resumed.',
          ),
        ),
        opt(
          t('公开分享仅显示文字', 'Text-only public links'),
          'textOnly',
          f.shareImages,
        ),
        num(
          t('默认图片额度 (MiB)', 'Default image quota (MiB)'),
          'quota',
          p.quota,
          1,
          2560,
        ),
      )}
 ${title(access)}${pairs([
   [L.shares, scoped(f.share, f.shareScope)],
   [L.images, scoped(f.images, f.imageScope)],
   ['Web', state(f.web)],
 ])}`;
    case 'system':
      return h`${title(L.system)}${pairs([
        [t('服务端构建', 'Server build'), d.version || '—'],
        ['SQLite schema', n.schema],
        [t('同步协议', 'Protocol'), 2],
        [t('启动于', 'Started'), time(d.started)],
        [t('运行时', 'Runtime'), d.host.runtime],
        [
          t('浏览器时区', 'Browser time zone'),
          Intl.DateTimeFormat().resolvedOptions().timeZone,
        ],
      ])}${disk()}`;
  }
}
const idText = (id) => h`<code class="identifier">${id}</code>`;
export function list(k, d, result, query, offset, filter) {
  const L = labels(),
    now = new Date(result.now);
  const user = t('用户', 'User'),
    status = t('状态', 'Status'),
    expires = t('到期', 'Expires'),
    seen = t('上次活动', 'Last seen'),
    action = t('操作', 'Actions');
  const keys = {
    users: [
      user,
      status,
      t('有效会话', 'Sessions'),
      t('图片用量 / 额度', 'Images / quota'),
      seen,
      action,
    ],
    devices: [t('设备', 'Device'), user, status, seen, expires, action],
    invites: [
      t('邀请标识', 'Invitation ID'),
      status,
      t('使用者', 'Used by'),
      expires,
      action,
    ],
    shares: [
      user,
      t('笔记标识', 'Note ID'),
      t('授权时间', 'Granted'),
      expires,
      action,
    ],
    audit: [t('时间', 'Date'), t('来源', 'Actor'), action, t('对象', 'Target')],
  };
  const find = {
    users: user,
    devices: t('用户或设备名', 'Username or device'),
    invites: t('邀请标识或用户', 'Invitation ID or user'),
    shares: t('用户或笔记标识', 'User or note ID'),
    audit: t('动作代码或对象', 'Action code or target'),
  };
  function cells(r, i) {
    const control = (key, kind = 'quiet') => btn(key + '/' + i, L[key], kind);
    const ended = new Date(r.expires) <= now;
    const valid = !r.revoked && !r.used && !ended;
    const state = r.revoked
      ? t('已吊销', 'Revoked')
      : r.used
        ? t('已使用', 'Used')
        : ended
          ? t('已过期', 'Expired')
          : h`<span class="good">${t('有效', 'Valid')}</span>`;
    switch (k) {
      case 'users':
        return [
          h`<strong>${r.username}</strong><small>${time(r.created)}</small>`,
          r.suspended ? t('已暂停', 'Suspended') : t('正常', 'Active'),
          h`<a href="#devices?q=${encodeURIComponent(r.username)}">${r.devices} ${icon('right')}</a>`,
          h`${bytes(r.bytes)} / ${r.quota || d.policy.quota} MiB<small>${!r.images ? t('未开放图片', 'Images disabled') : r.quota ? t('单独设置', 'Custom') : t('默认', 'Default')}</small>`,
          time(r.seen),
          h`<div class="actions">${control('quota')}${r.suspended ? control('resume') : control('suspend', 'quiet danger')}</div>`,
        ];
      case 'devices':
        return [
          r.name,
          r.username,
          state,
          time(r.seen),
          time(r.expires),
          valid ? control('disconnect', 'quiet danger') : '—',
        ];
      case 'invites':
        return [
          idText(r.id),
          state,
          r.username || '—',
          time(r.expires),
          valid
            ? control('cancel', 'quiet danger')
            : control('forget', 'quiet danger'),
        ];
      case 'shares':
        return [
          r.username,
          idText(r.id),
          time(r.created),
          time(r.expires),
          control('revoke', 'quiet danger'),
        ];
      case 'audit':
        return [
          time(r.time),
          L[r.actor],
          h`${L[r.action] || r.action}<small>${r.action}</small>`,
          (r.actor === 'host' && L[r.target]) || idText(r.target || '—'),
        ];
    }
  }
  return h`${k === 'invites' && inviteNav(d, filter)}${k === 'shares' && !d.flags.share && h`<p>${t('本实例未部署公开分享。请在主机配置 HTTPS 公开地址和 --share-origin，并授权相应账号。', 'Public sharing is not deployed. Configure HTTPS, --share-origin and account access on the host.')}</p>`}${k === 'shares' && h`<p>${t('这里只列出尚未到期、未撤销的授权。暂停分享可暂时阻止访问。暂停后可批量永久撤销。', 'Lists unexpired grants. Pause sharing to block access temporarily or to revoke all links.')} ${jump('features')}</p>`}
 <div class="line filters"><form id="search"><input aria-label="${find[k]}" name="query" type="search" maxlength="64" placeholder="${find[k]}" value="${query}"><button>${t('查找', 'Search')}</button></form>
 ${k === 'invites' && btn('issue', L.issue, 'primary', 'add')}
 ${k === 'shares' && d.policy.sharesPaused && d.stats.shares > 0 && btn('revokeAll', L.revokeAll, 'danger')}
 </div>
 ${k === 'invites' && (!d.flags.registration || d.policy.registrationPaused) && h`<p>${t('注册已暂停，恢复之前无法使用邀请。', 'Invitations cannot be used until registration resumes.')} ${jump('registration')}</p>`}
 <div class="scroll"><table><thead><tr>${keys[k].map((s) => h`<th scope="col">${s}</th>`)}</tr></thead>
 <tbody>${result.rows.map((r, i) => h`<tr>${cells(r, i).map((v) => h`<td>${v}</td>`)}</tr>`)}</tbody></table></div>
 ${!result.rows.length && h`<p class="no-data">${query ? t('没有匹配项，尝试其他关键词。', 'No matches. Try another search.') : k === 'users' ? jump('invites', t('还没有用户，前往邀请', 'No users yet. Invite someone')) : t('暂无记录', 'No records yet')}</p>`}
 <div class="pager">${offset > 0 && btn('prev', t('上一页', 'Previous'))}${(offset > 0 || result.more) && h`<span>${1 + offset / 25}</span>`}${result.more && btn('next', t('下一页', 'Next'))}</div>`;
}

export function confirmation(key, r, d) {
  const L = labels();
  const what = {
    forget: t(
      '仅移除这条历史邀请记录，不影响已注册账号与管理审计。',
      'Remove only this historical invitation. Accounts and audit entries stay intact.',
    ),
    prune:
      t(
        '将删除过期或撤销已满 90 天的未使用邀请，数量为 ',
        'Delete unused invitations expired or revoked for 90 days. Count ',
      ) + d.cleanup.prunable,
    issue: num(
      t('有效期（小时）', 'Lifetime (hours)'),
      'value',
      d.policy.hours,
      1,
      720,
      t('一次性使用，创建后立即复制。', 'Single use. Copy it immediately.'),
    ),
    quota: num(
      t('账号额度 (MiB)', 'Account quota (MiB)'),
      'value',
      r?.quota,
      0,
      2560,
      t(
        '设为 0 沿用默认额度。已上传的图片会保留。',
        'Set to 0 to inherit. Existing images are kept.',
      ),
    ),
    suspend: t(
      '将吊销全部设备并阻止再次登录。保留笔记和图片，公开分享需要单独撤销。',
      'Revokes all sessions and blocks sign-in. Notes and images are kept. Public links must be revoked separately.',
    ),
    resume: t(
      '该用户可重新登录。已失效的会话不会恢复。',
      'This user can sign in again. Old sessions stay revoked.',
    ),
    disconnect: t(
      '此设备将需要重新登录，本地数据会保留。',
      'This device must sign in again. Local data is kept.',
    ),
    cancel: t(
      '未使用的邀请将永久失效。',
      'The unused invitation will expire permanently.',
    ),
    revoke: t(
      '此授权将永久失效，笔记会保留。',
      'Permanently invalidates this link and keeps the note.',
    ),
    revokeAll:
      t(
        '将永久撤销本站全部有效分享授权，恢复服务也不能找回原链接。数量为 ',
        'All links will be permanently revoked, even after resuming. Total affected ',
      ) + d.stats.shares,
  };
  return h`<form id="confirm"><h2 id="dialog-title">${L[key]}</h2>
 ${r && h`<p>${r.username} ${r.name || ''} ${['cancel', 'forget', 'revoke'].includes(key) && idText(r.id)}</p>`}
 <div>${what[key]}</div><div role="alert"></div>
 <div class="actions">${btn('close', t('取消', 'Cancel'))}<button class="${['quota', 'issue', 'resume'].includes(key) ? 'primary' : 'danger'}">${L[key]}</button></div></form>`;
}
export function invitation(out) {
  return h`<h2 id="dialog-title">${t('复制邀请码', 'Copy invitation code')}</h2>
 <p>${t('关闭后无法再次查看。到期时间 ', 'Shown only once. Expires ')}${time(out.expires)}</p>
 <input id="code" aria-label="${labels().invites}" readonly value="${out.code}">
 <div role="status"></div>
 <div class="actions">${btn('close', t('完成', 'Done'))}${btn('copy', t('复制', 'Copy'), 'primary')}</div>`;
}
