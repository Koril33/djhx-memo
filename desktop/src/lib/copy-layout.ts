import { CopyPdf } from './copy-pdf';
import { zipBlobs } from './copy-archive';
import type { CopyOptions } from './note-copy';

export interface ReadingRun {
  text: string;
  bold?: boolean;
  italic?: boolean;
  code?: boolean;
}

export interface ReadingRow {
  text: string;
  runs?: ReadingRun[];
  heading?: boolean;
  code?: boolean;
  hash?: string;
}
const encode = (canvas: HTMLCanvasElement, mime: string) =>
  new Promise<Blob>((resolve, reject) =>
    canvas.toBlob((out) => (out ? resolve(out) : reject(Error('encode'))), mime, 0.94),
  );
const tick = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

export async function renderReading(
  rows: ReadingRow[],
  images: Map<string, Blob>,
  kind: 'png' | 'pdf',
  options: CopyOptions,
  signal: AbortSignal,
) {
  const pdf = kind === 'pdf' ? new CopyPdf() : null;
  const pages = new Map<string, Blob>();
  const paper = pdf ? 842 : 1950;
  const width = 523,
    margin = 36,
    bottom = paper - margin;
  const canvas = document.createElement('canvas');
  const ctx = canvas.getContext('2d')!;
  const dark = !pdf && options.dark;
  const background = dark ? '#1f2421' : '#ffffff';
  let y = margin,
    total = 0,
    turn = performance.now();
  function begin() {
    if (!pdf) {
      canvas.width = 1190;
      canvas.height = paper * 2;
      ctx.scale(2, 2);
      ctx.fillStyle = background;
      ctx.fillRect(0, 0, 595, paper);
      ctx.fillStyle = dark ? '#eff2ec' : '#1e2a25';
    }
    y = margin;
  }
  async function end(last = false) {
    signal.throwIfAborted();
    if (pdf) pdf.endPage();
    else {
      if (pages.size >= 24) throw Error('pages');
      let page = canvas;
      if (last && y < bottom) {
        page = document.createElement('canvas');
        page.width = canvas.width;
        page.height = Math.ceil((y + margin) * 2);
        page.getContext('2d')!.drawImage(canvas, 0, 0);
      }
      const out = await encode(page, 'image/png');
      total += out.size;
      if (total > 128 * 1024 * 1024) throw Error('limit');
      pages.set('note-' + String(pages.size + 1).padStart(3, '0') + '.png', out);
    }
    if (!last) begin();
  }
  begin();
  if (kind === 'png') {
    const footer = [
      options.brand ? 'DJHX MEMO' : '',
      options.dated ? new Date().toLocaleDateString() : '',
    ].filter(Boolean);
    if (footer.length) rows.push({ text: footer.join(' · ') });
  }
  for (const row of rows) {
    signal.throwIfAborted();
    if (row.hash) {
      const blob = images.get(row.hash);
      if (!blob) throw Error('missing');
      const img = await createImageBitmap(blob);
      try {
        const scale = Math.min(1, width / img.width);
        let from = 0;
        while (from < img.height) {
          const left = img.height - from;
          if (bottom - y < 32 || (left * scale > bottom - y && left * scale <= bottom - margin))
            await end();
          const count = Math.max(1, Math.min(left, Math.floor((bottom - y) / scale)));
          const h = count * scale,
            w = img.width * scale;
          if (pdf) {
            const sample = document.createElement('canvas');
            sample.width = Math.ceil(w * 2);
            sample.height = Math.ceil(h * 2);
            const paint = sample.getContext('2d')!;
            paint.fillStyle = '#fff';
            paint.fillRect(0, 0, sample.width, sample.height);
            paint.drawImage(img, 0, from, img.width, count, 0, 0, sample.width, sample.height);
            pdf.image(await encode(sample, 'image/jpeg'), sample.width, sample.height, y, w, h);
            sample.width = 0;
          } else ctx.drawImage(img, 0, from, img.width, count, margin, y, w, h);
          from += count;
          y += h;
        }
      } finally {
        img.close();
      }
      y += 10;
      continue;
    }
    const size = row.heading ? 20 : row.code ? 12 : 14;
    const step = size + 7;
    const line: { text: string; font: string; x: number }[] = [];
    let length = 0;
    const draw = async () => {
      if (y + step + (row.heading ? 26 : 0) > bottom) await end();
      if (pdf) pdf.line(line, y + size, size);
      else {
        for (const run of line) {
          ctx.font = run.font;
          ctx.fillText(run.text, margin + run.x, y + size, width - run.x);
        }
      }
      y += step;
      line.length = 0;
      length = 0;
      if (performance.now() - turn > 24) {
        await tick();
        signal.throwIfAborted();
        turn = performance.now();
      }
    };
    for (const run of row.runs ?? [{ text: row.text }]) {
      const font =
        (run.italic ? 'italic ' : '') +
        (run.bold ? '700 ' : row.heading ? '600 ' : '') +
        size +
        'px ' +
        (row.code || run.code ? 'monospace' : 'sans-serif');
      ctx.font = font;
      for (const char of run.text.replaceAll('\t', '    ')) {
        if (char === '\n') {
          await draw();
          ctx.font = font;
          continue;
        }
        const w = ctx.measureText(char).width;
        if (length + w > width - 2 && line.length) {
          await draw();
          ctx.font = font;
        }
        const last = line.at(-1);
        if (last?.font === font) last.text += char;
        else line.push({ text: char, font, x: length });
        length += w;
      }
    }
    await draw();
    y += 8;
  }
  await end(true);
  canvas.width = 0;
  if (pdf) return { blob: pdf.finish(), extension: 'pdf', count: 1 };
  if (pages.size === 1) return { blob: Array.from(pages.values())[0], extension: 'png', count: 1 };
  return { blob: await zipBlobs(pages, signal), extension: 'zip', count: pages.size };
}
