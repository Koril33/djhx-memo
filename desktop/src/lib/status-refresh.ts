import { InvokeError, fixedErrorMessage } from './bridge';

type Operation = 'readStatus' | 'readList' | 'readNote';

export interface RefreshRequest {
  current: () => boolean;
  reloadList: boolean;
  requireList: () => void;
  operation: Operation;
}

export interface RefreshIssue {
  operation: Operation;
  message: ReturnType<typeof fixedErrorMessage>;
  warn: boolean;
}

/** Tracks only background reads. Explicit operations propagate their own failures. */
export class StatusRefresh {
  private revision = 0;
  private failures = 0;
  private warning = false;
  private retryList = false;

  constructor(private report: (issue: RefreshIssue | null) => void) {}

  invalidate(): void {
    this.revision++;
  }

  /** A superseded read, including a skipped list update, cannot confirm recovery. */
  async run(force: boolean, read: (request: RefreshRequest) => Promise<boolean>): Promise<void> {
    const revision = ++this.revision;
    const request: RefreshRequest = {
      current: () => revision === this.revision,
      reloadList: force || this.retryList,
      // Record the pending read before committing event_seq. A profile change or
      // a superseding status read may interrupt us before any list result arrives.
      requireList: () => {
        if (revision === this.revision) this.retryList = true;
      },
      operation: 'readStatus',
    };
    try {
      const complete = await read(request);
      if (!request.current()) return;
      if (!complete) {
        if (request.operation !== 'readStatus') request.requireList();
        return;
      }
      this.retryList = false;
      if (this.failures) {
        this.failures = 0;
        this.warning = false;
        this.report(null);
      }
    } catch (error) {
      if (request.operation !== 'readStatus') request.requireList();
      if (force) throw error;
      if (!request.current()) return;
      const detail = error instanceof InvokeError ? error.detail : null;
      if (detail?.code === 'UPDATE_BUSY') return;
      const message = fixedErrorMessage(error);
      this.failures++;
      const busy = message?.code === 'LOCAL_STORAGE_FAILED' && message.key === 'storageBusy';
      this.warning ||= !busy || this.failures >= 3;
      this.report({ operation: request.operation, message, warn: this.warning });
    }
  }
}
