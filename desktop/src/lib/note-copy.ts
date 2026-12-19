import { createMarkdownParser } from './markdown-parser';
import { privateImage } from './private-image';
import { zipBlobs } from './copy-archive';
import { renderReading, type ReadingRow, type ReadingRun } from './copy-layout';

export type CopyFormat = 'txt' | 'md' | 'png' | 'zip' | 'pdf';
export interface CopyContext {
  noteId?: string;
  archive?: Blob;
  getImage: (hash: string) => Promise<Blob>;
  save: (blob: Blob, extension: string) => Promise<boolean>;
  dispose: () => Promise<unknown>;
}
export type PrepareCopy = (format: CopyFormat, signal: AbortSignal) => Promise<CopyContext>;
export interface CopyOptions {
  dark: boolean;
  brand: boolean;
  dated: boolean;
  image: string;
}

function parse(source: string, imageLabel: string) {
  const rows: ReadingRow[] = [];
  const refs = new Map<string, string>();
  const md = createMarkdownParser();
  let runs: ReadingRun[] = [];
  let heading = false;
  type Style = Omit<ReadingRun, 'text'>;
  const append = (text: string, style: Style = {}) => {
    if (!text) return;
    const last = runs.at(-1);
    if (
      last &&
      last.bold === style.bold &&
      last.italic === style.italic &&
      last.code === style.code
    )
      last.text += text;
    else runs.push({ text, ...style });
  };
  const flush = () => {
    if (runs.length) rows.push({ text: runs.map((r) => r.text).join(''), heading, runs });
    runs = [];
  };
  const plain = (text: string) =>
    text.replace(
      /&amp;|&lt;|&gt;|&quot;|&#39;/g,
      (entity) =>
        ({ '&amp;': '&', '&lt;': '<', '&gt;': '>', '&quot;': '"', '&#39;': "'" })[entity] ?? entity,
    );
  function walk(tokens: ReturnType<typeof md.lexer>[number][], depth = 0, style: Style = {}) {
    if (depth > 128) throw Error('depth');
    for (const token of tokens) {
      switch (token.type) {
        case 'space':
          break;
        case 'br':
          append('\n', style);
          break;
        case 'hr':
          rows.push({ text: '────────' });
          break;
        case 'heading':
        case 'paragraph':
        case 'blockquote':
          flush();
          heading = token.type === 'heading';
          walk(token.tokens ?? [], depth + 1, style);
          flush();
          heading = false;
          break;
        case 'list': {
          let index = Number(token.start) || 1;
          for (const item of token.items) {
            flush();
            append(
              item.task
                ? item.checked
                  ? '☑ '
                  : '☐ '
                : token.ordered
                  ? String(index++) + '. '
                  : '• ',
              style,
            );
            walk(item.tokens, depth + 1, style);
            flush();
          }
          break;
        }
        case 'table':
          flush();
          for (const cells of [token.header, ...token.rows]) {
            for (const cell of cells) {
              if (runs.length) append('   |   ');
              walk(
                cell.tokens,
                depth + 1,
                cells === token.header ? { ...style, bold: true } : style,
              );
            }
            flush();
          }
          break;
        case 'image': {
          const hash = privateImage(token.href)?.digest;
          const label = token.text || imageLabel;
          if (!hash) {
            append(label, style);
            break;
          }
          refs.set(token.href, hash);
          flush();
          rows.push({ text: label, hash });
          break;
        }
        case 'code':
          flush();
          rows.push({ text: token.text, code: true });
          break;
        case 'codespan':
          append(token.text, { ...style, code: true });
          break;
        case 'strong':
        case 'em':
          walk(token.tokens ?? [], depth + 1, {
            ...style,
            [token.type === 'em' ? 'italic' : 'bold']: true,
          });
          break;
        case 'html':
          append(token.text, style);
          break;
        default:
          if ('tokens' in token && token.tokens) walk(token.tokens, depth + 1, style);
          else if ('text' in token && typeof token.text === 'string')
            append(plain(token.text), style);
      }
    }
  }
  walk(md.lexer(source));
  flush();
  return { rows, refs };
}
/** Approximate the PNG layout from text and size hints without opening any
 * attachment. Unknown dimensions or costly inputs use the generic ZIP notice.
 * Encoding and memory limits always use actual decoded dimensions. */
