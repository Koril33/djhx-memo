import { describe, expect, it } from 'vitest';
import {
  chooseSnapshot,
  policyChange,
  pendingDebIdentity,
  readyForExport,
  readyForInstall,
  updateMode,
  updatePrompt,
  type UpdateStatus,
} from './update-state';
import { searchSettings, sections } from './settings-navigation';

const ready: UpdateStatus = {
  service_id: 'one',
  revision: 7,
  phase: 'ready',
  current_version: '1.0.0',
  target: 'linux-x86_64-deb',
  candidate: { version: '1.1.0', size: 32, sha256: 'f'.repeat(64), notes: '' },
  downloaded: 32,
  last_checked: 1,
  auto_check: true,
  download_policy: 'unmetered',
  can_install: true,
  can_export: true,
  install_method: 'system',
  install_block_reason: null,
  operation_pending: false,
  catalog_verified: true,
  package_verified: true,
};

describe('desktop update actions', () => {
  it('requires a completed command and current verified package for both install buttons', () => {
    expect(readyForInstall(ready)).toBe(true);
    expect(updatePrompt(ready)).toBe('restart');
    for (const change of [
      { can_install: false },
      { operation_pending: true },
      { catalog_verified: false },
      { package_verified: false },
      { source_changing: true },
      { target: 'system-managed' },
      { target: 'linux-browser-deb' },
      { candidate: undefined },
      { phase: 'failed' },
    ]) {
      expect(readyForInstall({ ...ready, ...change })).toBe(false);
      expect(updatePrompt({ ...ready, ...change })).toBe('none');
    }
    const deferred = { ...ready, deferred: '1.1.0' };
    expect(updatePrompt(deferred)).toBe('none');
    expect(readyForInstall(deferred)).toBe(true);
    expect(updatePrompt({ ...deferred, deferred: '1.0.0' })).toBe('restart');
  });
  it('draws the badge for notification-only or a cost wait, without an install affordance', () => {
    const available = { ...ready, phase: 'available', package_verified: false };
    expect(updatePrompt({ ...available, wait_reason: 'metered' })).toBe('badge');
    expect(updatePrompt({ ...available, download_policy: 'notify' })).toBe('badge');
    expect(updatePrompt({ ...available, auto_check: false, wait_reason: 'unknown' })).toBe('none');
    expect(updatePrompt({ ...available, phase: 'downloading' })).toBe('none');
    expect(updatePrompt({ ...available, wait_reason: 'manual' })).toBe('none');
    for (const target of ['system-managed', 'linux-browser-deb']) {
      expect(updatePrompt({ ...available, target, wait_reason: 'metered' })).toBe('none');
    }
  });
  it('uses independent native installation and export permissions for the DEB channel', () => {
    for (const reason of [
      'tools',
      'authorization',
      'apt_plan',
      'ownership',
      'version',
      'held',
      'unknown',
    ]) {
      const restricted = {
        ...ready,
        install_method: 'manual' as const,
        install_block_reason: reason,
      };
      expect(readyForInstall(restricted)).toBe(false);
      expect(readyForExport(restricted)).toBe(true);
      expect(updatePrompt(restricted)).toBe('view');
      expect(updatePrompt({ ...restricted, deferred: '1.1.0' })).toBe('none');
      expect(updatePrompt({ ...restricted, can_export: false })).toBe('none');
    }
    const checking = { ...ready, install_method: 'checking' as const };
    expect(readyForInstall(checking)).toBe(false);
    expect(readyForExport(checking)).toBe(true);
    expect(updatePrompt(checking)).toBe('none');
    expect(readyForInstall({ ...ready, install_method: undefined })).toBe(false);
    expect(readyForInstall({ ...ready, install_block_reason: 'held' })).toBe(false);
    expect(readyForInstall({ ...ready, install_block_reason: undefined })).toBe(false);
    expect(readyForInstall({ ...ready, can_export: false })).toBe(true);
    expect(readyForExport({ ...ready, can_export: undefined })).toBe(false);
    for (const change of [
      { install_method: 'blocked' as const },
      { source_error: 'UPDATE_SOURCE' },
      { cache_pending: true },
      { target: 'linux-browser-deb' },
      { target: 'system-managed' },
      { catalog_verified: false },
      { package_verified: false },
      { operation_pending: true },
      { source_changing: true },
    ]) {
      const unavailable = { ...ready, ...change };
      expect(readyForExport(unavailable)).toBe(false);
      expect(readyForInstall(unavailable)).toBe(false);
      expect(updatePrompt(unavailable)).toBe('none');
    }
  });
  it('distinguishes pending local identity from a cache waiting for an online catalog', () => {
    const pending = {
      ...ready,
      phase: 'pending_verification',
      cache_pending: true,
      wait_reason: 'package_identity',
    };
    expect(pendingDebIdentity(pending)).toBe(true);
    expect(pendingDebIdentity({ ...pending, catalog_verified: false })).toBe(false);
    expect(pendingDebIdentity({ ...pending, target: 'windows-x86_64-nsis' })).toBe(false);
    expect(readyForInstall(pending)).toBe(false);
    expect(readyForExport(pending)).toBe(false);
    expect(updatePrompt(pending)).toBe('none');
  });
  it('preserves Windows restart and export without a DEB installation probe', () => {
    const nsis = {
      ...ready,
      target: 'windows-x86_64-nsis',
      install_method: undefined,
      install_block_reason: undefined,
    };
    expect(readyForInstall(nsis)).toBe(true);
    expect(readyForExport(nsis)).toBe(true);
    expect(updatePrompt(nsis)).toBe('restart');
  });
  it('preserves policy while disabled, but requires explicit cost authorization on reenabling', () => {
    expect(updateMode({ ...ready, auto_check: false, download_policy: 'any' })).toBe('manual');
    expect(policyChange('manual', 'any')).toEqual({ autoCheck: false, downloadPolicy: 'any' });
    expect(policyChange('auto', 'any')).toEqual({ autoCheck: true, downloadPolicy: 'unmetered' });
    expect(policyChange('auto', 'notify')).toEqual({
      autoCheck: true,
      downloadPolicy: 'unmetered',
    });
    expect(policyChange('notify', 'any')).toEqual({ autoCheck: true, downloadPolicy: 'notify' });
  });
  it('rejects late notifications and only switches services after a fresh read', () => {
    const expired = { ...ready, revision: 8, phase: 'failed' };
    const next = { ...ready, service_id: 'two', revision: 1 };
    expect(chooseSnapshot(ready, expired)).toBe(expired);
    expect(chooseSnapshot(expired, ready, true)).toBe(expired);
    expect(chooseSnapshot(expired, next)).toBe(expired);
    expect(chooseSnapshot(expired, next, true)).toBe(next);
    expect(chooseSnapshot(next, ready)).toBe(next);
    expect(chooseSnapshot(next, { ...ready, revision: NaN }, true)).toBe(next);
  });
});

describe('bilingual settings lookup', () => {
  it('ranks specific fields above category matches and indexes no live content', () => {
    expect(sections).toHaveLength(7);
    expect(searchSettings('  设备 ', 'en')[0].id).toBe('devices');
    expect(searchSettings('  ZiP ', 'zh-CN')[0].id).toBe('zip');
    expect(searchSettings('热点', 'en')[0].id).toBe('metered');
    expect(searchSettings('unknown network', 'zh-CN')[0].id).toBe('metered');
    expect(searchSettings('手动安装', 'en')[0].id).toBe('update');
    expect(searchSettings('recheck', 'zh-CN')[0].id).toBe('update');
    expect(searchSettings('signed-in devices', 'zh-CN')[0].category).toBe('accounts');
    expect(searchSettings('https://example.invalid/private', 'en')).toEqual([]);
    expect(searchSettings('   ', 'en')).toEqual([]);
  });
});
