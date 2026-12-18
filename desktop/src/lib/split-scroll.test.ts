import type { EditorView } from '@codemirror/view';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { claimSourceScroll, splitScroll } from './split-scroll';

afterEach(() => vi.unstubAllGlobals());

function fixture() {
  const count = 8192;
  const length = count * 128;
  const queue = new Map<number, FrameRequestCallback>();
  let serial = 0;
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => {
    queue.set(++serial, callback);
    return serial;
  });
  vi.stubGlobal('cancelAnimationFrame', (id: number) => queue.delete(id));
  const frame = () => {
    const current = [...queue.values()];
    queue.clear();
    for (const callback of current) callback(0);
  };
  let resize = () => {};
  let mutate = () => {};
  class Observer {
    observe() {}
    disconnect() {}
  }
  vi.stubGlobal(
    'ResizeObserver',
    class extends Observer {
      constructor(callback: () => void) {
        super();
        resize = callback;
      }
    },
  );
  vi.stubGlobal(
    'MutationObserver',
    class extends Observer {
      constructor(callback: () => void) {
        super();
        mutate = callback;
      }
    },
  );
  const fonts = new EventTarget();
  const pane = (height: number) =>
    Object.assign(new EventTarget(), {
      clientHeight: 250,
      scrollHeight: height,
      scrollTop: 0,
      scrollLeft: 19,
      getBoundingClientRect: () => ({ top: 30 }),
    });
  const source = pane(length);
  const preview = Object.assign(pane(count * 160 + 200), {
    ownerDocument: { fonts },
    querySelector: (selector: string) => (selector === 'article' ? article : null),
  });
  let growth = 0;
  let missing = -1;
  const geometry = vi.fn((i: number) => ({
    top: 30 - preview.scrollTop + 100 + 160 * i + (i % 2) * 20 + (i > 10 ? growth : 0),
  }));
  const readOffset = vi.fn((i: number) => (i === missing ? null : String(i * 128)));
  const article = {
    children: Array.from({ length: count }, (_, i) => ({
      getBoundingClientRect: () => geometry(i),
      getAttribute: (key: string) => (key === 'data-source-from' ? readOffset(i) : null),
    })),
    getBoundingClientRect: () => ({ bottom: 130 + growth + count * 160 - preview.scrollTop }),
  };
  const node = {
    querySelector: (selector: string) => (selector === '.preview-pane' ? preview : null),
  } as unknown as HTMLElement;
  const line = () => ({ top: 0, height: length, from: 0, to: length });
  const view = {
    state: { doc: { length } },
    scrollDOM: source,
    get documentTop() {
      return 30 - source.scrollTop;
    },
    lineBlockAtHeight: line,
    lineBlockAt: line,
  } as unknown as EditorView;
  const action = splitScroll(node, { enabled: true, view, version: '1' });
  const scroll = (pane: typeof source, top: number) => {
    pane.scrollTop = top;
    pane.dispatchEvent(new Event('scroll'));
  };
  return {
    action,
    source,
    preview,
    fonts,
    queue,
    frame,
    scroll,
    geometry,
    readOffset,
    resize: () => resize(),
    mutate: () => mutate(),
    shift: (delta: number) => (growth += delta),
    missing: (index: number) => (missing = index),
    jump: () => claimSourceScroll(view),
    update: (enabled: boolean, version: string, documentKey?: number) =>
      action.update({ enabled, view, version, documentKey }),
  };
}

