import { expect, it } from 'vitest';
import { estimatedPages } from './note-copy';

it('estimates PNG pagination without requesting attachments', () => {
  const ref = 'djhx:attachment/sha256/' + 'a'.repeat(64);
  const screenshot = '![](' + ref + '?w=922&h=2048)';
  expect(estimatedPages('text\n\n'.repeat(120), false)).toBe(2);
  expect(estimatedPages([screenshot, screenshot].join('\n\n'), true)).toBe(2);
  expect(estimatedPages('~~~\n' + screenshot + '\n~~~', true)).toBe(1);
  expect(estimatedPages('![](' + ref + ')', false)).toBeUndefined();
  expect(estimatedPages('a'.repeat(65537), true)).toBeUndefined();
});
