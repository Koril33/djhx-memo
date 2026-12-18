import { createMarkdownParser } from '../../desktop/src/lib/markdown-parser';

const PNG_SIGNATURE = '89504e470d0a1a0a';
const MAX_INPUT = 64 * 1024 * 1024;
const MAX_OUTPUT = 3 * 1024 * 1024;

export { privateImage } from '../../desktop/src/lib/private-image';
import { privateImage } from '../../desktop/src/lib/private-image';

// An image node requires a literal ![. Only parse near the limit, using the
// same GFM rules and destination validation as the browser preview.
export function withinImageLimit(source: string): boolean {
  let at = -1;
  for (let n = 0; n <= 100; n++) {
    at = source.indexOf('![', at + 1);
    if (at < 0) return true;
  }
  const parser = createMarkdownParser();
  let count = 0;
  try {
    parser.walkTokens(parser.lexer(source), (token) => {
      if (token.type === 'image' && privateImage(token.href)) count++;
    });
  } catch {
    return false;
  }
  return count <= 100;
}

function pngSize(bytes: DataView): [number, number] {
  if (bytes.byteLength < 33 || bytes.getUint32(8) !== 13 || bytes.getUint32(12) !== 0x49484452)
    throw Error('imageRead');
  for (let offset = 8, records = 0; offset + 12 <= bytes.byteLength && records++ < 65536;) {
    const length = bytes.getUint32(offset);
    const type = bytes.getUint32(offset + 4);
    if (length > bytes.byteLength - offset - 12) break;
    if (type === 0x6163544c || type === 0x6663544c || type === 0x66644154)
      throw Error('imageAnimated');
    if (type === 0x49454e44 && length === 0) return [bytes.getUint32(16), bytes.getUint32(20)];
    offset += 12 + length;
  }
  throw Error('imageRead');
}

export function imageDimensions(buffer: ArrayBuffer, mime: string): [number, number] {
  if (buffer.byteLength < 9) throw Error('imageRead');
  const bytes = new DataView(buffer);
  if (mime === 'image/png' && bytes.getBigUint64(0) === 0x89504e470d0a1a0an) return pngSize(bytes);
  if (mime === 'image/jpeg' && bytes.getUint16(0) === 0xffd8) return jpegSize(bytes);
  throw Error('imageRead');
}

function jpegSize(bytes: DataView): [number, number] {
  for (let offset = 2, records = 0; offset + 9 <= bytes.byteLength && records++ < 65536;) {
    if (bytes.getUint8(offset++) !== 0xff) break;
    while (offset < bytes.byteLength && bytes.getUint8(offset) === 0xff) offset++;
    if (offset + 8 > bytes.byteLength) break;
    const marker = bytes.getUint8(offset++);
    if (marker === 0xda || marker === 0xd9) break;
    const size = bytes.getUint16(offset);
    if (size < 2 || size > bytes.byteLength - offset) break;
    if ([0xc0, 0xc1, 0xc2].includes(marker) && size >= 8) {
      return [bytes.getUint16(offset + 5), bytes.getUint16(offset + 3)];
    }
    offset += size;
  }
  throw Error('imageRead');
}

