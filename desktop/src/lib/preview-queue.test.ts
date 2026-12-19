import { afterEach, expect, it, vi } from 'vitest';
import { previewQueue } from './preview-queue';

function setup() {
  vi.useFakeTimers();
  const published: number[] = [];
  const queue = previewQueue<{ version: number }>(({ version }) => published.push(version));
  const send = (version: number, scope = 'A', composing = false, immediate = false) =>
    queue.submit({ version }, scope, composing, immediate);
  return { queue, send, published };
}
afterEach(() => vi.useRealTimers());

it('coalesces bursts, bounds continuous typing, and ignores duplicate status ticks', () => {
  const { send, published } = setup();
  send(0);
  for (let i = 1; i <= 5; i++) {
    send(i);
    vi.advanceTimersByTime(100);
  }
  expect(published).toEqual([0, 5]);
  send(6);
  vi.advanceTimersByTime(100);
  send(6);
  vi.advanceTimersByTime(20);
  expect(published).toEqual([0, 5, 6]);
});

it('never paints candidates or old documents and commits immediately after composition', () => {
  const { queue, send, published } = setup();
  send(0);
  send(1);
  send(1, 'A', true);
  send(2, 'A', true);
  vi.advanceTimersByTime(500);
  expect(published).toEqual([0]);
  send(3);
  expect(published).toEqual([0, 3]);
  send(4);
  send(5, 'B');
  send(6, 'B', false, true);
  send(7, 'B');
  queue.cancel();
  vi.runAllTimers();
  expect(published).toEqual([0, 3, 5, 6]);
});
