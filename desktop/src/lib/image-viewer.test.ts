import { describe, expect, it } from 'vitest';
import { previewFrameKey } from './attachment-preview';
import { constrain, doubleZoom, fit, fitScale, nextScale, zoom } from './image-viewer';

const canvas = { width: 800, height: 600 };
const regular = { canvas, image: { width: 1600, height: 900 } };
const tall = { canvas, image: { width: 120, height: 2048 } };

describe('viewer grant lifetime', () => {
  it('defers only download refreshes until the viewer closes', () => {
    const opened = previewFrameKey('2', 'p', '8', '1', '5', '');
    expect(previewFrameKey('2', 'p', '8', '1', '9', opened)).toBe(opened);
    expect(previewFrameKey('2', 'p', '8', '1', '9', '')).not.toBe(opened);
    expect(previewFrameKey('2', 'p', '8', '11', '9', opened)).not.toBe(opened);
    expect(previewFrameKey('2', 'p', '9', '1', '9', opened)).not.toBe(opened);
    expect(previewFrameKey('3', 'p', '8', '1', '9', opened)).not.toBe(opened);
    expect(previewFrameKey('2', 'q', '8', '1', '9', opened)).not.toBe(opened);
  });
});

describe('note picture geometry', () => {
  it('shows every corner, ascends through a nonstandard fit stop and keeps small images unscaled', () => {
    expect(fitScale(regular)).toBe(0.5);
    const start = fit(tall);
    expect(start.scale * tall.image.height).toBe(600);
    expect(nextScale(tall, 0.25, 1)).toBe(start.scale);
    expect(nextScale(tall, 0.5, -1)).toBe(start.scale);
    expect(nextScale(tall, 8, 1)).toBe(8);
    const tiny = { image: { width: 90, height: 90 }, canvas };
    expect(fitScale(tiny)).toBe(1);
    const large = doubleZoom(tiny, fit(tiny), { x: 14, y: 7 });
    expect(large).toMatchObject({ scale: 2, x: 0, y: 0 });
    expect(doubleZoom(tiny, large, { x: 0, y: 0 })).toEqual(fit(tiny));
  });

  it('anchors a detail where it was clicked, but never exposes space beyond an edge', () => {
    const detail = doubleZoom(tall, fit(tall), { x: 16, y: -150 });
    expect(detail).toEqual({ scale: 1, fit: false, x: 0, y: 362 });
    expect(constrain(tall, { ...detail, x: 1000, y: 2000 })).toMatchObject({ x: 0, y: 724 });
    expect(constrain(tall, { ...detail, y: -2000 }).y).toBe(-724);
    expect(doubleZoom(tall, detail, { x: 12, y: 230 })).toEqual(fit(tall));
  });

  it('tracks a moving pinch midpoint and honors the minimum even on a tiny canvas', () => {
    const start = fit(regular);
    const detail = zoom(regular, start, 1, { x: 90, y: 100 }, { x: 100, y: 120 });
    expect(detail).toEqual({ scale: 1, fit: false, x: -80, y: -80 });
    expect(zoom(regular, detail, 99).scale).toBe(8);
    expect(zoom(regular, detail, 0.01).scale).toBe(0.1);
    const small = { ...tall, canvas: { width: 280, height: 120 } };
    expect(zoom(small, detail, 0.01).scale).toBe(fitScale(small));
    expect(nextScale(small, 0.1, -1)).toBe(fitScale(small));
  });
});
