/** Find the marker on a line already identified as a task by the Markdown
 * parser. Nested list or quote containers can share the same physical line.
 */
export function taskMarker(line: string): { offset: number; checked: boolean } | null {
  let remaining = line.trimStart();
  while (remaining) {
    const quote = /^>[ \t]*/.exec(remaining);
    if (quote) {
      remaining = remaining.slice(quote[0].length);
      continue;
    }
    const item = /^(?:[-+*]|[0-9]{1,9}[.)])[ \t]+/.exec(remaining);
    if (!item) return null;
    remaining = remaining.slice(item[0].length);
    const marker = /^\[([ xX])\](?:[ \t]|$)/.exec(remaining);
    if (marker) return { offset: line.length - remaining.length + 1, checked: marker[1] !== ' ' };
  }
  return null;
}

export function toggledTask(source: string, line: number, checked: boolean): string | null {
  if (!Number.isSafeInteger(line) || line < 0) return null;
  const lines = source.split('\n');
  const current = lines[line];
  if (current === undefined) return null;
  const marker = taskMarker(current.replace(/\r$/, ''));
  if (!marker || marker.checked !== checked) return null;
  lines[line] =
    current.slice(0, marker.offset) + (checked ? ' ' : 'x') + current.slice(marker.offset + 1);
  return lines.join('\n');
}

export interface PreviewContext {
  source: string;
  profileId: string;
  documentKey: number;
  noteId: string | null;
}
export interface PreviewSnapshot extends PreviewContext {
  version: string;
}

export class PreviewState {
  private serial = 0;
  private previous: PreviewSnapshot | null = null;

  capture(context: PreviewContext): PreviewSnapshot {
    if (
      this.previous &&
      this.previous.source === context.source &&
      this.previous.profileId === context.profileId &&
      this.previous.documentKey === context.documentKey &&
      this.previous.noteId === context.noteId
    )
      return this.previous;
    this.previous = { ...context, version: String(++this.serial) };
    return this.previous;
  }
}

export function taskSnapshotMatches(
  snapshot: PreviewSnapshot,
  buttonVersion: string | undefined,
  current: PreviewContext,
): boolean {
  return (
    buttonVersion === snapshot.version &&
    snapshot.source === current.source &&
    snapshot.profileId === current.profileId &&
    snapshot.documentKey === current.documentKey &&
    (snapshot.noteId === null || snapshot.noteId === current.noteId)
  );
}
