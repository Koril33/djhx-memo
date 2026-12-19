import type { EditorView } from '@codemirror/view';

export interface ScrollPoint {
  source: number;
  top: number;
}

type Coordinate = (index: number) => number;

/** Probe one monotonic axis and interpolate only the two bracketing outputs. */
function between(last: number, value: number, axis: Coordinate, output: Coordinate): number {
  let lo = 0,
    hi = last;
  let left = axis(lo),
    right = axis(hi);
  if (!Number.isFinite(left) || !Number.isFinite(right) || left > right) return NaN;
  if (value <= left) return output(lo);
  if (value >= right) return output(hi);
  while (lo + 1 < hi) {
    const mid = (lo + hi) >>> 1;
    const coordinate = axis(mid);
    if (!Number.isFinite(coordinate) || coordinate < left || coordinate > right) return NaN;
    if (coordinate <= value) {
      lo = mid;
      left = coordinate;
    } else {
      hi = mid;
      right = coordinate;
    }
  }
  const a = output(lo),
    b = output(hi);
  return a + ((value - left) / Math.max(1, right - left)) * (b - a);
}

export function interpolate(points: ScrollPoint[], value: number, reverse = false): number {
  if (!points.length) return 0;
  const axis = reverse ? 'top' : 'source';
  const output = reverse ? 'source' : 'top';
  return between(
    points.length - 1,
    value,
    (i) => points[i][axis],
    (i) => points[i][output],
  );
}

/** Top-level elements carry source offsets. Keep positions only for blocks
 * actually visited during this layout. Scrolling the pane moves all rectangles
 * together, so the cached coordinates are relative to its unscrolled origin. */
function previewMap(preview: HTMLElement, article: HTMLElement, length: number) {
  const blocks = article.children;
  const last = blocks.length;
  const measured = new Map<number, number>();
  const source = (index: number) => {
    if (index === last) return length;
    const offset = Number(blocks[index]?.getAttribute('data-source-from') ?? NaN);
    return Number.isSafeInteger(offset) && offset >= 0 && offset <= length ? offset : NaN;
  };
  return (value: number, reverse: boolean) => {
    if (!last || blocks.length !== last) return NaN;
    let origin: number | undefined;
    const top = (index: number) => {
      const cached = measured.get(index);
      if (cached !== undefined) return cached;
      origin ??= preview.getBoundingClientRect().top - preview.scrollTop;
      // Exclude the pane's bottom padding from the final source span.
      const y =
        index === last
          ? article.getBoundingClientRect().bottom
          : blocks[index].getBoundingClientRect().top;
      const result = y - origin;
      measured.set(index, result);
      return result;
    };
    return reverse ? between(last, value, top, source) : between(last, value, source, top);
  };
}

const jump = 'djhx:source-jump';

/** Outline and search commands can originate outside either scroll pane. */
export function claimSourceScroll(view: EditorView, target?: number) {
  view.scrollDOM.dispatchEvent(
    target === undefined ? new Event(jump) : new CustomEvent(jump, { detail: target }),
  );
}

interface Options {
  documentKey?: string | number;
  enabled: boolean;
  view: EditorView | undefined;
  version: string;
}

