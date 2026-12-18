import { describe, expect, it, vi } from 'vitest';
import { draftTitle, noteExcerpt, sameNoteList } from './note-list';
import { formatTime } from './preferences';
import type { Note } from './types';

const stamp = '2026-11-07T20:05:00Z';
const note: Note = {
  id: 'n1',
  content: 'Title\nBody',
  title: 'Title',
  generation: '1',
  deleted: false,
  created_at: stamp,
  updated_at: stamp,
  conflict: null,
  save_state: 'saved',
  sync_state: 'pending',
};

describe('note list projections', () => {
  it('retains title, Unicode boundaries and excerpt whitespace on long and empty lines', () => {
    const text = '\r\n  \n \t### ' + '📝'.repeat(81) + '\n\n  text  \n \t \n 结尾\n';
    expect(draftTitle(text, 'Empty')).toBe('📝'.repeat(80));
    expect(noteExcerpt(text)).toBe('  text    结尾');
    expect(draftTitle(' \r\n ', 'Empty')).toBe('Empty');
    expect(draftTitle('  ####### Test', 'Empty')).toBe('  ####### Test');
    expect(draftTitle('# ', 'Empty')).toBe('');
    expect(noteExcerpt('Only title\n\n')).toBe('');
    expect(noteExcerpt('Headline\n' + 'a'.repeat(89) + '\nb')).toBe('a'.repeat(89) + ' ');
    const large = 'Heading\n' + 'b'.repeat(90) + '\nParagraph'.repeat(100_000);
    expect(noteExcerpt(large)).toBe('b'.repeat(90));
    expect(draftTitle(large, 'Empty')).toBe('Heading');
  });

  it('avoids reassigning only identical ordered rows without losing state-only changes', () => {
    const rows: Note[] = [
      note,
      {
        ...note,
        id: 'n2',
        conflict: {
          source_note_id: 'n1',
          source_device_id: 'device',
          source_device_name: 'test',
          source_op_id: 'op',
          reason: 'stale_edit',
          detected_at: stamp,
        },
      },
    ];
    expect(sameNoteList(rows, structuredClone(rows))).toBe(true);
    expect(sameNoteList(rows, [rows[1], rows[0]])).toBe(false);
    expect(sameNoteList(rows, [note])).toBe(false);
    const changed = structuredClone(rows);
    changed[1].conflict!.source_device_name = 'renamed';
    expect(sameNoteList(rows, changed)).toBe(false);
    for (const patch of [
      { content: 'Other' },
      { title: 'Other' },
      { sync_state: 'synced' },
      { generation: '2' },
      { deleted: true },
      { purge_state: 'pending' as const },
      { redirected_from: 'elsewhere' },
    ])
      expect(sameNoteList([note], [{ ...note, ...patch }])).toBe(false);
  });

  it('shares a formatter across a render but rechecks the system timezone next turn', async () => {
    formatTime(stamp, 'zh-CN', 'UTC', '');
    const formatter = vi.spyOn(Intl, 'DateTimeFormat');
    try {
      for (let i = 0; i < 1_000; i++) formatTime(stamp, 'en', 'system', '');
      expect(formatter).toHaveBeenCalledTimes(1);
      await Promise.resolve();
      formatTime(stamp, 'en', 'system', '');
      formatTime(stamp, 'en', 'UTC', '');
      formatTime(stamp, 'en', 'UTC', '');
      formatTime(stamp, 'zh-CN', 'UTC', '');
      expect(formatter).toHaveBeenCalledTimes(4);
    } finally {
      formatter.mockRestore();
    }
  });
});
