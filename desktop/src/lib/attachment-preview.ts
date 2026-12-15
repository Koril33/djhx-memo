export interface ImageNode {
  start: number;
  end: number;
  alt: string;
  url: string | null;
  width: number | null;
  height: number | null;
}

const resource = /^(?:djhx-image:\/\/localhost\/|http:\/\/djhx-image\.localhost\/)[0-9a-f-]{36}$/;

/** Replace only the exact occurrences derived from this saved snapshot by Core.
 * Marked never supplies a start offset, and its entity handling isn't an authority.
 */
export function prepareAttachmentSource(source: string, nodes: readonly ImageNode[]) {
  const markers = new Map<string, ImageNode>();
  const adjustments: { from: number; to: number; start: number; end: number }[] = [];
  const nonce = nodes.length ? crypto.randomUUID() : '';
  let transformed = '';
  let previous = 0;
  for (const node of nodes) {
    const { start, end } = node;
    if (
      !Number.isSafeInteger(start) ||
      !Number.isSafeInteger(end) ||
      start < previous ||
      end <= start ||
      end > source.length ||
      !source.startsWith('![', start)
    )
      continue;
    const marker = `djhx-preview-${nonce}-${markers.size}`;
    transformed += source.slice(previous, start);
    const from = transformed.length;
    transformed += `![](${marker})`;
    adjustments.push({ from, to: transformed.length, start, end });
    markers.set(marker, {
      ...node,
      url: node.url && resource.test(node.url) ? node.url : null,
    });
    previous = end;
  }
  transformed += source.slice(previous);

  function originalOffset(offset: number): number {
    // Binary search rather than scanning every preceding image per Markdown block.
    let low = 0;
    let high = adjustments.length;
    while (low < high) {
      const mid = (low + high) >>> 1;
      if (adjustments[mid].from <= offset) low = mid + 1;
      else high = mid;
    }
    const prior = adjustments[low - 1];
    if (!prior) return offset;
    if (offset < prior.to) return prior.start;
    return prior.end + offset - prior.to;
  }

  function lines(text: string): number[] {
    const starts = [0];
    for (let i = text.indexOf('\n'); i !== -1; i = text.indexOf('\n', i + 1)) starts.push(i + 1);
    return starts;
  }
  const originalLines = adjustments.length ? lines(source) : [];
  const derivedLines = adjustments.length ? lines(transformed) : [];
  function originalLine(line: number): number {
    if (!adjustments.length || derivedLines[line] === undefined) return line;
    const offset = originalOffset(derivedLines[line]);
    let low = 0;
    let high = originalLines.length;
    while (low < high) {
      const mid = (low + high) >>> 1;
      if (originalLines[mid] <= offset) low = mid + 1;
      else high = mid;
    }
    return low - 1;
  }
  return { transformed, markers, originalOffset, originalLine };
}

/** Downloads advance a global revision. Keep the fixed viewer sequence until
 * dismissal, but never retain its grants across a note or session change. */
export function previewFrameKey(
  version: string,
  profile: string,
  generation: string,
  selection: string,
  revision: string,
  opened: string,
) {
  const prefix = `${version}:${profile}:${generation}:${selection}:`;
  return opened.startsWith(prefix) ? opened : prefix + revision;
}

/** Only successfully decoded images become actionable. */
export function describePreview(img: HTMLImageElement, target: HTMLElement) {
  img.alt = target.dataset.attachmentAlt ?? '';
  img.referrerPolicy = 'no-referrer';
  img.draggable = false;
  img.tabIndex = 0;
  img.setAttribute('role', 'button');
  img.setAttribute(
    'aria-label',
    [target.dataset.attachmentView, img.alt].filter(Boolean).join(': '),
  );
}

/** Only grant-backed placeholders may generate resource requests. At most one
 * resource is loading and four decoded images are retained by this view. */
export function attachmentViewport(article: HTMLElement, markup: string) {
  let observer: IntersectionObserver | null = null;
  let alive = true;
  const visible = new Set<HTMLElement>();
  const mounted = new Map<HTMLElement, HTMLImageElement>();
  const failed = new Set<HTMLElement>();
  let loading: HTMLImageElement | null = null;
  let revision = 0;

  function remove(target: HTMLElement) {
    const img = mounted.get(target);
    if (!img) return;
    img.onload = img.onerror = null;
    img.remove();
    img.removeAttribute('src');
    mounted.delete(target);
    target.classList.remove('attachment-ready');
    if (loading === img) loading = null;
  }

  function next() {
    if (!alive || loading || mounted.size >= 4) return;
    for (const target of visible) {
      if (!target.isConnected || mounted.has(target) || failed.has(target)) continue;
      const url = target.dataset.attachmentUrl ?? '';
      if (!resource.test(url)) continue;
      const img = article.ownerDocument.createElement('img');
      describePreview(img, target);
      img.decoding = 'async';
      const rev = revision;
      mounted.set(target, img);
      loading = img;
      img.onload = () => {
        if (rev !== revision || loading !== img || !target.isConnected) return;
        target.classList.add('attachment-ready');
        loading = null;
        next();
      };
      img.onerror = () => {
        if (rev !== revision || loading !== img) return;
        failed.add(target);
        remove(target);
        target.classList.add('attachment-failed');
        next();
      };
      target.append(img);
      img.src = url;
      break;
    }
  }
  const retry = (event: Event) => {
    if (!(event.target instanceof Element)) return;
    const target = event.target.closest<HTMLElement>('[data-attachment-url]');
    if (!target || !article.contains(target)) return;
    if (failed.delete(target)) target.classList.remove('attachment-failed');
    visible.add(target);
    next();
  };
  article.addEventListener('click', retry);

  function reset() {
    const rev = ++revision;
    observer?.disconnect();
    observer = null;
    visible.clear();
    failed.clear();
    for (const target of mounted.keys()) remove(target);
    queueMicrotask(() => {
      if (!alive || rev !== revision || typeof IntersectionObserver === 'undefined') return;
      observer = new IntersectionObserver((entries) => {
        if (rev !== revision) return;
        for (const entry of entries) {
          const target = entry.target as HTMLElement;
          if (entry.isIntersecting) visible.add(target);
          else {
            visible.delete(target);
            remove(target);
          }
        }
        next();
      });
      for (const target of article.querySelectorAll('[data-attachment-url]'))
        observer.observe(target);
    });
  }
  reset();
  return {
    renewGrants() {
      // A verified marker-only save retains the displayed pixels and geometry,
      // but all new image requests must use grants for the new saved revision.
      if (loading?.parentElement) remove(loading.parentElement);
      for (const target of failed) target.classList.remove('attachment-failed');
      failed.clear();
      next();
    },
    update(nextMarkup: string, replaced = false) {
      if (replaced || markup !== nextMarkup) {
        markup = nextMarkup;
        reset();
      }
    },
    destroy() {
      alive = false;
      reset();
      article.removeEventListener('click', retry);
    },
  };
}
