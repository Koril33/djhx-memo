import type { Note } from './types';

export interface NoteTarget {
  profile: string;
  id: string;
  document: number;
}

/** Serializes saves and reads while only the latest, still-owned intent may install a note. */
export class NoteNavigation {
  private revision = 0;
  private wanted: { target: NoteTarget; revision: number } | undefined;
  private flight: Promise<void> | undefined;

  constructor(
    private hooks: {
      prepare(): Promise<void>;
      read(target: NoteTarget): Promise<Note>;
      current(target: NoteTarget): boolean;
      commit(note: Note, current: () => boolean): Promise<void>;
      busy(active: boolean): void;
      failed(error: unknown): void;
    },
  ) {}

  open(target: NoteTarget): Promise<void> {
    this.wanted = { target, revision: ++this.revision };
    this.hooks.busy(true);
    this.flight ??= this.drain().finally(() => {
      this.flight = undefined;
    });
    return this.flight;
  }

  /** In-flight native reads may finish, but lose permission to change presentation. */
  cancel(): void {
    this.revision++;
    this.wanted = undefined;
    this.hooks.busy(false);
  }

  private async drain(): Promise<void> {
    try {
      while (this.wanted) {
        const job = this.wanted;
        const current = () => job.revision === this.revision && this.hooks.current(job.target);
        try {
          await this.hooks.prepare();
          if (!current()) {
            if (this.wanted === job) this.wanted = undefined;
            continue;
          }
          const note = await this.hooks.read(job.target);
          if (current()) await this.hooks.commit(note, current);
        } catch (error) {
          if (current()) {
            this.wanted = undefined;
            this.hooks.failed(error);
          }
        }
        if (this.wanted === job) this.wanted = undefined;
      }
    } finally {
      this.hooks.busy(false);
    }
  }
}
