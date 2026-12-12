import type { EditorState, StateEffect } from '@codemirror/state';
import { isLargeNote } from './note-size';

type Saved = {
  state: EditorState;
  generation: string;
  top: number;
  left: number;
  scroll?: StateEffect<unknown>;
};

/** Component-local, bounded cache. A changed generation or body never restores old history. */
export class DocumentStates {
  private saved = new Map<string, Saved>();
  private current = '';
  private generation = '';
  private cacheable = false;

  activate(
    id: string,
    generation: string,
    content: string,
    cacheable: boolean,
    previous: EditorState,
    top: number,
    left: number,
    scroll?: StateEffect<unknown>,
    createdFromDraft?: string,
  ): Saved | null | undefined {
    // The first create acknowledgement gives the current draft a durable key.
    // Keep its live EditorState, including edits made while the create was in flight.
    if (id === this.current || this.current === createdFromDraft) {
      this.current = id;
      this.generation = generation;
      this.cacheable = cacheable;
      return undefined;
    }
    if (this.current && this.cacheable && !isLargeNote(previous.doc.toString())) {
      this.saved.delete(this.current);
      this.saved.set(this.current, {
        state: previous,
        generation: this.generation,
        top,
        left,
        scroll,
      });
    }
    const found = this.saved.get(id);
    this.saved.delete(id);
    while (this.saved.size > 2) this.saved.delete(this.saved.keys().next().value!);
    this.current = id;
    this.generation = generation;
    this.cacheable = cacheable;
    return cacheable && found?.generation === generation && found.state.doc.toString() === content
      ? found
      : null;
  }
}
