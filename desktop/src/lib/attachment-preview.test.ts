import { describe, expect, it } from 'vitest';
import { prepareAttachmentSource, type ImageNode } from './attachment-preview';
import { renderMarkdown } from './markdown';

const url = 'djhx-image://localhost/11111111-1111-4111-8111-111111111111';

function node(source: string, value: string, alt = '测试'): ImageNode {
  const start = source.indexOf(value);
  return { start, end: start + value.length, alt, url, width: 3, height: 2 };
}

describe('native image occurrence projection', () => {
  it('uses the exact UTF-16 occurrence without accepting a lookalike or raw HTML image', () => {
    const reference = '![known][img]';
    // A user may type a URI equal to one of the native resources; this never
    // grants authority. The catalog only covers the exact core-derived node.
    const source = `🙂 ${reference} ![fake](${url})\n\n<img src="${url}">\n\n[img]: djhx&#58;attachment/sha256/${'a'.repeat(64)}`;
    const image = node(source, reference, '<evil> "x" &');
    const html = renderMarkdown(source, true, 'v1', 'en', undefined, [image]);
    expect(html.match(/data-attachment-url=/g)).toHaveLength(1);
    expect(html).toContain('data-attachment-alt="&lt;evil&gt; &quot;x&quot; &amp;"');
    expect(html).not.toContain('<img');
    expect(html).toContain('[Image: fake]');
  });

  it('remaps blocks and task lines after a multiline attachment', () => {
    const image = `![multi\nline](djhx:attachment/sha256/${'b'.repeat(64)})`;
    const source = `${image}\n\n- [x] completed\n`;
    const catalog = [node(source, image)];
    const layout = prepareAttachmentSource(source, catalog);
    expect(layout.originalLine(2)).toBe(3);
    expect(layout.originalOffset(layout.transformed.indexOf('- [x]'))).toBe(
      source.indexOf('- [x]'),
    );
    const html = renderMarkdown(source, true, 'v2', 'en', undefined, catalog);
    expect(html).toContain(`data-source-from="${source.indexOf('- [x]')}"`);
    expect(html).toContain('data-task-line="3"');
  });

  it('separates linked image actions from text anchors and retains missing occurrences only for verified nodes', () => {
    const source = '[See ![x](one)](https://example.org) ![y](two) ![z](https://example.org/pixel)';
    const html = renderMarkdown(source, true, 'v3', 'en', undefined, [
      node(source, '![x](one)', 'x'),
      { ...node(source, '![y](two)', 'y'), url: null },
    ]);
    expect(html).toContain('>See </a>');
    expect(html).toContain('data-attachment-link="https://example.org/"');
    expect(html).toContain('data-attachment-missing data-attachment-alt="y"');
    expect(html.match(/data-attachment-(?:url|missing)/g)).toHaveLength(2);
    const rejected = source.replace('https://example.org)', 'javascript:ignored)');
    expect(
      renderMarkdown(rejected, true, 'v4', 'en', undefined, [node(rejected, '![x](one)')]),
    ).not.toContain('data-attachment-link');
  });

  it('rejects external, file and data locations even if sent with otherwise valid ranges', () => {
    const source = '![x](some-target)';
    for (const target of [
      'http://example.org/x',
      'file:///x',
      'data:image/png;base64,abcd',
      `${url}?unsafe`,
    ]) {
      const html = renderMarkdown(source, true, '', 'en', undefined, [
        { ...node(source, source), url: target },
      ]);
      expect(html).toContain('Image unavailable');
      expect(html).not.toContain('data-attachment-url');
    }
  });
});
