// What was typed as a WhatsApp backup key, checked before it is sent. Spaces, line breaks and dashes come along when copying it.
export function readKey(text: string): { key: string; ok: boolean; hint: string } {
  const key = text.replace(/[\s-]+/g, '').toLowerCase();
  const bad = key.match(/[^0-9a-f]/)?.[0];
  if (!key) return { key, ok: false, hint: '' };
  if (bad) return { key, ok: false, hint: `“${bad}” cannot be part of the key: it has only digits and the letters a to f.` };
  if (key.length !== 64) return { key, ok: false, hint: `${key.length} of 64 characters` };
  return { key, ok: true, hint: '64 characters, looks right' };
}
