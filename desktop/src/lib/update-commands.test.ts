import { expect, it, vi } from 'vitest';
import { get } from 'svelte/store';
import {
  runUpdateCommand,
  installAfterSave,
  runUpdateChange,
  policyChangePending,
  sourceChangePending,
  updateCommandPending,
} from './update-commands';

it('reports a local commit failure without opening the installer', async () => {
  const install = vi.fn();
  const editor = { finishLifecycle: vi.fn().mockRejectedValue(new Error('')) };
  await expect(installAfterSave(editor, install)).rejects.toThrow('UPDATE_SAVE');
  expect(install).not.toHaveBeenCalled();
});

it('retains the installer error after local commit', async () => {
  const install = vi.fn().mockRejectedValue('UPDATE_LINUX_AUTH');
  const editor = {
    finishLifecycle: async (finish: () => Promise<unknown>) => {
      await finish();
    },
  };
  await expect(installAfterSave(editor, install)).rejects.toBe('UPDATE_LINUX_AUTH');
  expect(install).toHaveBeenCalledOnce();
});

it('retains the command barrier while a settings subscriber unmounts and remounts', async () => {
  let finish!: (value: string) => void;
  const pending = new Promise<string>((resolve) => {
    finish = resolve;
  });
  const unsubscribe = updateCommandPending.subscribe(() => {});
  const first = runUpdateCommand(() => pending);
  unsubscribe();
  let remounted = false;
  const close = updateCommandPending.subscribe((value) => {
    remounted = value;
  });
  expect(remounted).toBe(true);
  let submitted = false;
  expect(
    await runUpdateCommand(async () => {
      submitted = true;
    }),
  ).toBeUndefined();
  expect(submitted).toBe(false);
  finish('ready');
  expect(await first).toBe('ready');
  expect(remounted).toBe(false);
  close();
});

it('releases a failed command for retry without concealing its error', async () => {
  await expect(
    runUpdateCommand(async () => {
      throw new Error('fixture');
    }),
  ).rejects.toThrow('fixture');
  expect(get(updateCommandPending)).toBe(false);
  expect(await runUpdateCommand(async () => 'retried')).toBe('retried');
});

it.each(['source', 'preferences'] as const)(
  'sends %s intent immediately, then waits for the real transfer receipt',
  async (kind) => {
    let finish!: () => void;
    const transfer = runUpdateCommand(
      () =>
        new Promise<void>((resolve) => {
          finish = resolve;
        }),
    );
    const current = kind === 'source' ? sourceChangePending : policyChangePending;
    const send = vi.fn().mockResolvedValue('confirmed');
    const change = runUpdateChange(kind, send);
    await Promise.resolve();
    expect(send).toHaveBeenCalledOnce();
    expect(get(current)).toBe(true);
    expect(await runUpdateCommand(async () => 'overlap')).toBeUndefined();
    expect(await runUpdateChange('source', send)).toBeUndefined();
    expect(send).toHaveBeenCalledOnce();
    finish();
    await transfer;
    expect(await change).toBe('confirmed');
    expect(get(current)).toBe(false);
  },
);
