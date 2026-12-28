import { describe, it, expect } from 'vitest';
import { readKey } from './wakey';

const KEY = '00112233445566778899aabbccddeeff'.repeat(2);
describe('readKey', () => {
  it('accepts the key as WhatsApp shows it, in groups', () => {
    expect(readKey(KEY.toUpperCase().match(/.{4}/g)!.join(' ') + '\n')).toMatchObject({ key: KEY, ok: true });
    expect(readKey(KEY.match(/.{8}/g)!.join('-')).ok).toBe(true);
  });
  it('says what is wrong', () => {
    expect(readKey('').hint).toBe('');
    expect(readKey(KEY.slice(1)).hint).toBe('63 of 64 characters');
    expect(readKey(KEY.slice(1) + 'o')).toMatchObject({ ok: false, hint: expect.stringContaining('“o”') });
  });
});
