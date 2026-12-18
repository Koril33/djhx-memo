// Only generated, sanitized Markdown enters this DOM. No preview DOM is
// converted back into HTML or treated as evidence of a new image grant.
function sameBlock(a: Node, b: Node) {
  if (a.nodeName !== b.nodeName || a.textContent !== b.textContent) return false;
  if (!(a instanceof Element) || !(b instanceof Element)) return true;
  const left = a.querySelectorAll<HTMLElement>('[data-attachment-url]');
  const right = b.querySelectorAll<HTMLElement>('[data-attachment-url]');
  return (
    left.length === right.length &&
    Array.from(left).every(
      (image, i) => image.dataset.attachmentUrl === right[i].dataset.attachmentUrl,
    )
  );
}

function patch(previous: Node, next: Node) {
  if (previous.isEqualNode(next)) return;
  if (previous.nodeName === next.nodeName) {
    if (previous.nodeType === Node.TEXT_NODE) {
      previous.nodeValue = next.nodeValue;
      return;
    }
    if (
      previous instanceof Element &&
      next instanceof Element &&
      previous.namespaceURI === next.namespaceURI
    ) {
      // A decoded thumbnail and its loading/error state belong to this
      // exact occurrence. The viewport owns those children.
      if (
        previous.hasAttribute('data-attachment-url') ||
        next.hasAttribute('data-attachment-url')
      ) {
        if (
          previous.getAttribute('data-attachment-url') ===
            next.getAttribute('data-attachment-url') &&
          previous.getAttribute('data-attachment-alt') ===
            next.getAttribute('data-attachment-alt') &&
          previous.getAttribute('data-attachment-view') ===
            next.getAttribute('data-attachment-view') &&
          previous.getAttribute('style') === next.getAttribute('style')
        )
          return;
      } else {
        for (const name of previous.getAttributeNames()) {
          if (!next.hasAttribute(name)) previous.removeAttribute(name);
        }
        for (const { name, value } of next.attributes) {
          if (previous.getAttribute(name) !== value) previous.setAttribute(name, value);
        }
        patchChildren(previous, next);
        return;
      }
    }
  }
  previous.parentNode?.replaceChild(next, previous);
}

/** Patch a contiguous edit and keep unchanged prefix/suffix blocks attached,
 * even when source offsets moved. Match occurrences in order, not by digest. */
function patchChildren(parent: Element, content: ParentNode) {
  const before = Array.from(parent.childNodes);
  const after = Array.from(content.childNodes);
  const common = Math.min(before.length, after.length);
  let start = 0,
    tail = 0;
  if (before.length !== after.length) {
    while (start < common && sameBlock(before[start], after[start])) {
      patch(before[start], after[start]);
      start++;
    }
    while (
      tail < common - start &&
      sameBlock(before[before.length - tail - 1], after[after.length - tail - 1])
    ) {
      tail++;
    }
  }
  for (let i = start; i < common - tail; i++) patch(before[i], after[i]);
  for (let i = common - tail; i < before.length - tail; i++) before[i].remove();
  const sibling = before[before.length - tail] ?? null;
  for (let i = common - tail; i < after.length - tail; i++) parent.insertBefore(after[i], sibling);
  for (let i = tail; i > 0; i--) patch(before[before.length - i], after[after.length - i]);
}

/** Retain the first visible block and its in-block offset when edits elsewhere
 * or a highlight change would move it. Never write to the editor scroller. */
export function patchPreview(article: HTMLElement, markup: string) {
  const pane = article.closest<HTMLElement>('.preview-pane');
  const originalTop = pane?.scrollTop ?? 0;
  const top = pane && originalTop > 0 ? pane.getBoundingClientRect().top : 0;
  const blocks = article.children;
  let lo = 0,
    hi = blocks.length;
  if (originalTop > 0) {
    while (lo < hi) {
      const mid = (lo + hi) >>> 1;
      if (blocks[mid].getBoundingClientRect().bottom <= top) lo = mid + 1;
      else hi = mid;
    }
  }
  const anchor = originalTop > 0 ? blocks[lo] : undefined;
  const offset = anchor ? top - anchor.getBoundingClientRect().top : 0;
  const template = article.ownerDocument.createElement('template');
  template.innerHTML = markup;
  patchChildren(article, template.content);
  if (pane && anchor) {
    const survivor = article.contains(anchor) ? anchor : blocks[Math.min(lo, blocks.length - 1)];
    if (survivor) {
      const rect = survivor.getBoundingClientRect();
      pane.scrollTop += rect.top - top + Math.min(offset, rect.height);
    }
  }
}
