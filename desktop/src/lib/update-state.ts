import { listen } from '@tauri-apps/api/event';
import { writable, get } from 'svelte/store';
import { native } from './bridge';
import { runUpdateCommand, runUpdateChange } from './update-commands';
export type UpdateStatus = {
  service_id: string;
  revision: number;
  network?: string;
  wait_reason?: string;
  deferred?: string;
  cache_pending?: boolean;
  outcome?: string;
  phase: string;
  current_version: string;
  target: string;
  candidate?: { version: string; size: number; notes: string; sha256: string };
  error?: string;
  downloaded: number;
  last_checked: number;
  auto_check: boolean;
  download_policy: string;
  operation_pending?: boolean;
  download_source?: string;
  source_error?: string;
  source_changing?: boolean;
  downloaded_from?: string;
  manual_download_supported?: boolean;
  custom_base_url?: string;
  browser_mirror_supported?: boolean;
  browser_release_version?: string;
  catalog_url?: string;
  catalog_verified?: boolean;
  selected_package_url?: string;
  observed_package_url?: string;
  cache_location?: string;
  package_verified?: boolean;
  can_install?: boolean;
  can_download?: boolean;
  can_export?: boolean;
  can_reveal_export?: boolean;
  install_method?: 'checking' | 'system' | 'manual' | 'blocked';
  install_block_reason?: string | null;
};
export const phaseNames: Record<string, [string, string]> = {
  pending_verification: ['安装包待核验', 'Package awaiting verification'],
  verifying: ['正在核验', 'Verifying'],
  unavailable: ['此渠道暂无可安装包', 'No package available for this channel'],
  idle: ['尚未检查', 'Not checked'],
  checking: ['正在检查', 'Checking'],
  available: ['发现新版本', 'Update available'],
  downloading: ['正在下载', 'Downloading'],
  ready: ['已校验，等待安装', 'Verified and ready'],
  up_to_date: ['已是最新可用版本', 'Up to date'],
  failed: ['更新未完成', 'Update failed'],
  canceled: ['下载已取消', 'Download canceled'],
  preparing: ['正在准备安装', 'Preparing installation'],
  completed: ['更新已完成', 'Update completed'],
};
export const updateErrors: Record<string, [string, string]> = {
  UPDATE_SOURCE: ['下载源未能保存，请重试。', 'Could not save the download source. Try again.'],
  UPDATE_BROWSER: ['无法打开浏览器，请重试。', 'Could not open your browser. Try again.'],
  UPDATE_NETWORK: [
    '更新服务暂时不可达，可稍后重试。',
    'Update service unavailable. Try again later.',
  ],
  UPDATE_SIGNATURE: ['更新签名验证失败，已阻止安装。', 'Invalid signature. Installation blocked.'],
  UPDATE_PACKAGE: ['安装包校验失败，请重新下载。', 'Invalid package. Download it again.'],
  UPDATE_EXPIRED: [
    '发行目录已过期或系统时间异常。',
    'Release catalog expired or system clock is incorrect.',
  ],
  UPDATE_REPLAY: ['发行目录已过期或被替换，已阻止安装。', 'Older or conflicting catalog blocked.'],
  UPDATE_STORAGE: [
    '更新文件无法读写，请检查权限和磁盘空间。',
    'Check update storage permissions and free space.',
  ],
  UPDATE_INCOMPATIBLE: [
    '此版本涉及不兼容变更，请查看发布说明。',
    'This update requires a compatibility change. Review release notes.',
  ],
  UPDATE_UNSUPPORTED: [
    '此操作不可用，请检查更新方式。',
    'This action is unavailable. Check your update options.',
  ],
  UPDATE_CANCELED: ['已取消安装，可稍后重试。', 'Installation canceled. You can try again later.'],
  UPDATE_CHANGED: [
    '更新已变化或撤回，请重新检查。',
    'Update changed or was withdrawn. Check again.',
  ],
  UPDATE_SAVE: [
    '未能安全保存全部空间，已暂停安装。',
    'Could not safely save all spaces. Installation paused.',
  ],
  UPDATE_LINUX_AUTH: [
    '系统授权未完成。可以重试，或另存已验证的 DEB 后手动安装。',
    'Authorization was not completed. Retry or save the verified DEB to install manually.',
  ],
  UPDATE_LINUX_BUSY: [
    '系统包管理器正忙。请在当前事务完成后重试。',
    'The package manager is busy. Retry after it finishes.',
  ],
  UPDATE_LINUX_STATE: [
    '请通过系统包管理器检查安装状态。',
    'Check the installation status in your system package manager.',
  ],
  UPDATE_LINUX_APT: [
    '安装未完成。请在系统包管理器中检查待处理任务、依赖和安装记录后重试。',
    'Installation did not complete. Check pending tasks, dependencies and logs in your package manager, then retry.',
  ],
  UPDATE_INSTALL: [
    '安装未完成，可以重试或手动安装。',
    'Installation did not complete. Retry or install manually.',
  ],
  UPDATE_CATALOG: [
    '发行目录格式不受支持，已阻止安装。',
    'Unsupported release catalog. Installation blocked.',
  ],
  UPDATE_NOT_CONFIGURED: ['尚未配置正式更新签名。', 'Update signing is not configured.'],
  UPDATE_UNAVAILABLE: ['此渠道暂无可安装包。', 'No package available for this channel.'],
  UPDATE_RESTART: [
    '请手动重开应用，若失败请使用系统安装工具修复。',
    'Reopen the app manually. If that fails, repair with your system installer.',
  ],
  UPDATE_POLICY: ['更新偏好未保存，请重试。', 'Update preferences could not be saved. Try again.'],
  UPDATE_BUSY: ['已有更新任务正在进行。', 'An update is already running.'],
};
export const updateStatus = writable<UpdateStatus | null>(null);
export const updateFeedback = writable('');
export const installingUpdate = writable(false);
function verifiedPackage(s: UpdateStatus | null): s is UpdateStatus {
  return !!(
    s &&
    s.phase === 'ready' &&
    s.candidate &&
    s.package_verified === true &&
    s.catalog_verified === true &&
    !s.cache_pending &&
    !s.source_error &&
    !s.operation_pending &&
    !s.source_changing &&
    ['linux-x86_64-deb', 'windows-x86_64-nsis'].includes(s.target)
  );
}
export function readyForInstall(s: UpdateStatus | null) {
  return (
    verifiedPackage(s) &&
    s.can_install === true &&
    (s.target !== 'linux-x86_64-deb' ||
      (s.install_method === 'system' && s.install_block_reason === null))
  );
}
export function readyForExport(s: UpdateStatus | null) {
  return verifiedPackage(s) && s.can_export === true && s.install_method !== 'blocked';
}
export function pendingDebIdentity(s: UpdateStatus | null) {
  return (
    s?.target === 'linux-x86_64-deb' &&
    s.phase === 'pending_verification' &&
    s.cache_pending === true &&
    s.catalog_verified === true &&
    s.wait_reason === 'package_identity'
  );
}
export function updatePrompt(s: UpdateStatus | null) {
  if (
    !s?.candidate ||
    s.deferred === s.candidate.version ||
    !s.catalog_verified ||
    !['linux-x86_64-deb', 'windows-x86_64-nsis'].includes(s.target)
  )
    return 'none';
  if (readyForInstall(s)) return 'restart';
  if (s.target === 'linux-x86_64-deb' && s.install_method === 'manual' && readyForExport(s))
    return 'view';
  if (s.install_method === 'blocked' || s.cache_pending || s.source_changing) return 'none';
  if (
    s.phase === 'available' &&
    s.auto_check &&
    !s.operation_pending &&
    (s.download_policy === 'notify' ||
      ['unknown', 'metered', 'offline', 'notify'].includes(s.wait_reason ?? ''))
  )
    return 'badge';
  return 'none';
}

