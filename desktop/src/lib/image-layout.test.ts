import { describe, expect, it, vi } from 'vitest';
import { attachmentViewport } from './attachment-preview';
import { ImageLayouts } from './image-layout';
import { withdrawImages, type ImageFrame } from './native-frames';
import { projectDocument, withoutGrants } from './projection';

const a = '![](djhx:attachment/sha256/' + 'a'.repeat(64) + '?h=22&w=16)';
const b = a.replace('a'.repeat(64), 'b'.repeat(64));
const source = ['首行 🌱', a, a, '中间', b, '尾行'].join('\r\n\r\n');
function receipt(text = source): ImageFrame {
  return {
    key: 'current',
    status: 'ready',
    nodes: Array.from(text.matchAll(/!\[\]\([^)]+\)/g), (m) => ({
      start: m.index,
      end: m.index + m[0].length,
      alt: '',
      width: 16,
      height: 22,
      url: 'djhx-image://localhost/' + crypto.randomUUID(),
    })),
  };
}

describe('decoded desktop attachment continuity', () => {
  it('keeps ordered slots across text on either side, repeated references and undo without ever granting draft reads', () => {
    const layouts = new ImageLayouts();
    const initial = receipt();
    const before = layouts.project('scope', source, initial)!;
    expect(before.grants?.size).toBe(3);
    expect(new Set(before.nodes.map((n) => n.slot)).size).toBe(3);
    expect(before.nodes.every((n) => n.url === null)).toBe(true);
    for (const next of [
      source + 'x',
      '☀️' + source,
      source.replace('中间', '中间x'),
      source.replaceAll('\r\n', '\n'),
      source,
    ]) {
      expect(layouts.matches(next)).toBe(true);
      const draft = layouts.project('scope', next, null)!;
      expect(draft.grants).toBeUndefined();
      expect(withdrawImages(before.nodes, draft)).toBe(false);
      expect(draft.nodes.map((n) => next.slice(n.start, n.end))).toEqual([a, a, b]);
      const input = withoutGrants({
        source: next,
        preview: true,
        outline: false,
        language: 'en',
        interactive: true,
        version: '3',
        images: draft.nodes,
      });
      const blocks = projectDocument(input)
        .blocks.map((block) => block.body)
        .join('');
      expect(blocks.match(/ data-attachment-slot=/g)).toHaveLength(3);
      expect(blocks).not.toMatch(/Preparing image|data-attachment-url|djhx-image:/);
      const approved = receipt(next);
      const refreshed = layouts.project('scope', next, approved)!;
      expect(refreshed.nodes).toBe(draft.nodes);
      expect([...refreshed.grants!.values()]).toEqual(approved.nodes.map((n) => n.url));
      expect(layouts.project('scope', next, approved)).toBe(refreshed);
    }
  });
  it.each([
    source.replace(a, b),
    source.replace(a, ''),
    source + '\n\n' + a,
    source.replace('h=22', 'h=24'),
    source.replace('![]', '![alt]'),
    source.replace(a, '![](https://example.invalid)'),
    source.replace(a, '![](djhx:attachment/bad)'),
  ])('withdraws before the next projection on changed or ambiguous images (%#)', (other) => {
    const layouts = new ImageLayouts();
    const original = layouts.project('scope', source, receipt())!;
    expect(layouts.matches(other)).toBe(false);
    expect(layouts.project('scope', other, null)).toBeUndefined();
    expect(withdrawImages(original.nodes, layouts.project('scope', source, receipt())!)).toBe(true);
  });
  it('drops display state on a failed, empty, null, mismatched, or revoked grant', () => {
    for (const failure of [
      'failed',
      'empty',
      'partial',
      'missing',
      'invalid',
      'position',
      'dimensions',
      'switch',
      'hidden',
    ]) {
      const layouts = new ImageLayouts();
      const before = layouts.project('scope', source, receipt())!;
      const next = receipt();
      if (failure === 'failed') next.status = 'failed';
      if (failure === 'empty') next.nodes = [];
      if (failure === 'partial') next.nodes = next.nodes.slice(1);
      if (failure === 'missing') next.nodes[0].url = null;
      if (failure === 'invalid') next.nodes[0].url = 'https://example.invalid';
      if (failure === 'position') next.nodes[0].start++;
      if (failure === 'dimensions') next.nodes[2].width = 31;
      const updated = layouts.project(
        failure === 'hidden' ? '' : failure === 'switch' ? 'new scope' : 'scope',
        source,
        next,
      );
      expect(withdrawImages(before.nodes, updated ?? null)).toBe(true);
      expect(withdrawImages(before.nodes, layouts.project('scope', source, receipt())!)).toBe(true);
    }
  });
  it('never assigns a slot to an extra code example or a forged attribute', () => {
    const next = source + '\n\n`' + a + '`\n\n<span data-attachment-slot="1-0">';
    const layouts = new ImageLayouts();
    const grant = layouts.project('scope', next, receipt())!;
    const blocks = projectDocument({
      source: next,
      preview: true,
      outline: false,
      language: 'en',
      interactive: true,
      version: '1',
      images: grant.nodes,
    })
      .blocks.map((block) => block.body)
      .join('');
    expect(blocks.match(/ data-attachment-slot="/g)).toHaveLength(3);
    expect(layouts.project('scope', next + 'z', null)).toBeUndefined();
  });
});

it('suspends reads during draft edits, keeps decoded pixels, and rejects a late completion', async () => {
  const reads: string[] = [];
  let intersect!: (entries: { target: unknown; isIntersecting: boolean }[]) => void;
  class Observer {
    constructor(cb: typeof intersect) {
      intersect = cb;
    }
    observe() {}
    disconnect() {}
  }
  vi.stubGlobal('IntersectionObserver', Observer);
  function target(slot: string) {
    const attrs = { attachmentSlot: slot } as { attachmentSlot: string; attachmentUrl?: string };
    const node = {
      isConnected: true,
      dataset: attrs,
      inert: false,
      removeAttribute() {
        delete attrs.attachmentUrl;
      },
      hasAttribute() {
        return !!attrs.attachmentUrl;
      },
      classList: { add: vi.fn(), remove: vi.fn() },
      append(img: HTMLImageElement) {
        Object.defineProperty(img, 'parentElement', { value: node });
        node.image = img;
      },
      querySelector() {
        return node.image;
      },
      image: undefined as HTMLImageElement | undefined,
    };
    return node;
  }
  const nodes = [target('a'), target('b')];
  const article = {
    ownerDocument: {
      createElement: () => ({
        naturalWidth: 1,
        naturalHeight: 1,
        set src(value: string) {
          reads.push(value);
        },
        setAttribute: vi.fn(),
        removeAttribute: vi.fn(),
        remove: vi.fn(),
      }),
    },
    querySelectorAll: () => nodes,
    contains: () => true,
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
  };
  const grant = () => 'djhx-image://localhost/' + crypto.randomUUID();
  const urls = [grant(), grant(), grant(), grant()];
  try {
    const view = attachmentViewport(article as unknown as HTMLElement, 'initial');
    view.bind(
      new Map([
        ['a', urls[0]],
        ['b', urls[1]],
      ]),
    );
    await Promise.resolve();
    intersect(nodes.map((n) => ({ target: n, isIntersecting: true })));
    const first = nodes[0].image!;
    first.onload!(new Event('load'));
    const second = nodes[1].image!;
    const stale = second.onload!;
    expect(reads).toEqual(urls.slice(0, 2));
    view.renewGrants();
    expect(nodes.every((n) => n.inert && !n.dataset.attachmentUrl)).toBe(true);
    expect(first.remove).not.toHaveBeenCalled();
    expect(second.remove).toHaveBeenCalledOnce();
    stale.call(second, new Event('load'));
    intersect(nodes.map((n) => ({ target: n, isIntersecting: true })));
    expect(reads).toHaveLength(2);
    view.renewGrants(
      new Map([
        ['a', urls[2]],
        ['b', urls[3]],
      ]),
    );
    expect(nodes.every((n) => !n.inert)).toBe(true);
    expect(nodes[0].image).toBe(first);
    expect(reads).toEqual([urls[0], urls[1], urls[3]]);
    view.withdraw();
    expect(first.remove).toHaveBeenCalledOnce();
    expect(nodes.every((n) => n.inert && !n.dataset.attachmentUrl)).toBe(true);
    view.destroy();
  } finally {
    vi.unstubAllGlobals();
  }
});
