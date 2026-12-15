/** The browser handles background inertness. Keep Tab and app shortcuts inside
 * the top dialog, including when the focused button becomes disabled. */
export function imageDialog(
  node: HTMLDialogElement,
  options: {
    dismiss(): void;
    keys?: (event: KeyboardEvent) => void;
    point?: { x: number; y: number };
  },
) {
  const buttons = () =>
    Array.from(node.querySelectorAll<HTMLButtonElement>('button:enabled')).filter(
      (el) => el.getClientRects().length && getComputedStyle(el).visibility === 'visible',
    );
  function keydown(e: KeyboardEvent) {
    e.stopPropagation();
    if (e.isComposing || e.keyCode === 229 || e.defaultPrevented) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      if (!e.repeat) options.dismiss();
    } else if (e.key === 'Tab' || (options.point && ['ArrowDown', 'ArrowUp'].includes(e.key))) {
      e.preventDefault();
      const list = buttons();
      const index = list.indexOf(document.activeElement as HTMLButtonElement);
      const dir = e.shiftKey || e.key === 'ArrowUp' ? -1 : 1;
      list[(index + dir + list.length) % list.length]?.focus();
    } else {
      options.keys?.(e);
    }
  }
  function cancel(e: Event) {
    e.preventDefault();
    options.dismiss();
  }
  function outside(e: MouseEvent) {
    if (e.target !== node) return;
    const rect = node.getBoundingClientRect();
    if (
      e.clientX < rect.left ||
      e.clientX > rect.right ||
      e.clientY < rect.top ||
      e.clientY > rect.bottom
    )
      options.dismiss();
  }
  const dismiss = () => options.dismiss();
  const position = () => {
    if (!options.point) return;
    node.style.left =
      Math.max(6, Math.min(options.point.x, window.innerWidth - node.offsetWidth - 6)) + 'px';
    node.style.top =
      Math.max(6, Math.min(options.point.y, window.innerHeight - node.offsetHeight - 6)) + 'px';
  };
  node.addEventListener('keydown', keydown);
  node.addEventListener('cancel', cancel);
  node.addEventListener('click', outside);
  node.showModal();
  const observer = new ResizeObserver(position);
  if (options.point) {
    position();
    observer.observe(node);
    window.addEventListener('resize', position);
    window.addEventListener('blur', dismiss);
    node.addEventListener('wheel', dismiss);
  }
  (node.querySelector<HTMLElement>('[data-initial-focus]') ?? buttons()[0])?.focus({
    preventScroll: true,
  });
  return {
    destroy() {
      observer.disconnect();
      window.removeEventListener('resize', position);
      window.removeEventListener('blur', dismiss);
      node.removeEventListener('wheel', dismiss);
      node.removeEventListener('click', outside);
      node.removeEventListener('keydown', keydown);
      node.removeEventListener('cancel', cancel);
      node.close();
    },
  };
}