export function estimatedPages(source: string, footer: boolean): number | undefined {
  if (source.length > 65536) return;
  try {
    const { rows, refs } = parse(source, '');
    const dimensions = new Map(Array.from(refs, ([url, hash]) => [hash, privateImage(url)]));
    const available = 1950 - 72;
    let pages = 1;
    let height = 0;
    if (footer) rows.push({ text: 'footer' });
    for (const row of rows) {
      if (row.hash) {
        const image = dimensions.get(row.hash);
        if (!image?.width || !image.height || image.width > 2048 || image.height > 2048) return;
        const size = image.height * Math.min(1, 523 / image.width);
        if (height > 0 && size <= available && height + size > available) {
          height = 0;
          pages++;
        }
        height += size + 10;
      } else {
        const lineWidth = row.heading ? 52 : 74;
        const lines = row.text
          .split('\n')
          .reduce(
            (n, line) =>
              n + Math.max(1, Math.ceil(line.replace(/[\u0080-\uffff]/g, 'xx').length / lineWidth)),
            0,
          );
        height += lines * (row.heading ? 27 : row.code ? 19 : 21) + 8;
      }
      while (height > available) {
        height -= available;
        pages++;
      }
    }
    return pages;
  } catch {
    return;
  }
}

export function textFromNote(source: string, label: string) {
  return parse(source, label)
    .rows.map((row) => row.text)
    .join('\n');
}

/** Freeze Markdown and use private image readers only. No URL in the input is fetched directly. */
export async function makeCopy(
  source: string,
  kind: CopyFormat,
  options: CopyOptions,
  ctx: CopyContext,
  signal: AbortSignal,
) {
  const one = (blob: Blob, extension: string) => ({ blob, extension, count: 1 });
  if (kind === 'md') return one(new Blob([source], { type: 'text/markdown' }), 'md');
  if (kind === 'txt')
    return one(new Blob([textFromNote(source, options.image)], { type: 'text/plain' }), 'txt');
  if (kind === 'zip' && ctx.archive) return one(ctx.archive, 'zip');
  const { rows, refs } = parse(source, options.image);
  const images = new Map<string, Blob>();
  let size = 0;
  for (const hash of new Set(refs.values())) {
    signal.throwIfAborted();
    const file = await ctx.getImage(hash);
    size += file.size;
    if (size > 128 * 1024 * 1024) throw Error('limit');
    images.set(hash, file);
  }
  if (kind === 'zip') {
    const files = new Map<string, Blob>();
    const attachments = [];
    for (const [hash, blob] of images) {
      const file = 'attachments/' + hash + (blob.type === 'image/png' ? '.png' : '.jpg');
      files.set(file, blob);
      attachments.push({
        file,
        digest: 'sha256:' + hash,
        mime: blob.type,
        size: blob.size,
        note_files: ['note.md'],
      });
    }
    const content = rewriteImages(source, files);
    const manifest = {
      format_version: 2,
      source_kind: 'account',
      exported_at: new Date().toISOString(),
      notes: [
        {
          id: ctx.noteId || crypto.randomUUID(),
          file: 'note.md',
          title: rows[0]?.text.slice(0, 80) ?? '',
          deleted: false,
          conflict: null,
        },
      ],
      attachments,
      missing_attachments: [],
      omitted_attachments: [],
    };
    files.set('note.md', new Blob([content]));
    files.set('manifest.json', new Blob([JSON.stringify(manifest, null, 2)]));
    return one(await zipBlobs(files, signal), 'zip');
  }
  return renderReading(rows, images, kind, options, signal);
}

function rewriteImages(source: string, files: Map<string, Blob>) {
  const md = createMarkdownParser();
  const lines = md.lexer(source);
  const replacements: { at: number; length: number; value: string }[] = [];
  let position = 0;
  md.walkTokens(lines, (token) => {
    // The next raw image string may also occur in a comment or after an
    // escaped exclamation mark. Consume literal regions before locating it.
    if (
      token.type !== 'image' &&
      token.type !== 'code' &&
      token.type !== 'codespan' &&
      token.type !== 'escape' &&
      token.type !== 'html'
    )
      return;
    const start = source.indexOf(token.raw, position);
    if (start < 0) throw Error('ambiguous');
    position = start + token.raw.length;
    if (token.type !== 'image') return;
    const hash = privateImage(token.href)?.digest;
    if (!hash) return;
    const name = 'attachments/' + hash;
    const file = files.has(name + '.png') ? name + '.png' : name + '.jpg';
    if (!files.has(file)) throw Error('missing');
    replacements.push({
      at: start,
      length: token.raw.length,
      value: '![' + token.text.replace(/[[\]\\]/g, '\\$&') + '](' + file + ')',
    });
  });
  for (const entry of replacements.reverse())
    source = source.slice(0, entry.at) + entry.value + source.slice(entry.at + entry.length);
  return source;
}
