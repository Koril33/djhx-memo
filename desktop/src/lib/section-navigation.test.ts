import { afterEach, expect, it, vi } from 'vitest';
import { SectionNavigation } from './section-navigation';

function fixture() {
  vi.useFakeTimers();
  const progress = vi.fn();
  const fail = vi.fn();
  const nav = new SectionNavigation(progress);
  let release!: () => void;
  const pending = new Promise<void>((resolve) => {
    release = resolve;
  });
  return { nav, progress, fail, release, pending };
}
afterEach(() => vi.useRealTimers());

it('does not reveal the loading indicator during a quick transition', async () => {
  const { nav, progress, fail, pending, release } = fixture();
  const job = nav.start(async () => pending, fail);
  await vi.advanceTimersByTimeAsync(199);
  expect(progress).not.toHaveBeenCalled();
  release();
  await job;
  await vi.advanceTimersByTimeAsync(500);
  expect(progress).not.toHaveBeenCalledWith(true);
  expect(fail).not.toHaveBeenCalled();
  expect(nav.active).toBe(false);
});

it('starting another navigation cancels stale work and resets its delay', async () => {
  const { nav, progress, fail, pending, release } = fixture();
  let blocked = false;
  const first = nav.start(async (signal) => {
    await pending;
    blocked = signal.aborted;
    throw new Error('late');
  }, fail);
  await vi.advanceTimersByTimeAsync(200);
  expect(progress).toHaveBeenLastCalledWith(true);
  let complete!: () => void;
  const second = nav.start(
    () =>
      new Promise<void>((resolve) => {
        complete = resolve;
      }),
    fail,
  );
  await vi.advanceTimersByTimeAsync(199);
  expect(progress).toHaveBeenLastCalledWith(false);
  release();
  await first;
  expect(blocked).toBe(true);
  expect(fail).not.toHaveBeenCalled();
  expect(nav.active).toBe(true);
  await vi.advanceTimersByTimeAsync(1);
  expect(progress).toHaveBeenLastCalledWith(true);
  complete();
  await second;
  expect(progress).toHaveBeenLastCalledWith(false);
});

it('a failed request belongs only to its section and can be retried', async () => {
  const { nav, progress, fail, pending, release } = fixture();
  const error = new Error('network');
  const failed = nav.start(async () => {
    await pending;
    throw error;
  }, fail);
  await vi.advanceTimersByTimeAsync(300);
  release();
  await failed;
  expect(fail).toHaveBeenCalledExactlyOnceWith(error);
  expect(progress).toHaveBeenLastCalledWith(false);
  let signal: AbortSignal | undefined;
  const retry = nav.start(async (attempt) => {
    signal = attempt;
  }, fail);
  nav.cancel();
  await retry;
  expect(signal?.aborted).toBe(true);
  expect(nav.active).toBe(false);
});
