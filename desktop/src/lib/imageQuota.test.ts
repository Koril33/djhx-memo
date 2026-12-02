import { describe, expect, it } from 'vitest';
import { imageQuota } from './imageQuota';
import { generatedImageBlob } from './webkitPaste';

describe('image quota', () => {
  it('reports unknown rather than zero or full for invalid measurements', () => {
    for (const [used, limit] of [
      [0, 0],
      [-1, 42],
      [1, Infinity],
      [Number.MAX_SAFE_INTEGER + 1, 1],
    ])
      expect(imageQuota(used, limit)).toBeNull();
  });
  it('uses actual bytes at the warning and full thresholds', () => {
    const limit = 31457280;
    expect(imageQuota(25165823, limit)?.warning).toBe(false);
    expect(imageQuota(25165824, limit)?.warning).toBe(true);
    expect(imageQuota(limit - 1, limit)).toMatchObject({
      used: '< 31.5 MB',
      limit: '31.5 MB',
      full: false,
    });
    expect(imageQuota(32000000, limit)).toMatchObject({ used: '32.0 MB', full: true });
  });
});

it('accepts only one browser-generated, same-origin blob image shape', () => {
  const origin = 'tauri://localhost',
    id = '12345678-abcd-1234-abcd-1234567890ab',
    ok = `<img src="blob:${origin}/${id}">`;
  expect(generatedImageBlob(ok, origin)).toBe(`blob:${origin}/${id}`);
  for (const rejected of [
    ok + ok,
    ok.replace('tauri:', 'https:'),
    ok.replace('blob:', 'data:'),
    ok.replace('localhost', 'localhost.evil'),
    ok.replace('<img', '<img alt="x"'),
    ok.replace(id, '../file'),
  ])
    expect(generatedImageBlob(rejected, origin)).toBeNull();
});
