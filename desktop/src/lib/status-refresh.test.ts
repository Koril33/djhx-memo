import { describe, expect, it, vi } from 'vitest';
import { InvokeError, coreErrorText, errorMessageText, errorText } from './bridge';
import { StatusRefresh } from './status-refresh';

const failure = (storage_cause?: string, code = 'LOCAL_STORAGE_FAILED') =>
  new InvokeError({ code, storage_cause, message: 'private details', retryable: false });
const fail = (error: unknown) => async () => {
  throw error;
};
const success = async () => true;

describe('background status reads', () => {
  it('waits for three explicit busy failures, resets on recovery, and does not count update barriers', async () => {
    const report = vi.fn();
    const refresh = new StatusRefresh(report);
    const busy = fail(failure('busy'));
    const installing = fail(failure('busy', 'UPDATE_BUSY'));
    await refresh.run(false, busy);
    await refresh.run(false, installing);
    await refresh.run(false, busy);
    await refresh.run(false, busy);
    await refresh.run(false, installing);
    expect(report.mock.calls.map(([issue]) => issue.warn)).toEqual([false, false, true]);
    await refresh.run(false, success);
    expect(report).toHaveBeenLastCalledWith(null);
    await refresh.run(false, busy);
    expect(report).toHaveBeenLastCalledWith({
      operation: 'readStatus',
      message: { key: 'storageBusy', code: 'LOCAL_STORAGE_FAILED' },
      warn: false,
    });
  });

  it.each([
    ['full', 'storageFull'],
    ['permission', 'storagePermission'],
    ['corrupt', 'storageCorrupt'],
    ['io', 'storageIo'],
    ['database', 'storageDatabase'],
    [undefined, 'errorStorage'],
    ['__proto__', 'errorStorage'],
    ['private path', 'errorStorage'],
  ])('reports %s immediately with a safe local translation key', async (cause, key) => {
    const report = vi.fn();
    const refresh = new StatusRefresh(report);
    const error = failure(cause);
    await refresh.run(false, fail(error));
    expect(report).toHaveBeenCalledWith({
      operation: 'readStatus',
      message: { key, code: 'LOCAL_STORAGE_FAILED' },
      warn: true,
    });
    for (const locale of ['zh-CN', 'en'] as const) {
      const text = coreErrorText(error.detail, locale);
      expect(text).toContain('(LOCAL_STORAGE_FAILED)');
      expect(text).not.toMatch(/private|__proto__/);
    }
  });

  it('does not delay unrelated errors or retain arbitrary error payloads', async () => {
    const report = vi.fn();
    const refresh = new StatusRefresh(report);
    await refresh.run(false, fail(failure('busy', 'UNKNOWN')));
    expect(report).toHaveBeenLastCalledWith({ operation: 'readStatus', message: null, warn: true });
    await refresh.run(false, fail(new Error('private details')));
    expect(report).toHaveBeenLastCalledWith({ operation: 'readStatus', message: null, warn: true });
    await refresh.run(false, fail(failure('busy')));
    expect(report).toHaveBeenLastCalledWith(expect.objectContaining({ warn: true }));
  });

  it.each(['readList', 'readNote'] as const)(
    'retries %s after partial failure until a complete read',
    async (operation) => {
      const report = vi.fn();
      const refresh = new StatusRefresh(report);
      await refresh.run(false, async (request) => {
        request.operation = operation;
        throw failure('io');
      });
      expect(report).toHaveBeenLastCalledWith({
        operation,
        message: { key: 'storageIo', code: 'LOCAL_STORAGE_FAILED' },
        warn: true,
      });
      const skipped = vi.fn(async () => false);
      await refresh.run(false, skipped);
      expect(skipped).toHaveBeenCalledWith(expect.objectContaining({ reloadList: true }));
      expect(report).toHaveBeenCalledTimes(1);
      const complete = vi.fn(success);
      await refresh.run(false, complete);
      expect(complete).toHaveBeenCalledWith(expect.objectContaining({ reloadList: true }));
      expect(report).toHaveBeenLastCalledWith(null);
      await refresh.run(false, complete);
      expect(complete).toHaveBeenLastCalledWith(expect.objectContaining({ reloadList: false }));
    },
  );

  it('does not treat a skipped active note as a completed read of the new event sequence', async () => {
    const report = vi.fn();
    const refresh = new StatusRefresh(report);
    await refresh.run(false, async (request) => {
      request.operation = 'readNote';
      return false;
    });
    const complete = vi.fn(success);
    await refresh.run(false, complete);
    expect(complete).toHaveBeenCalledWith(expect.objectContaining({ reloadList: true }));
    expect(report).not.toHaveBeenCalled();
  });

  it('ignores late failures and late recovery after a newer request or profile change', async () => {
    const report = vi.fn();
    const refresh = new StatusRefresh(report);
    const lateSuccess = refresh.run(false, success);
    await refresh.run(false, fail(failure('io')));
    await lateSuccess;
    const stale = refresh.run(false, fail(failure('full')));
    await refresh.run(true, success);
    await stale;
    const changedProfile = refresh.run(false, fail(failure('permission')));
    refresh.invalidate();
    await changedProfile;
    expect(report.mock.calls.map(([issue]) => issue?.message?.key ?? null)).toEqual([
      'storageIo',
      null,
    ]);
  });

  it.each(['STORAGE_OWNERSHIP_MISMATCH', 'STORAGE_RECOVERY_REQUIRED', 'LOCAL_SCHEMA_TOO_NEW'])(
    'preserves the localized guidance for %s without the IPC payload',
    async (code) => {
      const report = vi.fn();
      const refresh = new StatusRefresh(report);
      const error = failure('busy', code);
      await refresh.run(false, fail(error));
      const [issue] = report.mock.calls[0];
      expect(issue.warn).toBe(true);
      expect(issue.message.code).toBe(code);
      for (const locale of ['zh-CN', 'en'] as const) {
        const text = errorMessageText(issue.message, locale);
        expect(text).toBe(errorText(error, locale));
        expect(text).toContain(code);
        expect(text).not.toContain('private');
      }
      expect(JSON.stringify(issue)).not.toMatch(/private|busy/);
    },
  );

  it('keeps native errors on the fixed translation allowlist', async () => {
    const report = vi.fn();
    const refresh = new StatusRefresh(report);
    await refresh.run(false, fail('STORAGE_RECOVERY_REQUIRED'));
    expect(report).toHaveBeenLastCalledWith({
      operation: 'readStatus',
      message: { key: 'storageRecovery' },
      warn: true,
    });
    await refresh.run(false, fail('STORAGE_RECOVERY_REQUIRED: private path'));
    expect(report).toHaveBeenLastCalledWith({ operation: 'readStatus', message: null, warn: true });
  });

  it.each(['invalidate', 'failed forced refresh'])(
    'retries a committed event sequence after %s interrupts a pending list or note',
    async (supersede) => {
      const report = vi.fn();
      const refresh = new StatusRefresh(report);
      let finish!: (complete: boolean) => void;
      const deferred = new Promise<boolean>((resolve) => {
        finish = resolve;
      });
      const previous = refresh.run(false, async (request) => {
        request.requireList();
        request.operation = supersede === 'invalidate' ? 'readList' : 'readNote';
        return deferred;
      });
      if (supersede === 'invalidate') {
        refresh.invalidate();
      } else {
        const error = failure('full');
        await expect(refresh.run(true, fail(error))).rejects.toBe(error);
      }
      finish(true);
      await previous;
      const complete = vi.fn(success);
      await refresh.run(false, complete);
      expect(complete).toHaveBeenLastCalledWith(expect.objectContaining({ reloadList: true }));
      await refresh.run(false, complete);
      expect(complete).toHaveBeenLastCalledWith(expect.objectContaining({ reloadList: false }));
      expect(report).not.toHaveBeenCalled();
    },
  );

  it('propagates explicit refresh errors even when the background retry is quiet', async () => {
    const report = vi.fn();
    const refresh = new StatusRefresh(report);
    const busy = failure('busy');
    await refresh.run(false, fail(busy));
    await expect(refresh.run(true, fail(busy))).rejects.toBe(busy);
    expect(report).toHaveBeenCalledTimes(1);
    await refresh.run(true, success);
    expect(report).toHaveBeenLastCalledWith(null);
  });
});
