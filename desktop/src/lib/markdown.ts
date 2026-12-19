import { icons } from './icons';
import { createTranslator, type Language } from './i18n';
import type { Tokens, Token } from 'marked';
import { createMarkdownParser, lineBreaks } from './markdown-parser';
import type { CodeHighlights } from './code-highlights';
import { normalizedNodes, prepareAttachmentSource, type ImageNode } from './attachment-preview';
import { taskMarker } from './preview-state';
import { privateImage, decodeDestination } from './private-image';

export function escapeHtml(value: string): string {
  return value.replace(
    /[&<>"']/g,
    (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]!,
  );
}

export function safeUrl(value: string): string | null {
  // No entity/whitespace protocol normalization: only explicit, absolute HTTP(S).
  if (
    !/^https?:\/\//i.test(value) ||
    [...value].some((c) => c.charCodeAt(0) <= 32 || c.charCodeAt(0) === 127)
  )
    return null;
  try {
    const url = new URL(value);
    return ['https:', 'http:'].includes(url.protocol) && !url.username && !url.password
      ? url.href
      : null;
  } catch {
    return null;
  }
}

// Only the statically bundled, reviewed check icon enters generated preview HTML.
// Markdown and user text never provide a tag, attribute name or SVG path.
function checkIcon(): string {
  const elements = icons.check
    .map(
      ([tag, attributes]) =>
        `<${tag} ${Object.entries(attributes)
          .map(([name, value]) => `${name}="${escapeHtml(value)}"`)
          .join(' ')} />`,
    )
    .join('');
  return `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">${elements}</svg>`;
}

type LocatedCheckbox = Tokens.Checkbox & { sourceLine?: number };

function ownCheckbox(item: Tokens.ListItem): LocatedCheckbox | undefined {
  const first = item.tokens[0];
  if (!item.task) return;
  const token = first?.type === 'paragraph' || first?.type === 'text' ? first.tokens?.[0] : first;
  if (token?.type === 'checkbox') return token as LocatedCheckbox;
}

/** Block token ranges and list-item ranges are sequential. Marked removes quote
 * prefixes and list indentation while retaining physical line breaks. The
 * synthetic task token and its optional paragraph wrapper own no extra lines.
 */
function locateTasks(tokens: Token[], lines: string[], start = 0): void {
  let line = start;
  for (const token of tokens) {
    if (token.type === 'list') {
      let itemLine = line;
      for (const item of (token as Tokens.List).items) {
        const checkbox = ownCheckbox(item);
        if (checkbox && taskMarker(lines[itemLine] ?? '')?.checked === checkbox.checked)
          checkbox.sourceLine = itemLine;
        locateTasks(item.tokens, lines, itemLine);
        itemLine += lineBreaks(item.raw);
      }
    } else if (token.type === 'blockquote') {
      locateTasks((token as Tokens.Blockquote).tokens, lines, line);
    }
    line += lineBreaks(token.raw);
  }
}

function taskContent(item: Tokens.ListItem): Token[] {
  const [first, ...rest] = item.tokens;
  return first.type === 'paragraph' || first.type === 'text'
    ? [{ ...first, tokens: first.tokens?.slice(1) }, ...rest]
    : rest;
}

/** The markup is produced by the safe renderer, without the volatile source range. */
export interface PreviewBlock {
  body: string;
  from: number;
  to: number;
  plain: boolean;
}

export function blockHtml(block: PreviewBlock): string {
  return block.body.replace(
    /^<([a-z][\w-]*)(?=[\s>])/,
    `$& data-source-from="${block.from}" data-source-to="${block.to}"`,
  );
}

/** Generated markup is the only HTML admitted to the preview. Raw Markdown HTML is escaped. */
export function renderMarkdown(...args: Parameters<typeof renderBlocks>): string {
  return renderBlocks(...args)
    .map(blockHtml)
    .join('');
}

/** Always lex the entire document so references and block boundaries remain global. */
export function renderBlocks(
  source: string,
  interactive = true,
  previewVersion = '',
  language: Language = 'zh-CN',
  highlights?: CodeHighlights,
  images: readonly ImageNode[] = [],
  resolveImage?: (destination: string, alt: string) => Omit<ImageNode, 'start' | 'end'> | null,
  localStatus?: 'preparing' | 'failed' | 'ready',
): PreviewBlock[] {
  const normalized = source.replace(/\r\n?/g, '\n');
  const layout = prepareAttachmentSource(
    normalized,
    source === normalized ? images : normalizedNodes(source, images),
  );
  source = layout.transformed;
  const t = createTranslator(language);
  const parser = createMarkdownParser();
  const codeBlocks = new Map(
    highlights?.blocks.map((block) => [
      `${block.language}\0${block.code.replace(/\n$/, '')}`,
      block.spans,
    ]),
  );
  parser.use({
    renderer: {
      code({ text, lang }: Tokens.Code) {
        const label = lang?.match(/\S+/)?.[0];
        if (!label) return false;
        const spans = codeBlocks.get(`${label.toLowerCase()}\0${text}`);
        if (!spans?.length) return false;
        let cursor = 0;
        let html = '';
        for (const { start, end, kind } of spans) {
          html += escapeHtml(text.slice(cursor, start));
          html += `<span class="code-token-${kind}">${escapeHtml(text.slice(start, end))}</span>`;
          cursor = end;
        }
        html += escapeHtml(text.slice(cursor).replace(/\n$/, ''));
        return `<pre><code class="language-${escapeHtml(label)}">${html}\n</code></pre>\n`;
      },
      html({ text }: Tokens.HTML | Tokens.Tag) {
        return `<span class="raw-html">${escapeHtml(text)}</span>`;
      },
      image({ href, text }: Tokens.Image) {
        const node = layout.markers.get(href) ?? resolveImage?.(href, text);
        if (!node) {
          // URI recognition is for placeholder text and bounded geometry only.
          // A desktop image URL still requires an exact, core-verified node.
          const alt = escapeHtml(text);
          const hint = privateImage(href);
          if (hint && localStatus === 'preparing') {
            const w = Math.min(2048, hint.width ?? 0);
            const h = Math.min(2048, hint.height ?? 0);
            const box =
              w && h
                ? ` style="display:inline-grid;place-items:center;width:min(100%,${w}px);max-height:34rem;aspect-ratio:${w}/${h};overflow:hidden"`
                : '';
            return `<span class="blocked-image" data-attachment-alt="${alt}"${box}>${t('attachmentPreparing')}</span>`;
          }
          const reason = hint
            ? t('attachmentUnavailable')
            : /^djhx:/i.test(decodeDestination(href))
              ? t('attachmentInvalid')
              : null;
          const label = reason
            ? reason + (alt ? `: ${alt}` : '')
            : `${t('imageLabel')}: ${alt || t('imageBlocked')}`;
          const retry =
            hint && (localStatus === 'failed' || localStatus === 'ready')
              ? `<button class="attachment-retry" type="button" data-attachment-retry>${t('previewRetry')}</button>`
              : '';
          return `<span class="blocked-image" data-attachment-alt="${alt}">[${label}]${retry}</span>`;
        }
        const alt = escapeHtml(node.alt);
        const unavailable = escapeHtml(t('attachmentUnavailable'));
        if (!node.url && !node.slot) {
          const retry =
            localStatus === 'ready'
              ? `<button class="attachment-retry" type="button" data-attachment-retry>${t('previewRetry')}</button>`
              : '';
          return `<span class="blocked-image" data-attachment-missing data-attachment-alt="${alt}">[${unavailable}${alt ? `: ${alt}` : ''}]${retry}</span>`;
        }
        const width = Math.max(1, Math.min(2048, Math.floor(node.width ?? 1)));
        const height = Math.max(1, Math.min(2048, Math.floor(node.height ?? 1)));
        const intrinsic = node.width && node.height ? '' : ' data-unknown-size';
        const binding = node.slot
          ? `data-attachment-slot="${escapeHtml(node.slot)}"`
          : `data-attachment-url="${escapeHtml(node.url!)}"`;
        return `<span class="attachment-image"${intrinsic} ${binding} data-attachment-alt="${alt}" data-attachment-view="${escapeHtml(t('viewImage'))}" style="--image-width:${width}px;--image-ratio:${width}/${height}"><button type="button" class="attachment-load" aria-label="${escapeHtml(t('attachmentLoad'))}${alt ? `: ${alt}` : ''}"><span class="attachment-wait">${escapeHtml(t('attachmentLoad'))}</span><span class="attachment-error">${unavailable}</span></button></span>`;
      },
      link({ href, tokens }: Tokens.Link) {
        const url = safeUrl(href);
        if (!url) return `<span class="blocked-link">${this.parser.parseInline(tokens)}</span>`;
        const target = escapeHtml(url);
        const anchor = (label: string) =>
          `<a href="${target}" rel="noreferrer noopener">${label}</a>`;
        const label = this.parser.parseInline(tokens);
        const includesAction = (part: string) =>
          part.includes('<span class="attachment-image"') ||
          part.includes(' data-attachment-retry>');
        if (!includesAction(label)) return anchor(label);
        // Keep the image's load and viewer actions out of the surrounding
        // anchor, while retaining the original link for surrounding text.
        return tokens
          .map((token) => {
            const part = this.parser.parseInline([token]);
            return includesAction(part)
              ? `<span data-attachment-link="${target}">${part}</span>`
              : anchor(part);
          })
          .join('');
      },
      listitem(item: Tokens.ListItem) {
        const checkbox = ownCheckbox(item);
        if (!checkbox) return false;
        return `<li class="task-list-item">${this.checkbox(checkbox)}<div class="task-content">${this.parser.parse(taskContent(item))}</div></li>\n`;
      },
      checkbox(token: LocatedCheckbox) {
        if (token.sourceLine === undefined || !interactive)
          return `<span class="task-static ${token.checked ? 'checked' : ''}" role="checkbox" aria-readonly="true" aria-checked="${token.checked}" aria-label="${token.checked ? t('taskUncheck') : t('taskCheck')}">${token.checked ? checkIcon() : ''}</span> `;
        return `<button type="button" class="task-check ${token.checked ? 'checked' : ''}" data-task-line="${layout.originalLine(token.sourceLine)}" data-preview-version="${escapeHtml(previewVersion)}" role="checkbox" aria-checked="${token.checked}" title="${token.checked ? t('taskUncheck') : t('taskCheck')}" aria-label="${token.checked ? t('taskUncheck') : t('taskCheck')}">${token.checked ? checkIcon() : ''}</button> `;
      },
    },
  });
  const tokens = parser.lexer(source);
  locateTasks(tokens, source.split('\n'));
  // Lex once, then render complete top-level blocks in order. Nested lists and
  // quotes remain one source block, with local interpolation for their height.
  // Offsets come from token.raw, never from searching repeated paragraph text.
  let position = 0;
  const blocks: PreviewBlock[] = [];
  for (const token of tokens) {
    const from = position;
    position += token.raw.length;
    const body = parser.parser([token]);
    if (!body) continue;
    blocks.push({
      body,
      from: layout.originalOffset(from),
      to: layout.originalOffset(position),
      plain:
        token.type === 'paragraph' &&
        (token as Tokens.Paragraph).tokens.every(
          (item) => item.type === 'text' && !item.tokens?.length,
        ),
    });
  }
  return blocks;
}
