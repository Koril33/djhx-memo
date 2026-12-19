import { afterEach, expect, it, vi } from 'vitest';
import { makeCopy, textFromNote, type CopyContext } from './note-copy';

const fixture = 'A **B *C* D** *E* `F` 中文';
const options = { image: 'Image', dark: false, dated: false, brand: false };
const context: CopyContext = {
  save: vi.fn(),
  getImage: vi.fn(),
  dispose: vi.fn(),
};

// The browser integration suite checks real rendering. Fixed metrics here give
// stable assertions for glyph positions on both sides of an inline font change.
function canvas() {
  const calls: { text: string; font: string; x: number; y: number }[] = [];
  vi.stubGlobal('document', {
    createElement: () => {
      const ctx = {
        font: '',
        measureText: () => ({ width: ctx.font.includes('56px') ? 28 : 7 }),
        clearRect: vi.fn(),
        fillRect: vi.fn(),
        scale: vi.fn(),
        drawImage: vi.fn(),
        fillText(text: string, x: number, y: number) {
          calls.push({ text, x, y, font: ctx.font });
        },
        getImageData: () => ({ data: new Uint8ClampedArray(4) }),
      };
      return {
        getContext: () => ctx,
        toBlob: (callback: (blob: Blob) => void) => callback(new Blob(['canvas'])),
      };
    },
  });
  return calls;
}
afterEach(() => vi.unstubAllGlobals());

it('consumes nested emphasis without adding Markdown to a plain copy', () => {
  expect(textFromNote(fixture, 'Image')).toBe('A B C D E F 中文');
});

it('draws successive inline styles on the same PNG baseline and wraps without losing emphasis', async () => {
  const calls = canvas();
  await makeCopy(
    fixture + '\n\n**' + 'X'.repeat(90) + '**',
    'png',
    options,
    context,
    new AbortController().signal,
  );
  const first = calls.filter((call) => call.y === calls[0].y);
  expect(first.map((call) => call.text).join('')).toBe('A B C D E F 中文');
  expect(first.find((call) => call.text === 'B ')).toMatchObject({
    x: 50,
    font: '700 14px sans-serif',
  });
  expect(first.find((call) => call.text === 'C')).toMatchObject({
    x: 64,
    font: 'italic 700 14px sans-serif',
  });
  expect(first.find((call) => call.text === 'E')?.font).toBe('italic 14px sans-serif');
  expect(first.find((call) => call.text === 'F')?.font).toBe('14px monospace');
  const wrapped = calls.filter((call) => call.text.startsWith('X'));
  expect(wrapped).toHaveLength(2);
  expect(wrapped.every((call) => call.x === 36 && call.font === '700 14px sans-serif')).toBe(true);
  expect(wrapped.map((call) => call.text).join('')).toBe('X'.repeat(90));
});

it('creates separate searchable PDF glyph subsets without restarting the line', async () => {
  const calls = canvas();
  const pdf = await makeCopy(fixture, 'pdf', options, context, new AbortController().signal);
  const content = await pdf.blob.text();
  const glyphs = calls.map((call) => call.font);
  expect(new Set(glyphs)).toEqual(
    new Set([
      '56px sans-serif',
      '700 56px sans-serif',
      'italic 700 56px sans-serif',
      'italic 56px sans-serif',
      '56px monospace',
    ]),
  );
  expect(content).toContain('<4e2d>');
  expect(content).toContain('<6587>');
  const x = [...content.matchAll(/14 Tf (\d+) \d+ Td/g)].map((match) => Number(match[1]));
  expect(x.slice(0, 3)).toEqual([36, 50, 64]);
  expect(x.every((value, index) => !index || value > x[index - 1])).toBe(true);
});
