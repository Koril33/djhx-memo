import { describe, expect, it, vi } from 'vitest';
import { DraftFocus } from './draft-focus';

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
