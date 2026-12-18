import { expect, it, vi } from 'vitest';
import { withdrawImages } from './native-frames';
import { ProjectionController } from './projection-controller';
import { projectDocument, type Projection } from './projection';
import { renderBlocks, blockHtml } from './markdown';
import { changedBlocks } from './preview-patch';

const text = '普通文字\n\n'.repeat(12000);
const request = (version: string, source = text): Projection => ({
  source,
  version,
  interactive: true,
  preview: true,
  outline: true,
  language: 'en',
});

function harness() {
  const posted: { ticket: number; input: Projection }[] = [];
  const worker = {
    postMessage: (msg: (typeof posted)[number]) => posted.push(msg),
    terminate: vi.fn(),
    onmessage: vi.fn<(event: { data: unknown }) => void>(),
    onerror: () => {},
  };
  const published = vi.fn();
  const queue = new ProjectionController(published, () => worker as unknown as Worker);
  const reply = (ticket: number) =>
    worker.onmessage({ data: { ticket, result: { headings: [], blocks: [] } } });
  return { posted, worker, published, queue, reply };
}

it('coalesces work, ignores superseded snapshots and reuses an identical submission', () => {
  const { posted, published, queue, reply } = harness();
  const a = queue.submit('doc', request('a'));
  queue.submit('doc', request('b'));
  const c = queue.submit('doc', request('c'));
  expect(queue.submit('doc', request('c'))).toBe(c);
  expect(posted.map((x) => x.input.version)).toEqual(['a']);
  reply(a);
  expect(published).not.toHaveBeenCalled();
  expect(posted.map((x) => x.input.version)).toEqual(['a', 'c']);
  reply(a);
  expect(published).not.toHaveBeenCalled();
  reply(c);
  expect(published).toHaveBeenCalledExactlyOnceWith({
    ticket: c,
    markup: '',
    blocks: [],
    headings: [],
    grants: undefined,
  });
  queue.destroy();
});

it('cancels on short input, close and destruction even if an old message was already enqueued', () => {
  const { worker, published, queue } = harness();
  const id = queue.submit('doc', request('1'));
  const delayed = worker.onmessage;
  const now = queue.submit('doc', request('2', '# current'));
  delayed({ data: { ticket: id, result: { blocks: [], headings: [] } } });
  expect(worker.terminate).toHaveBeenCalledTimes(1);
  expect(published.mock.lastCall?.[0]).toMatchObject({
    ticket: now,
    headings: [{ label: 'current' }],
  });
  queue.submit('doc', null);
  expect(published.mock.lastCall?.[0]).toBeNull();
  queue.submit('doc', request('3'));
  queue.destroy();
  expect(queue.submit('doc', request('4'))).toBe(0);
  expect(published).toHaveBeenCalledTimes(2);
});

it('keeps action versions, heading coordinates and repeated paragraphs aligned across a local edit', () => {
  const a = '## 🥝\r\n\r\nrepeat\r\n\r\nrepeat\r\n\r\n- [ ] done\r\n\r\nTitle\r\n===';
  const b = a.replace('repeat', '新 repeat');
  const first = projectDocument(request('1', a)),
    second = projectDocument(request('2', b));
  expect(changedBlocks(first.blocks, second.blocks)).toEqual([1, 3]);
  expect(second.headings[1].offset - first.headings[1].offset).toBe(2);
  expect(second.blocks[2].body).toBe(first.blocks[2].body);
  expect(blockHtml(second.blocks[3])).toContain('data-preview-version="2"');
  expect(blockHtml(second.blocks[3])).toContain('data-task-line="6"');
  expect(changedBlocks(second.blocks, renderBlocks(b.replace('done', 'other')))).toBeNull();
});

it('rejects positional reuse when an edit changes global link definitions, structures or image permissions', () => {
  const link = '[one][ref]\n\n[ref]: https://example.org/';
  expect(changedBlocks(renderBlocks(link), renderBlocks(link + 'changed'))).toBeNull();
  expect(changedBlocks(renderBlocks('same'), renderBlocks('same\n\nsame'))).toBeNull();
  expect(changedBlocks(renderBlocks('# ok'), renderBlocks('## ok'))).toBeNull();
  const s = '![](djhx:attachment/sha256/' + 'a'.repeat(64) + ')';
  expect(
    changedBlocks(projectDocument({ ...request('1', s), webImages: true }).blocks, renderBlocks(s)),
  ).toBeNull();
});

it('withdraws old pixels before the worker returns if a carried grant disappears', () => {
  const node = {
    start: 0,
    end: 12,
    width: 32,
    height: 64,
    alt: '',
    url: 'djhx-image://localhost/11111111-1111-4111-8111-111111111111',
  };
  const before = [node];
  const after = {
    key: '2',
    status: 'ready' as const,
    carriedFrom: '1',
    nodes: [{ ...node, url: node.url.replaceAll('1', '2') }],
  };
  expect(withdrawImages(before, after)).toBe(false);
  expect(withdrawImages(before, { ...after, nodes: [] })).toBe(true);
  expect(withdrawImages(before, { ...after, nodes: [{ ...node, url: null }] })).toBe(true);
  expect(withdrawImages(before, { ...after, nodes: [{ ...node, start: 1 }] })).toBe(true);
  expect(withdrawImages(before, { ...after, carriedFrom: undefined })).toBe(true);
  expect(withdrawImages(before, null)).toBe(true);
});
