import type { ChatCard, ChatsOverview, ResolveSummary } from '#lib/api';
import { chatState } from '#lib/mock/chatstate';
import { dayOf, mockItem, MOCK_TOTAL } from '#lib/mock/library';

const all = (() => { const out: number[] = []; for (let i = 0; i < MOCK_TOTAL; i++) if (chatState.isWa(i)) out.push(i); return out; })();

function card(id: number): ChatCard {
  const c = chatState.get(id)!;
  const items = all.filter((i) => chatState.chatOf(i) === id);
  const cover = items.find((i) => mockItem(i).kind === 'photo');
  return { id, name: c.alias ?? c.name, alias: c.alias, isGroup: c.isGroup, items: items.length, latestUtc: items.length ? mockItem(items[0]).takenAtUtc : null, coverId: cover === undefined ? null : cover + 1, phones: c.phones };
}

export async function mockChats(): Promise<ChatsOverview> {
  const chats = chatState.chats().map((c) => card(c.id)).sort((a, b) => (b.latestUtc ?? 0) - (a.latestUtc ?? 0));
  const unsorted = all.filter((i) => chatState.chatOf(i) === null);
  return { chats, unsorted: { items: unsorted.length, covers: unsorted.filter((i) => mockItem(i).kind === 'photo').slice(0, 4).map((i) => i + 1) }, whatsappItems: all.length };
}
export async function mockChat(id: number) { if (!chatState.get(id)) throw new Error('Chat not found.'); return card(id); }
export async function mockCreate(name: string, isGroup: boolean) { if (!name.trim()) throw new Error('Give the chat a short name.'); return chatState.create(name.trim(), isGroup); }
export async function mockAlias(id: number, alias: string) { const c = chatState.get(id); if (c) { c.alias = alias.trim() || null; chatState.bump(); } }
export async function mockAssign(ids: number[], chat: number) { const n = ids.filter((id) => chatState.isWa(id - 1)).length; chatState.assign(ids.map((i) => i - 1), chat); return n; }
export async function mockUnassign(ids: number[]) { chatState.assign(ids.map((i) => i - 1), null); return ids.length; }
export async function mockMerge(ids: number[]) {
  if (ids.length < 2) throw new Error('Pick at least two chats to merge.');
  const [target, ...rest] = ids;
  for (const i of all) { const c = chatState.chatOf(i); if (c !== null && rest.includes(c)) chatState.assign([i], target); }
  rest.forEach((r) => chatState.delete(r));
  return target;
}
export async function mockDelete(id: number) { for (const i of all) if (chatState.chatOf(i) === id) chatState.assign([i], null); chatState.delete(id); }
export async function mockResolve(): Promise<ResolveSummary> { return { matched: 412, matchedByName: 9, ambiguous: 3, stillUnsorted: 38, chatsCreated: 2, backupModified: Math.floor(Date.now() / 1000) - 3 * 86400 }; }
void dayOf;
