import { afterEach, describe, expect, it, vi } from 'vitest';
import { NativeFrames, type ImageFrame } from './native-frames';
import { type ImageNode } from './attachment-preview';
import { renderMarkdown } from './markdown';

const note = { key: 'A', profileId: 'profile', generation: '3', noteId: 'id', selection: '7' };
const uri = `djhx:attachment/sha256/${'a'.repeat(64)}?h=480&w=640`;
const ref = `![](${uri})`;
const source = '汉字🙂\n\n' + Array(10).fill(ref).join('\n\n');
const nodes: ImageNode[] = Array.from(source.matchAll(/!\[\]/g), (match) => ({
  start: match.index,
  end: match.index + ref.length,
  url: 'djhx-image://localhost/' + crypto.randomUUID(),
  width: 640,
  height: 480,
  alt: '',
}));

function scenario() {
  const prepare = vi.fn(
    async (_page: string, _serial: number, json: string | null): Promise<ImageNode[]> =>
      json ? nodes : [],
  );
  const page = vi.fn(async () => 'page');
  const selection = vi.fn(async () => '7');
  const publish = vi.fn<(frame: ImageFrame | null) => void>();
  const frames = new NativeFrames({ prepare, page, selection }, publish);
  const result = () => publish.mock.lastCall?.[0];
  const render = () =>
    renderMarkdown(
      source,
      true,
      '1',
      'en',
      undefined,
      result()?.nodes,
      undefined,
      result()?.status,
    );
  return { frames, prepare, page, selection, result, render };
}

afterEach(() => vi.useRealTimers());

describe('page-scoped native preview requests', () => {
  it.each(['success', 'failure'] as const)(
    'discards late same-key %s after A → clear → A',
    async (outcome) => {
      vi.useFakeTimers();
      const { frames, prepare, result, render } = scenario();
      let finish!: () => void;
      prepare.mockImplementationOnce(
        () =>
          new Promise((resolve, reject) => {
            finish = () => (outcome === 'success' ? resolve([]) : reject(new Error('stale')));
          }),
      );
      frames.request(note);
      await vi.advanceTimersByTimeAsync(0);
      expect(render()).toContain('Preparing image');
      expect(render()).not.toContain('Automatic loading blocked');
      frames.request(null);
      await vi.advanceTimersByTimeAsync(0);
      frames.request(note);
      await vi.advanceTimersByTimeAsync(0);
      expect(result()?.nodes).toEqual(nodes);
      finish();
      await vi.runAllTimersAsync();
      expect(render().match(/data-attachment-url=/g)).toHaveLength(10);
      expect(prepare.mock.calls.map(([page, serial, json]) => [page, serial, !!json])).toEqual([
        ['page', 1, true],
        ['page', 2, false],
        ['page', 3, true],
      ]);
    },
  );

  it('revokes before resolving a selection anchor and never issues a late preparation', async () => {
    vi.useFakeTimers();
    const { frames, prepare, selection, result } = scenario();
    let resume!: (value: string) => void;
    selection.mockImplementationOnce(() => new Promise((resolve) => (resume = resolve)));
    frames.request({ ...note, selection: undefined });
    await vi.advanceTimersByTimeAsync(0);
    expect(prepare).toHaveBeenCalledWith('page', 1, null);
    frames.request({ ...note, key: 'B', profileId: 'other', selection: '99' });
    await vi.advanceTimersByTimeAsync(0);
    resume('7');
    await vi.runAllTimersAsync();
    expect(prepare).toHaveBeenCalledTimes(2);
    expect(JSON.parse(prepare.mock.lastCall![2]!)).toMatchObject({
      profile_id: 'other',
      selection_revision: '99',
    });
    expect(result()?.key).toBe('B');
  });

  it('bounds retries, ignores repeated state polls, and accepts explicit retry for the same snapshot', async () => {
    vi.useFakeTimers();
    const { frames, prepare, render, result } = scenario();
    prepare.mockRejectedValueOnce('busy').mockRejectedValueOnce('busy');
    frames.request(note);
    await vi.runAllTimersAsync();
    for (let i = 0; i < 5; i++) frames.request({ ...note });
    await vi.runAllTimersAsync();
    expect(prepare).toHaveBeenCalledTimes(2);
    expect(result()?.status).toBe('failed');
    expect(render()).toContain('Retry loading image');
    expect(render()).not.toContain('Automatic loading blocked');
    frames.retryCurrent();
    await vi.runAllTimersAsync();
    expect(result()?.status).toBe('ready');
    expect(render().match(/data-attachment-url=/g)).toHaveLength(10);
    frames.request(null);
    await vi.runAllTimersAsync();
    expect(result()).toBeNull();
    expect(prepare.mock.lastCall![2]).toBeNull();
  });

  it('keeps invalid internal addresses, unsaved references and external resources distinct', () => {
    const html = renderMarkdown(
      `${ref} ![](djhx:attachment/bad) ![](https://example.invalid/example)`,
      true,
      '1',
      'en',
    );
    expect(html.match(/Image unavailable/g)).toHaveLength(1);
    expect(html.match(/Automatic loading blocked/g)).toHaveLength(1);
    expect(html).toContain('Invalid image reference');
    expect(html).not.toContain('data-attachment-url');
    expect(html).not.toContain('example.invalid');
    const malformed = renderMarkdown(
      `![](djhx:attachment/sha256/${'a'.repeat(64)}extra)`,
      true,
      '1',
      'en',
      undefined,
      [],
      undefined,
      'preparing',
    );
    expect(malformed).toContain('Invalid image reference');
    expect(malformed).not.toContain('Preparing image');
  });
});
