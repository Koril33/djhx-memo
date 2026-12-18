// Type 3 subsets contain only glyph masks painted locally. Text operators
// and UTF-16 ToUnicode maps preserve search and copy without a font download.
const hex = (n: number, len = 2) => n.toString(16).padStart(len, '0');
const utf16 = (value: string) =>
  value
    .split('')
    .map((c) => hex(c.charCodeAt(0), 4))
    .join('');
const ref = (n: number) => String(n) + ' 0 R';
const round = (n: number) => Math.round(n * 100) / 100;
const maskSize = 80;
const em = 56;
type Subset = { id: number; chars: Map<string, { index: number; width: number; stream: number }> };

export class CopyPdf {
  private objects: Blob[] = [new Blob(), new Blob()];
  private pages: number[] = [];
  private commands: string[] = [];
  private resources: string[] = [];
  private families = new Map<string, Subset[]>();
  private images = 0;
  private readonly glyph = document.createElement('canvas');
  constructor() {
    this.glyph.width = maskSize;
    this.glyph.height = maskSize;
  }
  private add(content: BlobPart) {
    this.objects.push(new Blob([content]));
    return this.objects.length;
  }
  private stream(data: Blob, attrs = '') {
    return this.add(
      new Blob(['<< /Length ' + data.size + ' ' + attrs + ' >>\nstream\n', data, '\nendstream']),
    );
  }
  private lookup(family: string, character: string) {
    let sets = this.families.get(family);
    if (!sets) {
      sets = [];
      this.families.set(family, sets);
    }
    for (const set of sets) {
      const item = set.chars.get(character);
      if (item) return { set, item };
    }
    let set = sets.at(-1);
    if (!set || set.chars.size === 240) {
      if (sets.length >= 50) throw Error('glyph limit');
      set = { id: this.add(''), chars: new Map() };
      sets.push(set);
    }
    const ctx = this.glyph.getContext('2d', { willReadFrequently: true })!;
    ctx.clearRect(0, 0, maskSize, maskSize);
    ctx.font = family;
    ctx.fillText(character, 6, 59);
    const pixels = ctx.getImageData(0, 0, maskSize, maskSize).data;
    const bytes = new Uint8Array((maskSize * maskSize) / 8);
    for (let i = 0; i < pixels.length / 4; i++)
      if (pixels[4 * i + 3] >= 90) bytes[i >> 3] |= 128 >> (i & 7);
    const width = round(ctx.measureText(character).width);
    const mask = Array.from(bytes, (n) => hex(n)).join('');
    const data = new Blob([
      width + ' 0 d0\nq 80 0 0 80 -6 -21 cm\nBI /W 80 /H 80 /IM true /BPC 1 /D [1 0] /F /AHx ID\n',
      mask,
      '>\nEI\nQ',
    ]);
    const item = { width, index: set.chars.size + 1, stream: this.stream(data) };
    set.chars.set(character, item);
    return { set, item };
  }
  // Maintain the pen position across both font/style changes and subset breaks.
  line(runs: ReadonlyArray<{ text: string; font: string }>, y: number, size: number) {
    let chars = '',
      x = 36,
      dx = 0,
      active = 0;
    const emit = () => {
      if (!chars) return;
      this.commands.push(
        'BT /F' +
          active +
          ' ' +
          size +
          ' Tf ' +
          round(x) +
          ' ' +
          round(842 - y) +
          ' Td <' +
          chars +
          '> Tj ET',
      );
      chars = '';
      x += dx;
      dx = 0;
    };
    for (const run of runs) {
      const family = run.font.replace(/\d+px/, em + 'px');
      for (const char of run.text) {
        const { set, item } = this.lookup(family, char);
        if (active !== set.id) {
          emit();
          active = set.id;
        }
        chars += hex(item.index);
        dx += (item.width * size) / em;
      }
    }
    emit();
  }
  image(jpeg: Blob, pw: number, ph: number, y: number, w: number, h: number) {
    this.images += jpeg.size;
    if (this.images > 96 * 1024 * 1024) throw Error('limit');
    const id = this.stream(
      jpeg,
      '/Type /XObject /Subtype /Image /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Width ' +
        pw +
        ' /Height ' +
        ph,
    );
    this.resources.push('/I' + id + ' ' + ref(id));
    this.commands.push(
      'q ' + round(w) + ' 0 0 ' + round(h) + ' 36 ' + round(842 - y - h) + ' cm /I' + id + ' Do Q',
    );
  }
  endPage() {
    if (this.pages.length >= 160) throw Error('pages');
    const body = this.stream(new Blob([this.commands.join('\n')]));
    const fonts = Array.from(this.families.values())
      .flat()
      .map((s) => '/F' + s.id + ' ' + ref(s.id))
      .join(' ');
    this.pages.push(
      this.add(
        '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << ' +
          fonts +
          ' >> /XObject << ' +
          this.resources.join(' ') +
          ' >> >> /Contents ' +
          ref(body) +
          ' >>',
      ),
    );
    this.commands = [];
    this.resources = [];
  }
  finish() {
    for (const set of Array.from(this.families.values()).flat()) {
      const map = [
        '/CIDInit /ProcSet findresource begin 12 dict begin begincmap',
        '/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def',
        '/CMapName /MemoUnicode def /CMapType 2 def',
        '1 begincodespacerange <01> <f0> endcodespacerange',
      ];
      const glyphs = Array.from(set.chars);
      for (let i = 0; i < glyphs.length; i += 100) {
        const part = glyphs.slice(i, i + 100);
        map.push(
          part.length + ' beginbfchar',
          ...part.map(([c, g]) => '<' + hex(g.index) + '> <' + utf16(c) + '>'),
          'endbfchar',
        );
      }
      map.push('endcmap CMapName currentdict /CMap defineresource pop end end');
      const toUnicode = this.stream(new Blob([map.join('\n')]));
      const items = Array.from(set.chars.values());
      const names = items.map((g) => '/g' + g.index);
      const defs = items.map((g, i) => names[i] + ' ' + ref(g.stream)).join(' ');
      this.objects[set.id - 1] = new Blob([
        '<< /Type /Font /Subtype /Type3 /Name /F' +
          set.id +
          ' /FontBBox [-6 -21 74 59] /FontMatrix [0.017857143 0 0 0.017857143 0 0] /CharProcs << ' +
          defs +
          ' >> /Encoding << /Type /Encoding /Differences [1 ' +
          names.join(' ') +
          '] >> /FirstChar 1 /LastChar ' +
          items.length +
          ' /Widths [' +
          items.map((g) => g.width).join(' ') +
          '] /Resources << >> /ToUnicode ' +
          ref(toUnicode) +
          ' >>',
      ]);
    }
    this.objects[0] = new Blob(['<< /Type /Catalog /Pages 2 0 R >>']);
    this.objects[1] = new Blob([
      '<< /Type /Pages /Count ' +
        this.pages.length +
        ' /Kids [' +
        this.pages.map(ref).join(' ') +
        '] >>',
    ]);
    const files = [new Blob(['%PDF-1.5\n%µ$µ$\n'])];
    const xref = ['0000000000 65535 f \n'];
    let size = files[0].size;
    this.objects.forEach((obj, i) => {
      xref.push(String(size).padStart(10, '0') + ' 00000 n \n');
      const out = new Blob([i + 1 + ' 0 obj\n', obj, '\nendobj\n']);
      files.push(out);
      size += out.size;
    });
    return new Blob(
      [
        ...files,
        'xref\n0 ' + xref.length + '\n',
        ...xref,
        'trailer\n<< /Root 1 0 R /Size ' + xref.length + ' >>\nstartxref\n' + size + '\n%%EOF\n',
      ],
      { type: 'application/pdf' },
    );
  }
}
