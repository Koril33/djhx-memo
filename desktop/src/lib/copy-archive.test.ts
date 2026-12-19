import { expect, it, vi } from 'vitest';
import { makeCopy } from './note-copy';

it('rewrites only the live occurrence after identical literal image examples', async () => {
  const hash = 'a'.repeat(64);
  const image = '![](djhx:attachment/sha256/' + hash + ')';
  const examples = [
    '\\' + image,
    '<!-- ' + image + ' -->',
    '`' + image + '`',
    '```\n' + image + '\n```',
  ].join('\n\n');
  const getImage = vi.fn(async () => new Blob([new Uint8Array([1])], { type: 'image/png' }));
  const out = await makeCopy(
    examples + '\n\n' + image + '\n\n' + image,
    'zip',
    { dark: false, brand: false, dated: false, image: 'Image' },
    { getImage, save: vi.fn(), dispose: vi.fn() },
    new AbortController().signal,
  );
  const relative = '![](attachments/' + hash + '.png)';
  // ZIP method 0 stores the UTF-8 Markdown exactly as it will be extracted.
  expect(await out.blob.text()).toContain(examples + '\n\n' + relative + '\n\n' + relative);
  expect(getImage).toHaveBeenCalledTimes(1);
});