/** Owns listeners and measurements for one visible split session, not the document. */
export function splitScroll(node: HTMLElement, initial: Options) {
  let options = initial;
  let activeLeader: 'source' | 'preview' = 'source';
  // The source can gain a wrapped line without scrolling. Re-interpolating
  // its unchanged top then loses an end anchor in a much taller preview.
  let inputTop: number | undefined;
  let cleanup = () => {};
  const attach = () => {
    cleanup();
    const view = options.view;
    const preview = node.querySelector<HTMLElement>('.preview-pane');
    if (!view || !preview) return;
    const source = view.scrollDOM;
    const panes = [source, preview];
    let leader = activeLeader === 'preview' ? preview : source;
    let map: ReturnType<typeof previewMap> | undefined;
    let frame = 0;
    let live = true;
    let jumpOffset: number | undefined;
    const expected = new Map<HTMLElement, number>();
    const maximum = (pane: HTMLElement) => Math.max(0, pane.scrollHeight - pane.clientHeight);
    const sourceTop = () => {
      const y = Math.max(0, source.getBoundingClientRect().top - view.documentTop);
      const block = view.lineBlockAtHeight(y);
      return (
        block.from +
        Math.min(1, Math.max(0, (y - block.top) / Math.max(1, block.height))) *
          (block.to - block.from)
      );
    };
    const scrollSource = (position: number) => {
      const block = view.lineBlockAt(
        Math.round(Math.max(0, Math.min(view.state.doc.length, position))),
      );
      const ratio = (position - block.from) / Math.max(1, block.to - block.from);
      return (
        block.top +
        Math.max(0, Math.min(1, ratio)) * block.height +
        view.documentTop -
        source.getBoundingClientRect().top +
        source.scrollTop
      );
    };
    const sync = () => {
      frame = 0;
      if (!live || !source.clientHeight || !preview.clientHeight) return;
      if (!map) {
        const article = preview.querySelector('article');
        if (!article) return;
        map = previewMap(preview, article, view.state.doc.length);
      }
      const target = leader === source ? preview : source;
      let top: number;
      // If the source fits, its top is always zero and cannot describe the
      // reader's position in a tall image preview. Only explicit navigation
      // may move the preview in that case.
      const destination = jumpOffset;
      jumpOffset = undefined;
      if (leader === source && inputTop !== undefined) {
        if (Math.abs(source.scrollTop - inputTop) < 1) return;
        inputTop = undefined;
      }
      if (leader === source && maximum(source) <= 1) {
        if (destination === undefined) return;
        top = map(destination, false);
        if (!Number.isFinite(top)) return;
      } else if (leader.scrollTop <= 0) top = 0;
      else if (leader.scrollTop >= maximum(leader) - 1) top = maximum(target);
      else {
        const position = leader === source ? map(sourceTop(), false) : map(preview.scrollTop, true);
        if (!Number.isFinite(position)) return;
        top = leader === source ? position : scrollSource(position);
      }
      top = Math.max(0, Math.min(maximum(target), top));
      if (Math.abs(target.scrollTop - top) < 1) return;
      expected.set(target, top);
      target.scrollTop = top;
    };
    const schedule = () => {
      if (live && !frame) frame = requestAnimationFrame(sync);
    };
    const remeasure = () => {
      map = undefined;
      schedule();
    };
    const takeControl = (event: Event) => {
      leader = event.currentTarget as HTMLElement;
      activeLeader = leader === source ? 'source' : 'preview';
      expected.delete(leader);
      inputTop = leader === source && event.type === 'beforeinput' ? source.scrollTop : undefined;
      jumpOffset = event.type === jump ? (event as CustomEvent<number>).detail : undefined;
      if (event.type === jump && options.enabled) schedule();
    };
    const scroll = (event: Event) => {
      const pane = event.currentTarget as HTMLElement;
      const target = expected.get(pane);
      if (target !== undefined && Math.abs(pane.scrollTop - target) < 2) {
        expected.delete(pane);
        return;
      }
      expected.delete(pane);
      // Layout, scroll anchoring and late events from the preceding map
      // must not grant control to the follower. A user's gesture or an
      // editor input explicitly takes control before it scrolls.
      if (pane !== leader) return;
      schedule();
    };
    const gestures = ['wheel', 'pointerdown', 'touchstart', 'keydown', 'beforeinput', jump];
    // Keep tracking user ownership while an editor snapshot is waiting for
    // its preview. No geometry from that interval may be used for scrolling.
    for (const pane of panes) {
      for (const name of gestures) pane.addEventListener(name, takeControl, { passive: true });
    }
    const stopGestures = () => {
      for (const pane of panes) {
        for (const name of gestures) pane.removeEventListener(name, takeControl);
      }
    };
    if (!options.enabled) {
      cleanup = stopGestures;
      return;
    }
    for (const pane of panes) pane.addEventListener('scroll', scroll, { passive: true });
    const observer = new ResizeObserver(remeasure);
    observer.observe(node);
    observer.observe(source);
    observer.observe(preview);
    observer.observe(view.contentDOM);
    const article = preview.querySelector('article');
    if (article) observer.observe(article);
    // Highlighting and font swaps can move a block without changing the
    // overall height. Use current geometry, coalesced to one measurement.
    const changes = new MutationObserver(remeasure);
    changes.observe(preview, {
      childList: true,
      subtree: true,
      characterData: true,
      attributeFilter: ['data-source-from', 'data-source-to', 'class', 'style'],
    });
    preview.addEventListener('load', remeasure, true);
    preview.ownerDocument.fonts?.addEventListener('loadingdone', remeasure);
    remeasure();
    cleanup = () => {
      live = false;
      observer.disconnect();
      changes.disconnect();
      preview.removeEventListener('load', remeasure, true);
      preview.ownerDocument.fonts?.removeEventListener('loadingdone', remeasure);
      cancelAnimationFrame(frame);
      stopGestures();
      for (const pane of panes) pane.removeEventListener('scroll', scroll);
    };
  };
  attach();
  return {
    update(next: Options) {
      if (
        options.enabled === next.enabled &&
        options.view === next.view &&
        options.documentKey === next.documentKey &&
        (!next.enabled || options.version === next.version)
      )
        return;
      // The same EditorView can be reused by a different note. Its restored
      // source anchor always wins over ownership from the previous document.
      if (options.view !== next.view || options.documentKey !== next.documentKey) {
        activeLeader = 'source';
        inputTop = undefined;
      }
      options = next;
      attach();
    },
    destroy() {
      cleanup();
    },
  };
}
