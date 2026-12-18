export interface ImageNode {
  start: number;
  end: number;
  alt: string;
  url: string | null;
  /** Desktop-only presentation identity. It cannot authorize a protocol read. */
  slot?: string;
  width: number | null;
  height: number | null;
}

export const localImageResource =
  /^(?:djhx-image:\/\/localhost\/|http:\/\/djhx-image\.localhost\/)[0-9a-f-]{36}$/;

/** Convert exact UTF-16 ranges on incoming CRLF notes to the same LF space
 * as Marked and CodeMirror. Reject malformed, overlapping or split offsets. */
export function normalizedNodes(source: string, nodes: readonly ImageNode[]): ImageNode[] {
  let cursor = 0;
  let removed = 0;
  const result: ImageNode[] = [];
  const project = (offset: number) => {
    while (cursor < offset) {
      if (source[cursor] === '\r' && source[cursor + 1] === '\n') removed++;
      cursor++;
    }
    return offset - removed;
  };
  for (const node of nodes) {
    const { start, end } = node;
    if (
      !Number.isSafeInteger(start) ||
      !Number.isSafeInteger(end) ||
      start < cursor ||
      end <= start ||
      end > source.length ||
      !source.startsWith('![', start) ||
      (source[end - 1] === '\r' && source[end] === '\n')
    )
      return [];
    result.push({ ...node, start: project(start), end: project(end) });
  }
  return result;
}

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
      url: node.url && localImageResource.test(node.url) ? node.url : null,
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

/** Reserve room for a maximum-sized image on every admission. Use decoded
 * dimensions only, never the untrusted Markdown sizing hint. A click can
 * replace an older image in a crowded viewport without raising the budget. */
export function admitPreview(
  mounted: Iterable<HTMLElement>,
  remove: (target: HTMLElement) => void,
  explicit: boolean,
  files?: WeakMap<HTMLElement, Blob>,
): boolean {
  const pixels = 2048 ** 2;
  const bytes = 3 * 1024 ** 2;
  const entries = Array.from(mounted, (target) => {
    const image = target.querySelector('img');
    const decoded = image && image.naturalWidth * image.naturalHeight;
    return {
      target,
      cost: decoded || pixels,
      size: files ? (files.get(target)?.size ?? bytes) : 0,
    };
  });
  let used = entries.reduce((sum, entry) => sum + entry.cost, 0);
  let stored = entries.reduce((sum, entry) => sum + entry.size, 0);
  while (entries.length >= 16 || used > 3 * pixels || stored > 3 * bytes) {
    if (!explicit) return false;
    const oldest = entries.shift();
    if (!oldest) return false;
    used -= oldest.cost;
    stored -= oldest.size;
    remove(oldest.target);
  }
  return true;
}

/** Only grant-backed placeholders may generate resource requests. */
export function attachmentViewport(article: HTMLElement, markup: string) {
  let active: ReadonlyMap<string, string> | undefined;
  function bind(grants: ReadonlyMap<string, string> | undefined) {
    active = grants;
    for (const target of article.querySelectorAll<HTMLElement>('[data-attachment-slot]')) {
      const url = grants?.get(target.dataset.attachmentSlot!);
      if (url && localImageResource.test(url)) target.dataset.attachmentUrl = url;
      else target.removeAttribute('data-attachment-url');
      target.inert = !target.hasAttribute('data-attachment-url');
    }
  }
  let observer: IntersectionObserver | null = null;
  let alive = true;
  const visible = new Set<HTMLElement>();
  const observed = new Set<Element>();
  const mounted = new Map<HTMLElement, HTMLImageElement>();
  const failed = new Set<HTMLElement>();
  let loading: HTMLImageElement | null = null;
  let requested: HTMLElement | null = null;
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
    if (!alive || loading) return;
    const priority = requested;
    requested = null;
    for (const target of priority ? [priority, ...visible] : visible) {
      if (!visible.has(target)) continue;
      if (!target.isConnected || mounted.has(target) || failed.has(target)) continue;
      const url = target.dataset.attachmentUrl ?? '';
      if (!localImageResource.test(url)) continue;
      if (!admitPreview(mounted.keys(), remove, target === priority)) return;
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
    if (mounted.has(target)) return;
    requested = target;
    if (failed.delete(target)) target.classList.remove('attachment-failed');
    visible.add(target);
    next();
  };
  article.addEventListener('click', retry);

  const observedSelector = '[data-attachment-url],[data-attachment-slot]';
  function reset() {
    const rev = ++revision;
    observer?.disconnect();
    observer = null;
    visible.clear();
    observed.clear();
    requested = null;
    failed.clear();
    for (const target of mounted.keys()) remove(target);
    queueMicrotask(() => {
      if (!alive || rev !== revision || typeof IntersectionObserver === 'undefined') return;
      observer = new IntersectionObserver((entries) => {
        if (rev !== revision) return;
        for (const entry of entries) {
          const target = entry.target as HTMLElement;
          if (!article.contains(target)) continue;
          if (entry.isIntersecting) visible.add(target);
          else {
            visible.delete(target);
            remove(target);
          }
        }
        next();
      });
      for (const target of article.querySelectorAll(observedSelector)) {
        observed.add(target);
        observer.observe(target);
      }
    });
  }
  reset();
  return {
    bind,
    withdraw() {
      active = undefined;
      // Do not start another read while a long preview is in flight.
      for (const element of article.querySelectorAll<HTMLElement>(observedSelector)) {
        element.inert = true;
        element.removeAttribute('data-attachment-url');
        element.classList.remove('attachment-failed');
      }
      reset();
    },
    renewGrants(grants?: ReadonlyMap<string, string>) {
      if (active === grants) return;
      bind(grants);
      // Never restart a suspended read using the preceding generation.
      if (loading?.parentElement) remove(loading.parentElement);
      for (const target of failed) target.classList.remove('attachment-failed');
      failed.clear();
      next();
    },
    update(nextMarkup: string, replaced = false, grants?: ReadonlyMap<string, string>) {
      if (!replaced && markup === nextMarkup) return;
      markup = nextMarkup;
      if (active !== grants && loading?.parentElement) remove(loading.parentElement);
      bind(grants);
      if (replaced || !observer) return reset();
      for (const element of observed) {
        const target = element as HTMLElement;
        if (article.contains(target)) continue;
        observer.unobserve(target);
        observed.delete(target);
        visible.delete(target);
        failed.delete(target);
        remove(target);
      }
      for (const target of article.querySelectorAll(observedSelector)) {
        if (observed.has(target)) continue;
        observed.add(target);
        observer.observe(target);
      }
      next();
    },
    destroy() {
      alive = false;
      reset();
      article.removeEventListener('click', retry);
    },
  };
}
