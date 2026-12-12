import { describe, expect, it } from 'vitest';
import {
  chooseSnapshot,
  policyChange,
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
    expect(searchSettings('signed-in devices', 'zh-CN')[0].category).toBe('accounts');
    expect(searchSettings('https://example.invalid/private', 'en')).toEqual([]);
    expect(searchSettings('   ', 'en')).toEqual([]);
  });
});
