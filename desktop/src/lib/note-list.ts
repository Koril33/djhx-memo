import type { Note } from './types';

// A list row needs only the first nonempty line and the beginning of its
// successors. Never allocate an array of all lines or join a whole long note.
function* nonemptyLines(text: string) {
  let start = 0;
  while (start < text.length) {
    const end = text.indexOf('\n', start);
    const line = text.slice(start, end < 0 ? text.length : end);
    if (line.trim()) yield line;
    if (end < 0) return;
    start = end + 1;
  }
}

/** Preserve the original 80-code-point title limit while a save is pending. */
export function draftTitle(text: string, untitled: string): string {
  const first = nonemptyLines(text).next().value;
  if (first === undefined) return untitled;
  let title = '';
  let length = 0;
  for (const char of first.replace(/^\s*#{1,6}\s+/, '')) {
    if (length++ === 80) break;
    title += char;
  }
  return title;
}

/** Keep the list's original whitespace and UTF-16 clipping semantics. */
export function noteExcerpt(text: string): string {
  const lines = nonemptyLines(text);
  lines.next();
  let excerpt = '';
  for (const line of lines) {
    if (excerpt) excerpt += ' ';
    excerpt += line.slice(0, 90 - excerpt.length);
    if (excerpt.length === 90) break;
  }
  return excerpt;
}

function sameFields<T extends object>(left: T, right: T): boolean {
  if (left === right) return true;
  const keys = Object.keys(left) as (keyof T)[];
  return (
    keys.length === Object.keys(right).length &&
    keys.every((key) => {
      if (!Object.hasOwn(right, key)) return false;
      if (left[key] === right[key]) return true;
      // A conflict is the only non-scalar field in a core note row.
      const a = left[key];
      const b = right[key];
      return key === 'conflict' && !!a && !!b && typeof a === 'object' && typeof b === 'object'
        ? sameFields(a, b)
        : false;
    })
  );
}

/** Compare complete ordered rows, including sync and purge metadata which
 * can change without a new generation. Call only within the same profile. */
export function sameNoteList(previous: readonly Note[], next: readonly Note[]): boolean {
  return previous.length === next.length && previous.every((item, i) => sameFields(item, next[i]));
}
