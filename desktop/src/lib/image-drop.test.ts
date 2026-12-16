import { describe, expect, it, vi } from 'vitest';
import { imageDropHandler } from './image-drop';

const png = new File(['bytes'], 'photo.png');
function drag(files: File[], type = 'drop', isTrusted = true) {
  return {
    type,
    isTrusted,
    clientX: 40,
    clientY: 90,
    preventDefault: vi.fn(),
    stopPropagation: vi.fn(),
    dataTransfer: { files, types: ['Files'] },
  } as unknown as DragEvent;
}

function setup(inside = true) {
  const caret = { left: 40, right: 40, top: 80, bottom: 102 };
  const view = {
    scrollDOM: { contains: () => inside },
    posAtCoords: vi.fn(() => 3),
    coordsAtPos: () => caret,
  };
  const show = vi.fn();
  const insert = vi.fn();
  return { handle: imageDropHandler(() => view, show, insert), show, insert, view, caret };
}

describe('native image drop', () => {
  it('previews the mapped position without touching selection and inserts only on drop', () => {
    const { handle, show, insert, view, caret } = setup();
    const hover = drag([], 'dragover');
    handle(hover);
    expect(hover.dataTransfer?.dropEffect).toBe('copy');
    expect(show).toHaveBeenCalledWith(caret);
    expect(insert).not.toHaveBeenCalled();
    const event = drag([png]);
    handle(event);
    expect(event.preventDefault).toHaveBeenCalled();
    expect(event.stopPropagation).toHaveBeenCalled();
    expect(view.posAtCoords).toHaveBeenCalledWith({ x: 40, y: 90 }, false);
    expect(show).toHaveBeenLastCalledWith(null);
    expect(insert).toHaveBeenCalledExactlyOnceWith(png, 3);
  });

  it('rejects empty and multiple files without reading them as text', () => {
    const { handle, insert } = setup();
    for (const files of [[], [png, png], [new File([], 'empty')]]) {
      const event = drag(files);
      handle(event);
      expect(event.stopPropagation).toHaveBeenCalled();
    }
    expect(insert.mock.calls).toEqual([
      [null, 3],
      [null, 3],
      [null, 3],
    ]);
  });

  it('blocks file navigation outside a writable editor and ignores synthetic drops', () => {
    const insert = vi.fn();
    const outside = setup(false);
    const fake = setup();
    const event = drag([png]);
    imageDropHandler(() => undefined, vi.fn(), insert)(event);
    outside.handle(event);
    fake.handle(drag([png], 'drop', false));
    expect(event.preventDefault).toHaveBeenCalledTimes(2);
    for (const callback of [insert, outside.insert, fake.insert])
      expect(callback).not.toHaveBeenCalled();
  });

  it('leaves text drags to CodeMirror without looking up paths or links', () => {
    const { handle, insert } = setup();
    const event = drag([]);
    Object.assign(event.dataTransfer!, { types: ['text/plain', 'text/uri-list'] });
    handle(event);
    expect(event.preventDefault).not.toHaveBeenCalled();
    expect(insert).not.toHaveBeenCalled();
  });
});
