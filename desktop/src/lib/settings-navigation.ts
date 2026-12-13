import type { IconName } from './icons';
import type { Language } from './i18n';

type Names = { 'zh-CN': string; en: string };
export const categories = {
  appearance: { 'zh-CN': '外观与编辑', en: 'Appearance & editor', icon: 'monitor', group: 0 },
  preferences: { 'zh-CN': '偏好文件', en: 'Preferences file', icon: 'file-text', group: 0 },
  accounts: { 'zh-CN': '账号与设备', en: 'Accounts & devices', icon: 'user', group: 1 },
  sync: { 'zh-CN': '同步与分享', en: 'Sync & sharing', icon: 'cloud', group: 1 },
  storage: { 'zh-CN': '存储位置', en: 'Storage locations', icon: 'panel-left', group: 1 },
  backup: { 'zh-CN': '备份与恢复', en: 'Backup & restore', icon: 'rotate-ccw', group: 1 },
  updates: { 'zh-CN': '软件更新', en: 'Software updates', icon: 'download', group: 2 },
} as const satisfies Record<string, Names & { icon: IconName; group: number }>;

export type Category = keyof typeof categories;
export const sections = Object.keys(categories) as Category[];
export const groups = [
  { 'zh-CN': '偏好', en: 'Preferences' },
  { 'zh-CN': '工作空间', en: 'Workspace' },
  { 'zh-CN': '应用', en: 'Application' },
];

function item(category: Category, id: string, zh: string, en: string, aliases = '') {
  return { category, id, 'zh-CN': zh, en, aliases };
}

// Only static, translated option names. Never index mounted content or user data.
const options = [
  item('appearance', 'theme', '主题', 'Theme', '浅色 深色 跟随系统 light dark system'),
  item('appearance', 'language', '界面语言', 'Language', '中文 英文 English 系统'),
  item('appearance', 'timezone', '显示时区', 'Time zone', '上海 UTC Shanghai 时间'),
  item('appearance', 'lint', 'Markdown 格式检查', 'Markdown lint', '提示 spell'),
  item('appearance', 'split', '对照同步滚动', 'Split scroll sync', '对比 preview'),
  item('preferences', 'import', '导入偏好', 'Import preferences', 'JSON 导入设置'),
  item('preferences', 'export', '导出偏好', 'Export preferences', 'JSON 导出设置'),
  item('accounts', 'profiles', '切换空间', 'Switch workspace', '本机 账户 local profile'),
  item(
    'accounts',
    'auth',
    '登录与注册',
    'Sign in or register',
    '服务器 添加账号 重新登录 登录账号 login sign up add account',
  ),
  item('accounts', 'logout', '注销', 'Sign out', '退出账号 logout'),
  item('accounts', 'usage', '图片用量', 'Image storage', '容量 上传 quota uploads'),
  item(
    'accounts',
    'devices',
    '登录设备',
    'Signed-in devices',
    '吊销 删除记录 刷新 revoke remove refresh',
  ),
  item(
    'sync',
    'status',
    '同步状态',
    'Sync status',
    '云端 最近成功 手动 同步错误 pending cloud last sync',
  ),
  item('sync', 'attachments', '附件传输', 'Attachment transfers', '重试 retry download'),
  item('sync', 'shares', '分享管理', 'Manage shares', '共享 链接 share link'),
  item(
    'storage',
    'locations',
    '存储总览',
    'Storage overview',
    '目录 路径 复制 打开 directory folders copy path',
  ),
  item('storage', 'move_data', '迁移数据', 'Move data', '迁移当前数据 migrate dataset'),
  item('storage', 'new_data', '新建数据目录', 'Create dataset', '创建目录 new data'),
  item('storage', 'open_data', '打开已登记数据', 'Open registered data', '目录 directory'),
  item('storage', 'move_cache', '修改缓存目录', 'Change cache folder', '高级 advanced'),
  item('storage', 'move_config', '迁移偏好目录', 'Move preferences', '配置 config'),
  item('storage', 'move_state', '迁移设备状态', 'Move device state'),
  item(
    'storage',
    'manifest',
    '导出存储清单',
    'Export storage manifest',
    '诊断 检查登记 diagnostics inspect',
  ),
  item('storage', 'clear', '缓存管理', 'Manage cache', '清理 clear cache'),
  item('backup', 'archive', '完整备份', 'Full backup', '加密 口令 encrypt passphrase'),
  item('backup', 'restore', '恢复数据', 'Restore data', '验证备份 归档 verify archive'),
  item(
    'backup',
    'schedule',
    '定期备份',
    'Scheduled backups',
    '备份目标 计划 目录 自动备份 destination folder',
  ),
  item('backup', 'zip', '开放格式导出', 'Export Markdown and attachments', 'ZIP 附件 回收站 trash'),
  item('backup', 'copy', '复制到账号', 'Copy to account', '本机 恢复空间 import local'),
  item(
    'updates',
    'update',
    '检查更新',
    'Check for updates',
    '重启 安装 新版 下载 软件版本 手动安装 重新检测 授权 DEB restart install version manual installation recheck authorization',
  ),
  item(
    'updates',
    'policy',
    '自动下载',
    'Automatic downloads',
    '自动更新 手动检查 仅提醒 notify manual check',
  ),
  item(
    'updates',
    'metered',
    '允许计费网络',
    'Allow metered networks',
    '热点 流量 未知网络 hotspot network data unknown network',
  ),
  item('updates', 'source', '下载源', 'Download source', '镜像 官网 mirror GitHub HTTPS'),
  item(
    'updates',
    'details',
    '更新详情',
    'Update details',
    '诊断 签名 目录 缓存 另存 校验 verification catalog cache save package',
  ),
  item('updates', 'tray', '关闭行为', 'Window close behavior', '托盘 tray exit'),
];

export function searchSettings(input: string, language: Language) {
  const query = input.trim().toLowerCase();
  if (!query) return [];
  return options
    .flatMap((o) => {
      const category = categories[o.category];
      const rank = [o['zh-CN'], o.en].some((label) => label.toLowerCase().includes(query))
        ? 0
        : o.aliases.toLowerCase().includes(query)
          ? 1
          : [category['zh-CN'], category.en].some((label) => label.toLowerCase().includes(query))
            ? 2
            : -1;
      return rank < 0 ? [] : [{ category: o.category, id: o.id, label: o[language], rank }];
    })
    .sort((left, right) => left.rank - right.rank);
}