export function updateMode(s: Pick<UpdateStatus, 'auto_check' | 'download_policy'>) {
  return !s.auto_check ? 'manual' : s.download_policy === 'notify' ? 'notify' : 'auto';
}
export function policyChange(mode: string, previous: string) {
  return {
    autoCheck: mode !== 'manual',
    downloadPolicy: mode === 'manual' ? previous : mode === 'notify' ? 'notify' : 'unmetered',
  };
}

// Events and command receipts can race. Only a fresh snapshot request can switch instances.
export function chooseSnapshot(
  previous: UpdateStatus | null,
  next: UpdateStatus,
  authoritative = false,
) {
  if (!next?.service_id || !Number.isSafeInteger(next.revision)) return previous;
  if (previous && next.service_id !== previous.service_id) return authoritative ? next : previous;
  return previous && previous.revision >= next.revision ? previous : next;
}

let sequence = 0;
function publish(raw: string, authoritative = false) {
  const status: UpdateStatus = JSON.parse(raw);
  if (!status?.service_id || !Number.isSafeInteger(status.revision))
    throw new Error('UPDATE_STORAGE');
  updateStatus.update((current) => chooseSnapshot(current, status, authoritative));
  return status;
}

export async function refreshUpdates() {
  const request = ++sequence;
  try {
    const snapshot = await native<string>('update_invoke', { action: 'snapshot' });
    if (sequence === request) publish(snapshot, true);
  } catch {
    if (sequence === request) {
      updateStatus.set(null);
      updateFeedback.set('UPDATE_STORAGE');
    }
  }
}

export async function watchUpdates() {
  const stop = await listen<string>('memo-update', ({ payload }) => {
    try {
      const next = publish(payload);
      if (get(updateStatus)?.service_id !== next.service_id) void refreshUpdates();
    } catch {
      void refreshUpdates();
    }
  });
  await refreshUpdates();
  return stop;
}

export async function action(name: string, fields: Record<string, unknown> = {}) {
  updateFeedback.set('');
  try {
    const invoke = () => native<string>('update_invoke', { action: name, ...fields });
    const result =
      name === 'cancel'
        ? await invoke()
        : name === 'source' || name === 'preferences'
          ? await runUpdateChange(name, invoke)
          : await runUpdateCommand(invoke);
    if (result === undefined) {
      updateFeedback.set('UPDATE_BUSY');
      return false;
    }
    const receipt = publish(result);
    const failed = receipt.source_error || receipt.error;
    if (
      receipt.outcome === 'busy' ||
      (receipt.outcome === 'failed' && !['check', 'download'].includes(name)) ||
      failed === 'UPDATE_BUSY' ||
      (name === 'preferences' &&
        (receipt.auto_check !== fields.autoCheck ||
          receipt.download_policy !== fields.downloadPolicy)) ||
      (name === 'source' &&
        (receipt.download_source !== fields.downloadSource || receipt.source_error))
    ) {
      updateFeedback.set(failed || (name === 'source' ? 'UPDATE_SOURCE' : 'UPDATE_STORAGE'));
      return false;
    }
    return true;
  } catch (error) {
    updateFeedback.set(
      typeof error === 'string' ? error : name === 'source' ? 'UPDATE_SOURCE' : 'UPDATE_STORAGE',
    );
    return false;
  } finally {
    await refreshUpdates();
  }
}
