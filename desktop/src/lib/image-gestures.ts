import { constrain, doubleZoom, zoom, type Frame, type Point, type View } from './image-viewer';

type Controls = {
  current: () => { frame: Frame; view: View } | undefined;
  move: (view: View) => void;
  navigate: (direction: number) => void;
  menu: (point: Point) => void;
  close: () => void;
  toggle: () => void;
};

const distance = (a: Point, b: Point) => Math.hypot(a.x - b.x, a.y - b.y);
const middle = (a: Point, b: Point) => ({ x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 });

/** Interpret only events from the canvas. A multi-touch gesture cannot
 * become a tap or swipe when the second finger is lifted. */
export function imageGestures(node: HTMLElement, controls: Controls) {
  const pointers = new Map<number, Point>();
  let start: Point | undefined;
  let swipe = false;
  let moved = false;
  let onImage = false;
  let lastTap: { where: Point; time: number } | undefined;
  let timer: ReturnType<typeof setTimeout>;

  function point(e: MouseEvent) {
    const rect = node.getBoundingClientRect();
    return { x: e.clientX - rect.left - rect.width / 2, y: e.clientY - rect.top - rect.height / 2 };
  }

  function down(e: PointerEvent) {
    if (e.button !== 0 || (e.target instanceof Element && e.target.closest('button'))) return;
    if (!pointers.size) {
      start = point(e);
      moved = false;
      onImage = e.target instanceof HTMLImageElement;
      swipe =
        e.pointerType === 'touch' &&
        !!controls.current()?.view.fit &&
        e.clientX > 24 &&
        e.clientX < window.innerWidth - 24;
    } else {
      start = undefined;
      lastTap = undefined;
      clearTimeout(timer);
    }
    pointers.set(e.pointerId, point(e));
    node.setPointerCapture(e.pointerId);
  }

  function move(e: PointerEvent) {
    const prev = pointers.get(e.pointerId);
    if (!prev) return;
    const current = point(e);
    const before = [...pointers.values()];
    pointers.set(e.pointerId, current);
    const state = controls.current();
    if (!state) return;
    const { frame, view } = state;
    if (pointers.size === 2) {
      const [a, b] = before,
        [c, d] = [...pointers.values()];
      controls.move(
        zoom(
          frame,
          view,
          (view.scale * distance(c, d)) / Math.max(1, distance(a, b)),
          middle(a, b),
          middle(c, d),
        ),
      );
    } else if (pointers.size === 1) {
      if (start && distance(start, current) > 5) moved = true;
      if (!view.fit && (moved || !start)) {
        controls.move(
          constrain(frame, {
            ...view,
            x: view.x + current.x - prev.x,
            y: view.y + current.y - prev.y,
          }),
        );
      }
    }
  }

  function up(e: PointerEvent) {
    if (!pointers.delete(e.pointerId) || !start || pointers.size) return;
    const state = controls.current();
    const end = point(e);
    const dx = end.x - start.x,
      dy = end.y - start.y;
    if (moved || distance(end, start) > 5) {
      if (swipe && state?.view.fit && Math.abs(dx) > Math.max(52, Math.abs(dy) * 1.6))
        controls.navigate(dx < 0 ? 1 : -1);
      return;
    }
    if (!onImage) {
      if (e.target === node || e.target instanceof HTMLElement) controls.close();
      return;
    }
    if (!state) return;
    if (lastTap && e.timeStamp - lastTap.time < 350 && distance(end, lastTap.where) < 22) {
      clearTimeout(timer);
      lastTap = undefined;
      controls.move(doubleZoom(state.frame, state.view, end));
    } else {
      lastTap = { where: end, time: e.timeStamp };
      if (e.pointerType === 'touch') timer = setTimeout(controls.toggle, 360);
    }
  }

  function cancel(e: PointerEvent) {
    pointers.delete(e.pointerId);
    start = undefined;
  }

  function wheel(e: WheelEvent) {
    if (e.ctrlKey || e.metaKey || !e.deltaY) return;
    const state = controls.current();
    if (!state) return;
    e.preventDefault();
    const delta = e.deltaY * (e.deltaMode ? 30 : 1);
    controls.move(
      zoom(state.frame, state.view, state.view.scale * Math.exp(-delta * 0.002), point(e)),
    );
  }

  function menu(e: MouseEvent) {
    if (
      !(e.target instanceof HTMLImageElement) ||
      ('pointerType' in e && e.pointerType === 'touch') ||
      window.matchMedia('(pointer: coarse)').matches
    )
      return;
    e.preventDefault();
    controls.menu({ x: e.clientX, y: e.clientY });
  }

  node.addEventListener('pointerdown', down);
  node.addEventListener('pointermove', move);
  node.addEventListener('pointerup', up);
  node.addEventListener('pointercancel', cancel);
  node.addEventListener('wheel', wheel, { passive: false });
  node.addEventListener('contextmenu', menu);
  return {
    destroy() {
      clearTimeout(timer);
      node.removeEventListener('pointerdown', down);
      node.removeEventListener('pointermove', move);
      node.removeEventListener('pointerup', up);
      node.removeEventListener('pointercancel', cancel);
      node.removeEventListener('wheel', wheel);
      node.removeEventListener('contextmenu', menu);
    },
  };
}
