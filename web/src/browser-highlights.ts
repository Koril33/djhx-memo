import hljs from 'highlight.js/lib/common';
import type { Tokens } from 'marked';
import { createMarkdownParser } from '../../desktop/src/lib/markdown-parser';
import { isLargeNote } from '../../desktop/src/lib/note-size';
import type { CodeHighlights, CodeSpan } from '../../desktop/src/lib/code-highlights';

const kinds: Record<string, CodeSpan['kind']> = {
  keyword: 'keyword',
  built_in: 'keyword',
  literal: 'keyword',
  type: 'keyword',
  string: 'string',
  regexp: 'string',
  comment: 'comment',
  quote: 'comment',
  number: 'number',
  variable: 'name',
  title: 'name',
  attr: 'name',
  property: 'name',
};


function spansFor(code: string, language: string): CodeSpan[] {
  if (!hljs.getLanguage(language) || code.length > 16_384) return [];
  const template = document.createElement('template');
  template.innerHTML = hljs.highlight(code, { language, ignoreIllegals: true }).value;
  const spans: CodeSpan[] = [];
  let position = 0;
  function visit(node: Node, parent?: CodeSpan['kind']) {
    if (node instanceof Text) {
      const end = position + node.length;
      if (parent && end > position) spans.push({ start: position, end, kind: parent });
      position = end;
      return;
    }
    const token =
      node instanceof HTMLElement
        ? Array.from(node.classList, (name) => kinds[name.replace(/^hljs-/, '')]).find(Boolean)
        : undefined;
    for (const child of node.childNodes) visit(child, token ?? parent);
  }
  visit(template.content);
  return position === code.length ? spans : [];
}

export function highlightFences(source: string): CodeHighlights | undefined {
  if (isLargeNote(source)) return undefined;
  const tokens = createMarkdownParser().lexer(source);
  const blocks: CodeHighlights['blocks'] = [];
  const sourceSpans: CodeSpan[] = [];
  let cursor = 0;
  for (const token of tokens) {
    if (token.type === 'code' && blocks.length < 32) {
      const code = token as Tokens.Code;
      const language = code.lang?.match(/^\S+/)?.[0].toLowerCase();
      if (language) {
        const spans = spansFor(code.text, language);
        const firstLine = code.raw.indexOf('\n') + 1;
        if (spans.length) blocks.push({ language, code: code.text, spans });
        if (firstLine > 0 && code.raw.startsWith(code.text, firstLine)) {
          for (const span of spans) {
            sourceSpans.push({
              start: span.start + cursor + firstLine,
              end: span.end + cursor + firstLine,
              kind: span.kind,
            });
          }
        }
      }
    }
    cursor += token.raw.length;
  }
  return { blocks, source_spans: sourceSpans };
}
