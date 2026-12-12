import { attachmentViewport } from './attachment-preview';

// Renderer-generated buttons contain only the bundled check SVG. User HTML
// cannot produce this tag or the data-task-line attribute.
const taskButton = /<button\b[^>]* data-task-line="(\d+)"[^>]*>[\s\S]*?<\/button>/g;

const attachmentUrl = / data-attachment-url="([^"]+)"/g;

type PreviewContent = {
  markup: string;
  documentKey: number;
  imageKey: string;
  carriedFrom: string | undefined;
};

export function taskMarkup(markup: string) {
  const controls = new Map<string, string>();
  const structure = markup.replace(taskButton, (html, line: string) => {
    controls.set(line, html);
    return `<task-control line="${line}"></task-control>`;
  });
  return { structure, controls };
}

/** Patch verified generated task controls in place. The article's scroll,
 * focus, other elements and attachment viewport retain their identity.
 */
export function previewContent(article: HTMLElement, initial: PreviewContent) {
  article.innerHTML = initial.markup;
  const images = attachmentViewport(article, initial.markup);
  let current = initial;
  let analyzed = taskMarkup(initial.markup);
  return {
    update(next: PreviewContent) {
      if (next.markup === current.markup && next.documentKey === current.documentKey) {
        current = next;
        return;
      }
      const changed = taskMarkup(next.markup);
      const sameDocument = current.documentKey === next.documentKey;
      const grantRenewal =
        next.carriedFrom !== undefined &&
        current.imageKey !== '' &&
        (next.carriedFrom === current.imageKey ||
          (next.imageKey === current.imageKey && next.carriedFrom === current.carriedFrom)) &&
        analyzed.structure.replace(attachmentUrl, ' data-renewed-grant') ===
          changed.structure.replace(attachmentUrl, ' data-renewed-grant');
      if (sameDocument && (analyzed.structure === changed.structure || grantRenewal)) {
        const template = article.ownerDocument.createElement('template');
        for (const button of article.querySelectorAll<HTMLButtonElement>(
          'button[data-task-line]',
        )) {
          const line = button.dataset.taskLine!;
          const html = changed.controls.get(line);
          if (!html || html === analyzed.controls.get(line)) continue;
          template.innerHTML = html;
          const rendered = template.content.firstElementChild as HTMLButtonElement;
          button.dataset.previewVersion = rendered.dataset.previewVersion;
          for (const attribute of ['class', 'aria-checked', 'aria-label', 'title']) {
            const value = rendered.getAttribute(attribute)!;
            if (button.getAttribute(attribute) !== value) button.setAttribute(attribute, value);
          }
          if (rendered.innerHTML !== button.innerHTML)
            button.replaceChildren(...rendered.childNodes);
        }
        if (grantRenewal && analyzed.structure !== changed.structure) {
          const urls = [...changed.structure.matchAll(attachmentUrl)];
          article.querySelectorAll<HTMLElement>('[data-attachment-url]').forEach((node, i) => {
            node.dataset.attachmentUrl = urls[i][1];
          });
          images.renewGrants();
        }
      } else {
        const scroll = article.closest<HTMLElement>('.preview-pane');
        const top = scroll?.scrollTop;
        const active = article.ownerDocument.activeElement;
        const focusedTask =
          sameDocument && active instanceof HTMLButtonElement && article.contains(active)
            ? active.dataset.taskLine
            : undefined;
        article.innerHTML = next.markup;
        images.update(next.markup, true);
        if (sameDocument && scroll && top !== undefined) scroll.scrollTop = top;
        if (focusedTask) {
          const replacement = [
            ...article.querySelectorAll<HTMLButtonElement>('button[data-task-line]'),
          ].find((button) => button.dataset.taskLine === focusedTask);
          replacement?.focus({ preventScroll: true });
        }
      }
      current = next;
      analyzed = changed;
    },
    destroy: () => images.destroy(),
  };
}
