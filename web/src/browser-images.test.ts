import { describe, expect, it } from 'vitest';
import { imageBlock, withinImageLimit } from './browser-images';

describe('image edits', () => {
  it('preserves inline placement for a single file', () => {
    expect(imageBlock(['image'], 'left', 'right')).toBe('image');
  });

  it('separates an ordered batch without adding blank lines at document boundaries', () => {
    expect(imageBlock(['b', 'a', 'b'], '', '')).toBe('b\n\na\n\nb');
    expect(imageBlock(['a', 'b'], 'left', 'right')).toBe('\n\na\n\nb\n\n');
  });

  it('only supplies missing line breaks at either edge of a selection', () => {
    expect(imageBlock(['a', 'b'], 'left\n', '\nright')).toBe('\na\n\nb\n');
    expect(imageBlock(['a', 'b'], 'left\n\n', '\n\n\nright')).toBe('a\n\nb');
    expect(imageBlock(['b', 'c'], 'a\n\n', 'right')).toBe('b\n\nc\n\n');
  });
});

describe('attachment node limit', () => {
  const uri = 'djhx:attachment/sha256/' + 'b'.repeat(64);
  const image = '![](' + uri + ')\n\n';
  it('counts occurrences including reference-style images and escaped destinations', () => {
    const source = image.repeat(99) + '![x][ref]\n\n[ref]: <' + uri + '> "title"\n\n';
    expect(withinImageLimit(source)).toBe(true);
    expect(withinImageLimit(source + image)).toBe(false);
    expect(withinImageLimit(source + image.replace(':', '&#58;'))).toBe(false);
    expect(withinImageLimit(source + image.replace(':', '\\:'))).toBe(false);
  });
  it('ignores examples, invalid destinations and external images', () => {
    const tick = String.fromCharCode(96);
    const example = tick.repeat(3) + '\n' + image.repeat(120) + tick.repeat(3) + '\n\n';
    expect(
      withinImageLimit(
        image.repeat(100) +
          example +
          tick +
          image.trim() +
          tick +
          '\n\n![remote](https://example.com/image.png)\n\n![bad](' +
          uri +
          'f)',
      ),
    ).toBe(true);
  });
});
