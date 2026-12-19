import { Marked, Tokenizer } from 'marked';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createMarkdownParser } from './markdown-parser';
import { locateHeadings } from './headings';
import { renderMarkdown } from './markdown';

afterEach(() => vi.restoreAllMocks());

describe('shared GFM block tokenizer', () => {
  it('still skips impossible rules after renderer installation and delegates actual candidates', () => {
    const rules = ['hr', 'blockquote', 'html', 'table', 'lheading'] as const;
    const calls = rules.map((name) => vi.spyOn(Tokenizer.prototype, name));
    const parser = createMarkdownParser();
    parser.use({ renderer: { html: () => '[html]' } });
    const ordinary = '中文 🐉\nsecond line\n\nsame\n# Title\n\n'.repeat(32);
    expect(parser.lexer(ordinary).filter((t) => t.type === 'heading')).toHaveLength(32);
    for (const call of calls) expect(call).not.toHaveBeenCalled();

    const parts = ['* * *', '> quote', '<div>test</div>', 'a | b\n:- | -:\n1 | 2', 'A\nB\n==='];
    for (const part of parts) parser.lexer(part);
    for (const call of calls) expect(call).toHaveBeenCalled();
    expect(parser.parse(parts[2])).toContain('[html]');
    expect(createMarkdownParser().defaults.tokenizer).not.toBe(parser.defaults.tokenizer);
  });

  it('matches unmodified Marked tokens and link definitions across ambiguous boundaries', () => {
    const cases = [
      '   _\t_ _\n\n- item\n  > quote\n\n   ---\n',
      '   *' + ' '.repeat(80) + '*\t*\n\n*' + ' '.repeat(80) + 'not a rule',
      '   > **quote**\n> ## nested\n>\n> a\n> ==\n\n# top',
      '   <!-- comment\n# hidden\n-->\n\n   <div>\n## hidden\n</div>\n\n# top',
      'a | b\n   |:--|--:|\nx | y\n\nX\n   :--:\ny\n\nz\n   --\t',
      'a \\| b | c\n-- | :--:\n**x** | `y`\n\n   # escaped \\#',
      '    a\n    ---\n\n~~~ md\n# code\n~~~\n\n   ```\n# still code\n   ```',
      'a\n  b\n   ===\t\n\n中文\n#not-a-heading\n---\n\nx\n####### x\n==',
      'a\n\t\n---\n\nx\n  > quote\n---\n\nx\n###### h\n---',
      'a\r\nb\r\n   -\r\n\r\n## [link][id]\r\r[id]: https://example.test',
      '- [x] a\n  1. nested\n\n   > quote\n\n# ![alt][img]\n\n[img]: djhx:attachment/x',
      'a\nb\n' + '多行\n'.repeat(1500) + '   ===\n\n# end',
    ];
    for (const n of [4091, 4092, 4093, 4094, 4095, 4096, 4097]) {
      cases.push('a'.repeat(n) + '\n   ===\n\n# end');
      cases.push('b'.repeat(n) + '\n#not-an-atx\n---');
    }
    for (const source of cases) {
      const expected = new Marked({ gfm: true, breaks: false, async: false }).lexer(source);
      const actual = createMarkdownParser().lexer(source);
      expect(actual.links).toEqual(expected.links);
      expect(actual).toEqual(expected);
    }
  });

  it('keeps top-level coordinates and forward reference resolution for dense mixed text', () => {
    const paragraph = 'Mixed text 1234 abcdefg 中文段落 🐉 '.repeat(12);
    const sections = Array.from(
      { length: 880 },
      (_, i) => '## [Part ' + i + '][id]\r\n\r\n' + paragraph + '\r' + paragraph + '\r\n\r\n',
    );
    const source = sections.join('') + 'Last\r\nline\r\n===\r\n\r\n[id]: https://example.test';
    const normalized = source.replace(/\r\n?/g, '\n');
    const headings = locateHeadings(source);
    expect(headings).toHaveLength(881);
    const html = renderMarkdown(source);
    const offsets = [...html.matchAll(/<h[12] data-source-from="(\d+)"/g)].map((m) => Number(m[1]));
    expect(offsets).toEqual(headings.map((heading) => heading.offset));
    for (const index of [0, 1, 439, 879, 880]) {
      const last = index === 880;
      expect(headings[index]).toEqual({
        level: last ? 1 : 2,
        label: last ? 'Last\nline' : 'Part ' + index,
        offset: normalized.indexOf(last ? 'Last\nline' : '## [Part ' + index + ']'),
        line: index * 5,
      });
    }
  });
});