async function normalizeCanvasImage(encoded: Blob): Promise<Blob> {
  const buffer = await encoded.arrayBuffer();
  const bytes = new DataView(buffer);
  const kept: BlobPart[] = [];
  if (encoded.type === 'image/png') {
    // Canvas already rendered into sRGB. Different browser encoders add
    // optional ICC, resolution and color chunks in different formats.
    kept.push(buffer.slice(0, 8));
    for (let offset = 8; offset + 12 <= bytes.byteLength;) {
      const size = bytes.getUint32(offset);
      const tag = bytes.getUint32(offset + 4);
      const end = offset + 12 + size;
      if (end > bytes.byteLength) break;
      if ([0x49484452, 0x504c5445, 0x74524e53, 0x49444154, 0x49454e44].includes(tag)) {
        kept.push(buffer.slice(offset, end));
      }
      if (tag === 0x49454e44 && size === 0) return new Blob(kept, { type: encoded.type });
      offset = end;
    }
  } else {
    // Preserve the encoder's JPEG tables, frame and scans. Canvas may add
    // application metadata before the first scan, which the wire format omits.
    if (bytes.getUint16(0) !== 0xffd8) throw Error('imageOutput');
    kept.push(buffer.slice(0, 2));
    for (let offset = 2; offset + 4 <= bytes.byteLength;) {
      if (bytes.getUint8(offset) !== 0xff) break;
      const marker = bytes.getUint8(offset + 1);
      if (marker === 0xda) {
        kept.push(buffer.slice(offset));
        return new Blob(kept, { type: encoded.type });
      }
      const size = bytes.getUint16(offset + 2);
      const end = offset + 2 + size;
      if (size < 2 || end > bytes.byteLength) break;
      if ((marker < 0xe0 || marker > 0xef) && marker !== 0xfe) kept.push(buffer.slice(offset, end));
      offset = end;
    }
  }
  throw Error('imageOutput');
}

/** Check source format and dimensions before browser decode and re-encode to discard metadata. */
export async function prepareBrowserImage(file: File, maxBytes = MAX_OUTPUT): Promise<File> {
  if (file.size < 9 || file.size > MAX_INPUT) throw Error('imageSize');
  const buffer = await file.arrayBuffer();
  const bytes = new DataView(buffer);
  const signature = Array.from(new Uint8Array(buffer, 0, 8), (value) =>
    value.toString(16).padStart(2, '0'),
  ).join('');
  const mime =
    signature === PNG_SIGNATURE ? 'image/png' : bytes.getUint16(0) === 0xffd8 ? 'image/jpeg' : null;
  if (!mime) throw Error('imageFormat');
  const [width, height] = imageDimensions(buffer, mime);
  if (!width || !height || width > 16384 || height > 16384 || width * height > 16_000_000)
    throw Error('imageSize');
  const bitmap = await createImageBitmap(new Blob([buffer], { type: mime }));
  const canvas = document.createElement('canvas');
  try {
    const context = canvas.getContext('2d');
    if (!context) throw Error('imageRead');
    const attempts =
      mime === 'image/png'
        ? [
            [2048, 0],
            [1600, 0],
            [1280, 0],
          ]
        : [
            [2048, 0.82],
            [2048, 0.72],
            [1600, 0.72],
            [1280, 0.62],
          ];
    for (const [edge, quality] of attempts) {
      const scale = Math.min(1, edge / Math.max(bitmap.width, bitmap.height));
      canvas.width = Math.max(1, Math.round(bitmap.width * scale));
      canvas.height = Math.max(1, Math.round(bitmap.height * scale));
      context.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
      const encoded = await new Promise<Blob | null>((resolve) =>
        canvas.toBlob(resolve, mime, quality),
      );
      if (encoded?.type === mime && encoded.size > 0) {
        const normalized = await normalizeCanvasImage(encoded);
        if (normalized.size <= Math.min(maxBytes, MAX_OUTPUT)) {
          return new File([normalized], mime === 'image/png' ? 'image.png' : 'image.jpg', {
            type: mime,
          });
        }
      }
    }
    throw Error('imageOutput');
  } finally {
    bitmap.close();
    canvas.width = 1;
    canvas.height = 1;
  }
}

export type ImageInput = File | File[] | (() => Promise<File>) | 'ATTACHMENT_BATCH_LIMIT' | null;

/** Single Web images keep their existing inline layout. Use separate Markdown
 * paragraphs for a batch, including separation from the surrounding text. */
export function imageBlock(refs: string[], before: string, after: string): string {
  if (refs.length === 1) return refs[0];
  const left = !before || before.endsWith('\n\n') ? '' : before.endsWith('\n') ? '\n' : '\n\n';
  const right = !after || after.startsWith('\n\n') ? '' : after.startsWith('\n') ? '\n' : '\n\n';
  return left + refs.join('\n\n') + right;
}
