/**
 * Partition changes are speculative until the destination list and any in-progress
 * edits are confirmed. A superseding navigation invalidates even non-abortable
 * native reads. It must own its own delay and error feedback.
 */
export class SectionNavigation {
  private pending?: AbortController;
  private timer?: ReturnType<typeof setTimeout>;

  constructor(private readonly progress: (visible: boolean) => void) {}

  get active() {
    return !!this.pending;
  }

  cancel(): void {
    if (!this.pending) return;
    this.pending.abort();
    this.pending = undefined;
    clearTimeout(this.timer);
    this.progress(false);
  }

  async start(
    prepare: (signal: AbortSignal) => Promise<void>,
    failed: (error: unknown) => void,
  ): Promise<void> {
    this.cancel();
    const job = new AbortController();
    this.pending = job;
    this.timer = setTimeout(() => {
      if (this.pending === job) this.progress(true);
    }, 200);
    try {
      await prepare(job.signal);
    } catch (error) {
      if (!job.signal.aborted) failed(error);
    } finally {
      if (this.pending === job) this.cancel();
    }
  }
}

type Anchor = { id: string; index: number; offset: number };

/** List anchors are session-local. Only inspect rendered rows, never fetch more pages. */
export class SectionAnchors {
  private saved = new Map<boolean, Anchor>();

  clear(): void {
    this.saved.clear();
  }

  capture(root: HTMLElement | undefined, deleted: boolean, query: string): void {
    // Navigation clears the query; a filtered list cannot supply the unfiltered anchor.
    if (!root || query.trim() || !root.clientHeight) return;
    const rows = root.querySelectorAll<HTMLElement>('[data-note-id]');
    const top = root.getBoundingClientRect().top;
    let low = 0;
    let high = rows.length;
    while (low < high) {
      const mid = (low + high) >>> 1;
      if (rows[mid].getBoundingClientRect().bottom > top) high = mid;
      else low = mid + 1;
    }
    const row = rows[low];
    if (!row) {
      this.saved.delete(deleted);
      return;
    }
    this.saved.set(deleted, {
      id: row.dataset.noteId!,
      index: low,
      offset: top - row.getBoundingClientRect().top,
    });
  }

  restore(root: HTMLElement | undefined, deleted: boolean): void {
    if (!root) return;
    root.scrollTop = 0;
    const anchor = this.saved.get(deleted);
    if (!anchor) return;
    const rows = root.querySelectorAll<HTMLElement>('[data-note-id]');
    const target =
      Array.from(rows).find((row) => row.dataset.noteId === anchor.id) ?? rows[anchor.index];
    if (target) {
      root.scrollTop =
        target.getBoundingClientRect().top - root.getBoundingClientRect().top + anchor.offset;
    }
  }
}
