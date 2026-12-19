import { blockHtml, type PreviewBlock } from './markdown';

// Only generated, sanitized Markdown enters this DOM. No preview DOM is
// converted back into HTML or treated as evidence of a new image grant.
const occurrence = '[data-attachment-slot],[data-attachment-url]';
const identity = (element: Element) =>
  element.getAttribute('data-attachment-slot') ?? element.getAttribute('data-attachment-url');

function sameBlock(a: Node, b: Node) {
  if (a.nodeName !== b.nodeName || a.textContent !== b.textContent) return false;
  if (!(a instanceof Element) || !(b instanceof Element)) return true;
  const left = a.querySelectorAll<HTMLElement>(occurrence);
  const right = b.querySelectorAll<HTMLElement>(occurrence);
  return (
    left.length === right.length &&
    Array.from(left).every((image, i) => identity(image) === identity(right[i]))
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
      if (previous.matches(occurrence) || next.matches(occurrence)) {
        if (
          identity(previous) === identity(next) &&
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

/** A position shift changes attributes on every later block. Compare the
 * actual ordered renderer output without those attributes. Never attempt to
 * tokenize HTML or infer Markdown boundaries from the live DOM. */
export function changedBlocks(before: PreviewBlock[], after: PreviewBlock[]): number[] | null {
  if (before.length !== after.length || !before.length) return null;
  const changed: number[] = [];
  for (let i = 0; i < before.length; i++) {
    const a = before[i],
      b = after[i];
    if (a.body === b.body) continue;
    if (changed.length >= 16) return null;
    if (!a.plain || !b.plain) {
      // Task buttons have snapshot-specific versions. Reconcile these from
      // their complete new HTML, never edit version numbers in user content.
      if (
        !a.body.includes(' data-task-line=') ||
        !b.body.includes(' data-task-line=') ||
        a.body.replace(taskVersion, '') !== b.body.replace(taskVersion, '')
      )
        return null;
    }
    changed.push(i);
  }
  return changed;
}
const taskVersion = / data-preview-version="[0-9]+"/g;

function patchBlocks(
  article: HTMLElement,
  template: HTMLTemplateElement,
  before?: PreviewBlock[],
  after?: PreviewBlock[],
) {
  if (!before || !after || article.children.length !== before.length) return false;
  const changes = changedBlocks(before, after);
  if (!changes) return false;
  const targets = article.children;
  const replacements: [Element, Element][] = [];
  for (const i of changes) {
    template.innerHTML = blockHtml(after[i]);
    const element = template.content.firstElementChild;
    if (
      template.content.childElementCount !== 1 ||
      !element ||
      element.nodeName !== targets[i].nodeName
    )
      return false;
    replacements.push([targets[i], element]);
  }
  for (const [old, next] of replacements) patch(old, next);
  for (let i = 0; i < after.length; i++) {
    if (before[i].from !== after[i].from)
      targets[i].setAttribute('data-source-from', String(after[i].from));
    if (before[i].to !== after[i].to)
      targets[i].setAttribute('data-source-to', String(after[i].to));
  }
  return true;
}

/** Retain the first visible block and its in-block offset when edits elsewhere
 * or a highlight change would move it. Never write to the editor scroller. */
export function patchPreview(
  article: HTMLElement,
  markup: string,
  before?: PreviewBlock[],
  after?: PreviewBlock[],
) {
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
  if (!patchBlocks(article, template, before, after)) {
    template.innerHTML = markup;
    patchChildren(article, template.content);
  }
  if (pane && anchor) {
    const survivor = article.contains(anchor) ? anchor : blocks[Math.min(lo, blocks.length - 1)];
    if (survivor) {
      const rect = survivor.getBoundingClientRect();
      pane.scrollTop += rect.top - top + Math.min(offset, rect.height);
    }
  }
}
