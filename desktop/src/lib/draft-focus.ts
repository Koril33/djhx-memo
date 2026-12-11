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
