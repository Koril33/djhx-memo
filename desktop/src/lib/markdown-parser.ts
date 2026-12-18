import { Marked, Tokenizer } from 'marked';

// WebKitGTK can spend time proportional to the remaining document on a failed
// anchored match. These checks only reject impossible starts in Marked 18 GFM.
// A possible match always gets the entire suffix, including nested blocks.
class BlockTokenizer extends Tokenizer {
  override hr(source: string) {
    // A rule can contain just one kind of marker, spaces and tabs. A short
    // prefix also rules out ordinary list items without scanning a long line.
    const prefix = source.slice(0, 48);
    const marker = /^ {0,3}([-*_])/.exec(prefix)?.[1];
    if (!marker) return;
    for (const ch of prefix) {
      if (ch === '\n') break;
      if (ch !== marker && ch !== ' ' && ch !== '\t') return;
    }
    return super.hr(source);
  }

  override blockquote(source: string) {
    if (/^ {0,3}>/.test(source.slice(0, 4))) return super.blockquote(source);
  }

  override html(source: string) {
    if (/^ {0,3}</.test(source.slice(0, 4))) return super.html(source);
  }

  override table(source: string) {
    const next = source.indexOf('\n') + 1;
    if (next && /^ {0,3}[-|:]/.test(source.slice(next, next + 4))) return super.table(source);
  }

  override lheading(source: string) {
    // Setext can underline a multi-line paragraph. Only stop at a definite
    // interruption. If the prefix ends mid-line, let Marked decide.
    const prefix = source.slice(0, 4096);
    for (let lf = prefix.indexOf('\n'); lf >= 0; lf = prefix.indexOf('\n', lf + 1)) {
      let pos = lf + 1;
      while (pos < lf + 4 && prefix[pos] === ' ') pos++;
      const ch = prefix[pos];
      if (ch === '=' || ch === '-') return super.lheading(source);
      if (ch === '\n' || ch === '>') return;
      if (ch === '#' && /^#{1,6}\s/.test(prefix.slice(pos, pos + 7))) return;
    }
    if (prefix.length < source.length) return super.lheading(source);
  }
}

/** Create a fresh GFM parser for one document. Callers supply their own safe
 * rendering policy. setOptions preserves the tokenizer's prototype methods,
 * whereas a constructor extension only installs enumerable overrides. */
export function createMarkdownParser(): Marked {
  return new Marked({ gfm: true, breaks: false, async: false }).setOptions({
    tokenizer: new BlockTokenizer(),
  });
}

/** Count line boundaries in one normalized token, without splitting a document prefix. */
export function lineBreaks(raw: string): number {
  let count = 0;
  for (let i = raw.indexOf('\n'); i >= 0; i = raw.indexOf('\n', i + 1)) count++;
  return count;
}
