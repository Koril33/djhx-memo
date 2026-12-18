import { expect, it } from 'vitest';
import { locateHeadings } from './headings';
import { activeOutlineIndex, outlineRows } from './outline-tree';

const headings = locateHeadings('title\n\n## A\n#### X\n##### X\n### B\n## A\n### Y\n# Tail');
it('indents by ancestors, supports repeated labels and hides descendants only', () => {
  expect(outlineRows(headings, new Set()).map((r) => r.depth)).toEqual([0, 1, 2, 1, 0, 1, 0]);
  const rows = outlineRows(headings, new Set([1, 4]));
  expect(rows.map((r) => r.index)).toEqual([0, 1, 3, 4, 6]);
  expect(rows.filter((r) => r.parent).map((r) => r.index)).toEqual([0, 1, 4]);
});
it('locates a section by offset, even before the first heading and at the final one', () => {
  expect(activeOutlineIndex(headings, 0)).toBe(-1);
  for (const [index, h] of headings.entries()) {
    expect(activeOutlineIndex(headings, h.offset)).toBe(index);
    expect(activeOutlineIndex(headings, h.offset + 1)).toBe(index);
  }
});
