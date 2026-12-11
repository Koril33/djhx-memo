export const trayRestoreTimeoutMs = 5_000;

/** WebKitGTK must present the restored page before its preview is replaced by
 * a focused contenteditable. The first frame is still before that paint. */
export function waitForTrayPaint(
  activation: Promise<boolean>,
  current: () => boolean,
  foreground: () => boolean,
) {
  return new Promise<boolean>((resolve) => {
    let finished = false;
    let frame = 0;
    const timeout = setTimeout(() => finish(false), trayRestoreTimeoutMs);
    function finish(ready: boolean) {
      finished = true;
      clearTimeout(timeout);
      if (frame) cancelAnimationFrame(frame);
      resolve(ready);
    }
    void activation.then((active) => {
      if (finished) return;
      if (!active || !current()) return finish(false);
      function checkPaint() {
        if (!current()) return finish(false);
        if (foreground()) return finish(true);
        // A compositor can confirm presentation before keyboard focus arrives.
        frame = requestAnimationFrame(checkPaint);
      }
      frame = requestAnimationFrame(() => {
        frame = requestAnimationFrame(checkPaint);
      });
    });
  });
}

/** A tray activation and the writable view can arrive in either order. Only the
 * latest request owns the draft, and it may deliver focus once in the foreground. */
export class DraftFocus {
  private pending?: { activation?: number; focus?: () => void };

  constructor(private foreground: () => boolean) {}

  begin(activation?: number) {
    const request: NonNullable<typeof this.pending> = { activation };
    this.pending = request;
    return {
      current: () => this.pending === request,
      rendered: (focus: () => void) => {
        if (this.pending !== request) return;
        request.focus = focus;
        this.deliver();
      },
    };
  }

  activated(id: number): void {
    if (this.pending?.activation !== id) return;
    this.pending.activation = undefined;
    this.deliver();
  }

  deliver(): void {
    const request = this.pending;
    if (!request?.focus || request.activation !== undefined || !this.foreground()) return;
    this.pending = undefined;
    request.focus();
  }

  cancel(): void {
    this.pending = undefined;
  }
}
