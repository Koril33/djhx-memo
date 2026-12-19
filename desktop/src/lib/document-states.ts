import type { EditorState, StateEffect } from '@codemirror/state';
import type { EditorView } from '@codemirror/view';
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

  // CodeMirror's Text is immutable. Keep only the current flattened value:
  // undo history can keep many earlier Text instances reachable.
  private text?: { doc: EditorState['doc']; value: string };

  read(doc: EditorState['doc']): string {
    if (this.text?.doc !== doc) this.text = { doc, value: doc.toString() };
    return this.text.value;
  }

  activateView(
    id: string,
    generation: string,
    content: string,
    cacheable: boolean,
    view: Pick<EditorView, 'state' | 'scrollDOM' | 'scrollSnapshot'>,
    createdFromDraft?: string,
  ) {
    // Reading scrollTop can force layout. A local edit or save receipt updates
    // this generation without ever leaving the existing viewport.
    const leaving = this.cacheable && this.current !== id && this.current !== createdFromDraft;
    return this.activate(
      id,
      generation,
      content,
      cacheable,
      view.state,
      leaving ? view.scrollDOM.scrollTop : 0,
      leaving ? view.scrollDOM.scrollLeft : 0,
      leaving ? view.scrollSnapshot() : undefined,
      createdFromDraft,
    );
  }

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
    if (this.current && this.cacheable && !isLargeNote(this.read(previous.doc))) {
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
    return cacheable && found?.generation === generation && this.read(found.state.doc) === content
      ? found
      : null;
  }
}
