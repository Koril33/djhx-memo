type TextRun = { node: Text; from: number; to: number };
type Projection = { text: string; runs: TextRun[] };

const blocks = /^(P|H[1-6]|PRE|BLOCKQUOTE|HR|UL|OL|LI|DIV|TR|TABLE)$/;

/** Project rendered prose, never outerHTML. Avoid selection.toString(), which
 * includes attachment actions in some engines and drops line breaks in others.
 * Runs keep the DOM positions needed to search across inline formatting. */
function project(root: Node, imageLabel: string): Projection {
  const runs: TextRun[] = [];
  let text = '';
  let separator = '';
  let inCode = false;
  const append = (source: string, node?: Text) => {
    if (!source) return;
    if (text) text += separator;
    separator = '';
    const from = text.length;
    text += source;
    if (node) runs.push({ node, from, to: text.length });
  };
  const line = () => {
    if (!text.endsWith('\n')) separator = '\n';
  };
  const walk = (parent: Node) => {
    for (const child of parent.childNodes) {
      if (child instanceof Text) {
        // Markdown emits formatting newlines between block nodes.
        if (!inCode && /^\s*\n\s*$/.test(child.data) && (separator || !text)) continue;
        append(child.data, child);
        continue;
      }
      if (
        !(child instanceof HTMLElement) ||
        child.hidden ||
        child.getAttribute('aria-hidden') === 'true'
      )
        continue;
      if (child.hasAttribute('data-attachment-alt') || child instanceof HTMLImageElement) {
        // Alternate text has no DOM text offset. Do not pretend that a
        // display label is searchable inside a private image URL.
        if (root.nodeType === Node.DOCUMENT_FRAGMENT_NODE)
          append(child.dataset.attachmentAlt || child.getAttribute('alt') || imageLabel);
        else line();
        continue;
      }
      if (child.matches('button,input,select,textarea,script,style,[role=checkbox],.task-static'))
        continue;
      if (child.tagName === 'BR') {
        append('\n');
        continue;
      }
      const block = blocks.test(child.tagName);
      if (block) line();
      const prev = inCode;
      inCode ||= child.tagName === 'PRE';
      walk(child);
      inCode = prev;
      if (block) line();
      else if (child.matches('td,th')) separator = '\t';
    }
  };
  walk(root);
  return { text, runs };
}

export function previewMatches(article: HTMLElement, term: string) {
  const { text, runs } = project(article, '');
  const offsets: number[] = [];
  if (term) {
    const pattern = new RegExp(term.replace(/[.*+?^{}()|[\]\\$]/g, '\\$&'), 'giu');
    for (const match of text.matchAll(pattern)) offsets.push(match.index!);
  }
  // A one-character search can match an entire 1 MiB note. Materialize
  // just the active Range (and bounded highlights), not a Range per character.
  function position(offset: number) {
    let low = 0;
    let high = runs.length;
    while (low < high) {
      const mid = (low + high) >>> 1;
      if (runs[mid].to <= offset) low = mid + 1;
      else high = mid;
    }
    return runs[low];
  }
  return {
    count: offsets.length,
    range(index: number): Range | undefined {
      const start = offsets[index];
      if (start === undefined) return;
      const end = start + term.length;
      const first = position(start);
      const last = position(end - 1);
      if (!first?.node.isConnected || !last?.node.isConnected) return;
      const range = document.createRange();
      range.setStart(first.node, Math.max(0, start - first.from));
      range.setEnd(last.node, Math.max(0, end - last.from));
      return range;
    },
  };
}

type Options = { mode: string; empty: boolean; imageLabel: string };

/** Scope selection to this preview. An input, modal or the source editor
 * always owns its own shortcuts, even if the browser kept a stale selection. */
export function previewSelection(pane: HTMLElement, options: Options) {
  pane.tabIndex = 0;
  const article = () => pane.querySelector('article');
  function available() {
    return (
      options.mode !== 'source' &&
      pane.clientHeight > 0 &&
      !document.querySelector(
        'dialog[open], [aria-modal=true], details[open] > .popover-menu, details[open] > .menu-panel',
      )
    );
  }
  function keydown(event: KeyboardEvent) {
    if (
      event.defaultPrevented ||
      event.isComposing ||
      event.keyCode === 229 ||
      !(event.ctrlKey || event.metaKey) ||
      event.altKey ||
      event.shiftKey ||
      event.key.toLowerCase() !== 'a' ||
      !available()
    )
      return;
    const active = document.activeElement;
    const root = article();
    const selection = window.getSelection();
    if (!selection) return;
    if (
      !pane.contains(active) &&
      !(
        active === document.body &&
        (options.mode === 'preview' || root?.contains(selection.anchorNode))
      )
    )
      return;
    event.preventDefault();
    selection.removeAllRanges();
    if (!options.empty && root) {
      const range = document.createRange();
      range.selectNodeContents(root);
      selection.addRange(range);
    }
  }

  function copy(event: ClipboardEvent) {
    const root = article();
    const selection = window.getSelection();
    if (
      event.defaultPrevented ||
      !root ||
      !selection?.rangeCount ||
      selection.isCollapsed ||
      !root.contains(selection.anchorNode) ||
      !available()
    )
      return;
    const active = document.activeElement;
    if (active !== document.body && !pane.contains(active)) return;
    event.preventDefault();
    if (options.empty || !event.clipboardData) return;
    const range = selection.getRangeAt(0).cloneRange();
    if (!root.contains(range.startContainer)) range.setStart(root, 0);
    if (!root.contains(range.endContainer)) range.setEnd(root, root.childNodes.length);
    const ancestor = range.commonAncestorContainer;
    const owner = ancestor instanceof Element ? ancestor : ancestor.parentElement;
    if (owner?.closest('button,[role=checkbox],[aria-hidden=true]')) return;
    const text = project(range.cloneContents(), options.imageLabel).text;
    if (!text) return;
    event.clipboardData.clearData();
    event.clipboardData.setData('text/plain', text);
  }

  document.addEventListener('keydown', keydown);
  document.addEventListener('copy', copy);
  return {
    update(next: Options) {
      options = next;
    },
    destroy() {
      document.removeEventListener('keydown', keydown);
      document.removeEventListener('copy', copy);
    },
  };
}
