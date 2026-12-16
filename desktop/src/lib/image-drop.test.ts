import { afterEach, describe, expect, it, vi } from 'vitest';
import { imageDropHandler, nativeDropHandler } from './image-drop';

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
    state: { doc: {} },
    scrollDOM: { contains: () => inside },
    posAtCoords: vi.fn(() => 3),
    coordsAtPos: () => caret,
  };
  const show = vi.fn();
  const insert = vi.fn();
  return { handle: imageDropHandler(() => view, show, insert), show, insert, view, caret };
}

describe('native image drop', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('blocks the URI-only file representation exposed by WebKitGTK', () => {
    const { view, show, insert } = setup();
    const handle = imageDropHandler(
      () => view,
      show,
      insert,
      () => true,
    );
    for (const extra of ['text/html', 'text/plain']) {
      for (const kind of ['dragover', 'drop']) {
        const event = drag([], kind);
        Object.assign(event.dataTransfer!, { types: ['text/uri-list', extra] });
        handle(event);
        expect(event.preventDefault).toHaveBeenCalledOnce();
        expect(event.stopPropagation).toHaveBeenCalledOnce();
      }
    }
    expect(insert).not.toHaveBeenCalled();
    const text = drag([]);
    Object.assign(text.dataTransfer!, { types: ['text/plain'] });
    handle(text);
    expect(text.preventDefault).not.toHaveBeenCalled();
  });

  it('resolves a GTK drop against the source pane before handing off its token', () => {
    const { view, show, insert, caret } = setup();
    const elementFromPoint = vi.fn(() => ({}));
    vi.stubGlobal('document', { elementFromPoint });
    const handle = nativeDropHandler(
      () => view,
      show,
      insert,
      () => 1,
    );
    const at = { x: 50, y: 32 };
    handle({ ...at, kind: 'over', token: null });
    expect(show).toHaveBeenLastCalledWith(caret);
    expect(insert).not.toHaveBeenCalled();
    handle({ ...at, kind: 'leave', token: null });
    expect(show).toHaveBeenLastCalledWith(null);
    handle({ ...at, kind: 'release', id: 'first', token: null });
    view.posAtCoords.mockReturnValue(8);
    handle({ ...at, kind: 'drop', id: 'old', token: 'invalid' });
    handle({ ...at, kind: 'drop', id: 'first', token: 'once' });
    handle({ ...at, kind: 'drop', id: 'first', token: 'twice' });
    expect(elementFromPoint).toHaveBeenLastCalledWith(50, 32);
    expect(view.posAtCoords).toHaveBeenLastCalledWith(at, false);
    expect(insert).toHaveBeenCalledExactlyOnceWith({ token: 'once' }, 3);
    handle({ ...at, kind: 'release', id: 'second', token: null });
    handle({ ...at, kind: 'drop', id: 'second', token: null });
    expect(insert).toHaveBeenLastCalledWith(null, 8);
  });

  it('does not redeem GTK tokens outside the editor, after a mode change, or without a target', () => {
    const { view, show, insert } = setup(false);
    const drop = { kind: 'drop' as const, id: 'file', token: 'unused', x: 10, y: 15 };
    const release = { ...drop, kind: 'release' as const, token: null };
    vi.stubGlobal('document', { elementFromPoint: () => ({}) });
    let current: typeof view | undefined = view;
    const handle = nativeDropHandler(
      () => current,
      show,
      insert,
      () => 1,
    );
    handle(release);
    handle(drop);
    current = undefined;
    handle(release);
    current = setup().view;
    handle(drop);
    vi.stubGlobal('document', { elementFromPoint: () => null });
    handle(release);
    handle(drop);
    expect(insert).not.toHaveBeenCalled();
    expect(show).toHaveBeenLastCalledWith(null);
  });

  it('discards delayed GTK data after switching notes in one editor or editing the document', () => {
    const { view, show, insert } = setup();
    vi.stubGlobal('document', { elementFromPoint: () => ({}) });
    let key = 1;
    const handle = nativeDropHandler(
      () => view,
      show,
      insert,
      () => key,
    );
    const at = { x: 18, y: 45, id: 'item' };
    handle({ ...at, kind: 'release', token: null });
    key++;
    handle({ ...at, kind: 'drop', token: 'discard' });
    handle({ ...at, kind: 'release', token: null });
    view.state.doc = {};
    handle({ ...at, kind: 'drop', token: 'discard' });
    expect(insert).not.toHaveBeenCalled();
  });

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

  it('rejects empty files even within a batch without reading them as text', () => {
    const { handle, insert } = setup();
    for (const files of [[], [png, new File([], 'bad')], [new File([], 'empty')]]) {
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

  it('shows a count only for file items without reading their contents on hover', () => {
    const { handle, show, insert, caret } = setup();
    const hover = drag([], 'dragover');
    Object.assign(hover.dataTransfer!, {
      items: [{ kind: 'file' }, { kind: 'string' }, { kind: 'file' }],
    });
    handle(hover);
    expect(show).toHaveBeenCalledWith(caret, 2);
    expect(insert).not.toHaveBeenCalled();
  });

  it('accepts a batch through nine in delivery order and rejects the tenth', () => {
    const { handle, insert } = setup();
    const last = new File(['last'], 'last.png');
    const nine = [...Array<File>(8).fill(png), last];
    handle(drag([png, last]));
    handle(drag(nine));
    handle(drag([...nine, png]));
    expect(insert.mock.calls).toEqual([
      [[png, last], 3],
      [nine, 3],
      [null, 3, 'ATTACHMENT_BATCH_LIMIT'],
    ]);
  });

  it('reports an oversize GTK handoff only for the original release', () => {
    const { view, show, insert } = setup();
    vi.stubGlobal('document', { elementFromPoint: () => ({}) });
    const handle = nativeDropHandler(
      () => view,
      show,
      insert,
      () => 42,
    );
    const params = { id: 'batch', x: 18, y: 45, token: null };
    handle({ ...params, kind: 'release' });
    handle({ ...params, kind: 'drop', error: 'ATTACHMENT_BATCH_LIMIT' });
    handle({ ...params, kind: 'drop', token: 'late' });
    expect(insert).toHaveBeenCalledExactlyOnceWith(null, 3, 'ATTACHMENT_BATCH_LIMIT');
    handle({ ...params, kind: 'release' });
    handle({ ...params, kind: 'drop', error: 'ATTACHMENT_READ_FAILED' });
    expect(insert).toHaveBeenLastCalledWith(null, 3, 'ATTACHMENT_READ_FAILED');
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
