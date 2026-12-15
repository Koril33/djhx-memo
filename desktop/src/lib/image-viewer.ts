export type Size = { width: number; height: number };
export type Point = { x: number; y: number };
export type View = Point & { scale: number; fit: boolean };
export type Frame = { image: Size; canvas: Size };
export type Occurrence = { url?: string; alt: string; link?: string; node: HTMLElement };
export type Picture = Size & {
  src: string;
  size: number;
  mime: 'image/png' | 'image/jpeg';
  release?: () => void;
  copy(): Promise<void>;
  save(): Promise<'saved' | 'requested' | 'cancelled'>;
  download?: () => void;
};

export type PictureProvider = {
  picker: boolean;
  load(item: Occurrence, signal: AbortSignal): Promise<Picture>;
  openLink(url: string): void;
};

export function fitScale({ image, canvas }: Frame) {
  return Math.min(1, canvas.width / image.width, canvas.height / image.height);
}

export const origin = { x: 0, y: 0 };
export function fit(frame: Frame): View {
  return { scale: fitScale(frame), fit: true, ...origin };
}

const stops = [0.1, 0.25, 0.5, 0.75, 1, 1.25, 1.5, 2, 3, 4, 6, 8];

export function nextScale(frame: Frame, current: number, direction: number) {
  const levels = stops.concat(fitScale(frame)).sort((a, b) => direction * (a - b));
  return levels.find((k) => (k - current) * direction > 1e-6) ?? current;
}

/** Pan is measured from the centered position in CSS pixels, independently per axis. */
export function constrain({ image, canvas }: Frame, view: View): View {
  const limit = (delta: number, overflow: number) => {
    if (overflow <= 0) return 0;
    const half = overflow / 2;
    return Math.min(half, Math.max(-half, delta));
  };
  return {
    ...view,
    x: limit(view.x, image.width * view.scale - canvas.width),
    y: limit(view.y, image.height * view.scale - canvas.height),
  };
}

/** Preserve the image point beneath the cursor, including a moving pinch midpoint. */
export function zoom(frame: Frame, view: View, target: number, from = origin, to = from): View {
  const scale = Math.min(8, Math.max(Math.min(0.1, fitScale(frame)), target));
  const ratio = scale / view.scale;
  return constrain(frame, {
    scale,
    fit: false,
    x: to.x + (view.x - from.x) * ratio,
    y: to.y + (view.y - from.y) * ratio,
  });
}

export function doubleZoom(frame: Frame, view: View, point: Point) {
  return view.fit ? zoom(frame, view, view.scale === 1 ? 2 : 1, point) : fit(frame);
}
