import { afterEach, describe, expect, it, vi } from 'vitest';
import { forgetSession, session } from './api';
import { browserPictures } from './browser-pictures';

const png = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGPQTlrzHwAELgI5+NDgWAAAAABJRU5ErkJggg==',
  'base64',
);
const url = 'a'.repeat(64);
const node = { isConnected: true, dataset: { attachmentUrl: url } } as unknown as HTMLElement;
const blob = new Blob([png], { type: 'image/png' });
const click = vi.fn();

async function setup(picker?: () => Promise<unknown>) {
  const job = new AbortController();
  vi.stubGlobal(
    'fetch',
    vi
      .fn()
      .mockResolvedValue(Response.json({ protocol_version: 2, session_tag: 'picture-session' })),
  );
  await session();
  vi.stubGlobal('window', { isSecureContext: true, showSaveFilePicker: picker });
  vi.stubGlobal('document', {
    createElement: () => ({ click, remove: vi.fn() }),
    body: { append: vi.fn() },
  });
  const provider = browserPictures(
    new WeakMap([[node, blob]]),
    async () => {
      throw Error('unexpected request');
    },
    () => 'picture-session',
  );
  const picture = await provider.load({ node, url, alt: 'sample' }, job.signal);
  return { picture, job, provider };
}
afterEach(() => {
  forgetSession();
  vi.unstubAllGlobals();
  vi.useRealTimers();
  click.mockClear();
});

describe('bound picture outputs', () => {
  it('saves the exact verified blob with a neutral filename and closes before success', async () => {
    const writer = { write: vi.fn(), close: vi.fn(), abort: vi.fn() };
    const picker = vi.fn(async () => ({ createWritable: async () => writer }));
    const { picture } = await setup(picker);
    expect(picture).toMatchObject({ width: 1, height: 1, size: png.length, mime: 'image/png' });
    expect(await picture.save()).toBe('saved');
    expect(picker).toHaveBeenCalledWith(expect.objectContaining({ suggestedName: 'image.png' }));
    expect(writer.write.mock.calls[0][0]).toBe(blob);
    expect(writer.close).toHaveBeenCalledOnce();
    expect(writer.abort).not.toHaveBeenCalled();
    picture.release?.();
  });
  it('does not fall through to downloads on cancel, denial, or revoked authority', async () => {
    const picker = vi
      .fn()
      .mockRejectedValueOnce(new DOMException('cancel', 'AbortError'))
      .mockRejectedValueOnce(new DOMException('denied', 'NotAllowedError'));
    const { picture } = await setup(picker);
    expect(await picture.save()).toBe('cancelled');
    await expect(picture.save()).rejects.toHaveProperty('name', 'NotAllowedError');
    forgetSession();
    await expect(picture.save()).rejects.toThrow('ATTACHMENT_UNAVAILABLE');
    await expect(picture.copy()).rejects.toThrow('ATTACHMENT_UNAVAILABLE');
    expect(picker).toHaveBeenCalledTimes(2);
    expect(click).not.toHaveBeenCalled();
    picture.release?.();
  });
  it('cancels a pending picker when its original snapshot is superseded', async () => {
    const createWritable = vi.fn();
    const { job, picture } = await setup(async () => ({ createWritable }));
    const result = picture.save();
    job.abort();
    await expect(result).rejects.toHaveProperty('name', 'AbortError');
    expect(createWritable).not.toHaveBeenCalled();
    expect(click).not.toHaveBeenCalled();
    picture.release?.();
  });
  it('aborts a pending write on session expiry without committing the output', async () => {
    const writer = {
      write: vi.fn(() => forgetSession()),
      close: vi.fn(),
      abort: vi.fn(async () => {}),
    };
    const { picture } = await setup(async () => ({ createWritable: async () => writer }));
    await expect(picture.save()).rejects.toThrow('ATTACHMENT_UNAVAILABLE');
    expect(writer.close).not.toHaveBeenCalled();
    expect(writer.abort).toHaveBeenCalledOnce();
    picture.release?.();
  });
  it('reports only a requested download without a picker', async () => {
    vi.useFakeTimers();
    const { provider, picture } = await setup();
    expect(provider.picker).toBe(false);
    expect(await picture.save()).toBe('requested');
    expect(click).toHaveBeenCalledOnce();
    picture.release?.();
    vi.runAllTimers();
  });
  it('writes just one full PNG clipboard representation', async () => {
    const { picture } = await setup();
    const write = vi.fn();
    vi.stubGlobal('navigator', { clipboard: { write } });
    vi.stubGlobal(
      'ClipboardItem',
      class {
        constructor(readonly data: Record<string, Promise<Blob>>) {}
      },
    );
    await picture.copy();
    const [entry] = write.mock.calls[0][0];
    expect(Object.keys(entry.data)).toEqual(['image/png']);
    expect(await entry.data['image/png']).toBe(blob);
    picture.release?.();
  });
});
