import type { Heading } from './headings';

/** Resolve relative indentation even for documents starting at H2 or skipping levels. */
export function outlineRows(headings: Heading[], collapsed: ReadonlySet<number>) {
  const parents: number[] = [];
  let hiddenBelow = 7;
  const rows = [];
  for (let index = 0; index < headings.length; index++) {
    const { level, label } = headings[index];
    if (level > hiddenBelow) continue;
    hiddenBelow = 7;
    while (parents.length && parents[parents.length - 1] >= level) parents.pop();
    const parent = headings[index + 1]?.level > level;
    rows.push({ index, label, depth: parents.length, parent });
    if (parent && collapsed.has(index)) hiddenBelow = level;
    parents.push(level);
  }
  return rows;
}

/** Last heading at or above a source position, or -1 in the preamble. */
export function activeOutlineIndex(headings: Heading[], offset: number) {
  let a = 0,
    b = headings.length;
  while (a < b) {
    const mid = (a + b) >>> 1;
    if (headings[mid].offset <= offset) a = mid + 1;
    else b = mid;
  }
  return a - 1;
}
