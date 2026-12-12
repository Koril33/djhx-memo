import { afterEach, describe, expect, it, vi } from 'vitest';
import { DraftFocus, trayRestoreTimeoutMs, waitForTrayPaint } from './draft-focus';

describe('restoring the Linux tray window', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  function frames() {
    vi.useFakeTimers();
    const pending: Array<() => void> = [];
    vi.stubGlobal('requestAnimationFrame', (callback: () => void) => pending.push(callback));
    vi.stubGlobal('cancelAnimationFrame', vi.fn());
    return pending;
  }

  it.each([true, false])(
    'checks ownership after the restored page paints (current=%s)',
    async (owned) => {
      const pending = frames();
      const request = new DraftFocus(() => true);
      const current = request.begin(1);
      const ready = waitForTrayPaint(Promise.resolve(true), current.current, () => true);
      await Promise.resolve();
      expect(pending).toHaveLength(1);
      pending.shift()!();
      expect(pending).toHaveLength(1);
      if (!owned) request.cancel();
      pending.shift()!();
      await expect(ready).resolves.toBe(owned);
    },
  );

  it('keeps the old document if native activation is refused', async () => {
    const pending = frames();
    await expect(
      waitForTrayPaint(
        Promise.resolve(false),
        () => true,
        () => true,
      ),
    ).resolves.toBe(false);
    expect(pending).toHaveLength(0);
  });

  it('abandons a hidden window when the compositor supplies no frame', async () => {
    const pending = frames();
    const ready = waitForTrayPaint(
      Promise.resolve(true),
      () => true,
      () => false,
    );
    await Promise.resolve();
    expect(pending).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(trayRestoreTimeoutMs);
    await expect(ready).resolves.toBe(false);
    expect(cancelAnimationFrame).toHaveBeenCalledWith(1);
  });

  it('waits for actual foreground after a compositor acknowledges the window', async () => {
    const pending = frames();
    let foreground = false;
    const ready = waitForTrayPaint(
      Promise.resolve(true),
      () => true,
      () => foreground,
    );
    await Promise.resolve();
    pending.shift()!();
    pending.shift()!();
    expect(pending).toHaveLength(1);
    foreground = true;
    pending.shift()!();
    await expect(ready).resolves.toBe(true);
  });

  it('ignores a native acknowledgement that arrives after timeout', async () => {
    const pending = frames();
    let activate!: (value: boolean) => void;
    const native = new Promise<boolean>((resolve) => {
      activate = resolve;
    });
    const ready = waitForTrayPaint(
      native,
      () => true,
      () => true,
    );
    await vi.advanceTimersByTimeAsync(trayRestoreTimeoutMs);
    await expect(ready).resolves.toBe(false);
    activate(true);
    await Promise.resolve();
    expect(pending).toHaveLength(0);
  });
});

describe('new draft focus', () => {
  it('delivers a foreground request immediately after render, only once', () => {
    const focus = vi.fn();
    const drafts = new DraftFocus(() => true);
    const request = drafts.begin();
    drafts.deliver();
    expect(focus).not.toHaveBeenCalled();
    request.rendered(focus);
    drafts.deliver();
    expect(focus).toHaveBeenCalledOnce();
  });

  it.each(['before', 'after'])('accepts native activation %s the tray draft renders', (order) => {
    let foreground = false;
    const focus = vi.fn();
    const drafts = new DraftFocus(() => foreground);
    const request = drafts.begin(17);
    if (order === 'before') drafts.activated(17);
    request.rendered(focus);
    if (order === 'after') drafts.activated(17);
    expect(focus).not.toHaveBeenCalled();
    foreground = true;
    drafts.deliver();
    drafts.activated(17);
    expect(focus).toHaveBeenCalledOnce();
  });

  it('ignores superseded saves, stale tray acknowledgements and abandoned interactions', () => {
    const drafts = new DraftFocus(() => true);
    const oldFocus = vi.fn();
    const newFocus = vi.fn();
    const old = drafts.begin(1);
    const next = drafts.begin(2);
    expect(old.current()).toBe(false);
    old.rendered(oldFocus);
    next.rendered(newFocus);
    drafts.activated(1);
    expect(next.current()).toBe(true);
    drafts.cancel();
    drafts.activated(2);
    drafts.deliver();
    expect(oldFocus).not.toHaveBeenCalled();
    expect(newFocus).not.toHaveBeenCalled();
  });
});
