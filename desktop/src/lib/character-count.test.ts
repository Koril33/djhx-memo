import { expect, it } from 'vitest';
import { characterCount } from './character-count';

it('counts the same units as the editor status bar without a character array', () => {
  for (const text of ['', '一二三 \t\n', '👩‍💻🇨🇳\n🌊', '\ud800!\udc00', 'cafe\u0301', '👍🏿👍🏿']) {
    expect(characterCount(text)).toBe([...text].length);
  }
  expect(characterCount('测'.repeat(349000) + '🪴')).toBe(349001);
});