describe('lazy split geometry', () => {
  it('measures only bracketing blocks, interpolates both axes and preserves horizontal scroll', () => {
    const a = fixture();
    const at = 3100 * 128;
    const top = 100 + 3100 * 160;
    a.scroll(a.source, at + 32);
    a.frame();
    expect(a.preview.scrollTop).toBe(top + 45);
    expect(a.geometry).toHaveBeenCalledTimes(2);
    expect(a.readOffset.mock.calls.length).toBeLessThan(18);
    a.scroll(a.preview, top + 45);
    expect(a.queue.size).toBe(0);
    a.scroll(a.source, at + 64);
    a.frame();
    expect(a.preview.scrollTop).toBe(top + 90);
    expect(a.geometry).toHaveBeenCalledTimes(2);
    a.preview.dispatchEvent(new Event('wheel'));
    a.scroll(a.preview, top + 180 + 35);
    a.frame();
    expect(a.source.scrollTop).toBe(at + 128 + 32);
    expect(a.geometry.mock.calls.length).toBeLessThan(20);
    a.scroll(a.preview, a.preview.scrollHeight - a.preview.clientHeight);
    a.frame();
    expect(a.source.scrollTop).toBe(a.source.scrollHeight - a.source.clientHeight);
    a.scroll(a.preview, 0);
    a.frame();
    expect(a.source.scrollTop).toBe(0);
    expect([a.source.scrollLeft, a.preview.scrollLeft]).toEqual([19, 19]);
    a.action.destroy();
  });

  it('invalidates changed geometry and coalesces resize, font, image and block notifications', () => {
    const a = fixture();
    a.scroll(a.source, 3100 * 128 + 32);
    a.frame();
    let top = a.preview.scrollTop;
    for (const notify of [
      a.resize,
      a.mutate,
      () => a.fonts.dispatchEvent(new Event('loadingdone')),
      () => a.preview.dispatchEvent(new Event('load')),
    ]) {
      a.shift(25);
      notify();
      notify();
      expect(a.queue.size).toBe(1);
      a.frame();
      top += 25;
      expect(a.preview.scrollTop).toBe(top);
    }
    expect(a.geometry).toHaveBeenCalledTimes(10);
    a.missing(3100);
    a.shift(70);
    a.mutate();
    a.frame();
    expect(a.preview.scrollTop).toBe(top);
    a.missing(-1);
    a.update(true, '2');
    a.frame();
    expect(a.preview.scrollTop).toBe(top + 70);
    a.action.destroy();
  });

  it('allows an external outline jump to reclaim the source and forgets the previous note’s leader', () => {
    const a = fixture();
    a.preview.dispatchEvent(new Event('wheel'));
    a.scroll(a.preview, 100 + 3100 * 160);
    a.frame();
    expect(a.source.scrollTop).toBe(3100 * 128);
    a.jump();
    a.scroll(a.source, 248 * 128);
    a.frame();
    expect(a.preview.scrollTop).toBe(100 + 248 * 160);

    a.preview.dispatchEvent(new Event('wheel'));
    a.scroll(a.preview, 100 + 2200 * 160);
    a.source.scrollTop = 500 * 128;
    a.update(true, '1', 2);
    a.frame();
    expect(a.source.scrollTop).toBe(500 * 128);
    expect(a.preview.scrollTop).toBe(100 + 500 * 160);
    a.action.destroy();
  });

  it('retains the tail across an input reflow until the source actually scrolls', () => {
    const a = fixture();
    a.scroll(a.source, a.source.scrollHeight - a.source.clientHeight);
    a.frame();
    const tail = a.preview.scrollTop;
    a.source.dispatchEvent(new Event('beforeinput'));
    a.source.scrollHeight += 45;
    a.update(false, '2');
    a.update(true, '2');
    a.frame();
    expect(a.preview.scrollTop).toBe(tail);
    a.scroll(a.source, 200 * 128);
    a.frame();
    expect(a.preview.scrollTop).toBe(100 + 200 * 160);
    a.action.destroy();
  });

  it('preserves the preview viewport when a short source cannot scroll', () => {
    const a = fixture();
    a.source.scrollHeight = a.source.clientHeight;
    a.preview.dispatchEvent(new Event('wheel'));
    a.scroll(a.preview, 790);
    a.frame();
    a.source.dispatchEvent(new Event('beforeinput'));
    a.update(false, '2');
    a.update(true, '2');
    a.frame();
    expect(a.preview.scrollTop).toBe(790);
    a.action.destroy();
  });

  it('drops stale schedules, defers following and honors a user takeover before the next paint', () => {
    const a = fixture();
    a.scroll(a.source, 3100 * 128);
    const late = [...a.queue.values()][0];
    a.update(false, '2');
    late(0);
    a.preview.dispatchEvent(new Event('pointerdown'));
    a.scroll(a.preview, 100 + 3102 * 160);
    a.frame();
    expect(a.source.scrollTop).toBe(3100 * 128);
    expect(a.geometry).not.toHaveBeenCalled();
    a.update(true, '2');
    a.frame();
    expect(a.source.scrollTop).toBe(3102 * 128);
    a.source.dispatchEvent(new Event('beforeinput'));
    a.scroll(a.source, 1000 * 128);
    a.frame();
    expect(a.preview.scrollTop).toBe(100 + 1000 * 160);
    a.action.destroy();
    a.resize();
    a.mutate();
    a.scroll(a.preview, 0);
    expect(a.queue.size).toBe(0);
  });
});
