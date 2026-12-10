// One entry point for chats: Rust commands in the desktop app, a mutable mock in the browser.
import * as api from '#lib/api';
import * as mock from '#lib/mock/chats';
import { inTauri } from '#lib/api';

// Browser preview only: a PIN kept in memory.
const demo = { pin: null as string | null, unlocked: false, locked: new Set<number>() };
const bad = () => { throw new Error('That PIN is not right.'); };

export const chats = {
  pinStatus: async (): Promise<api.PinStatus> => (inTauri ? api.pinStatus() : { set: demo.pin !== null, unlocked: demo.unlocked, protectedChats: demo.locked.size }),
  pinSet: async (pin: string, current: string | null) => { if (inTauri) return api.pinSet(pin, current); if (pin.length < 4) throw new Error('The PIN needs 4 to 32 characters.'); if (demo.pin !== null && current !== demo.pin) bad(); demo.pin = pin; },
  pinClear: async (current: string) => { if (inTauri) return api.pinClear(current); if (current !== demo.pin) bad(); demo.pin = null; demo.locked.clear(); demo.unlocked = false; },
  pinUnlock: async (pin: string) => { if (inTauri) return api.pinUnlock(pin); if (pin !== demo.pin) bad(); demo.unlocked = true; },
  pinLock: async () => { if (inTauri) return api.pinLock(); demo.unlocked = false; },
  setProtected: async (id: number, on: boolean) => { if (inTauri) return api.chatSetProtected(id, on); if (on && demo.pin === null) throw new Error('Set a PIN in Settings first.'); if (on) { demo.locked.add(id); demo.unlocked = false; } else demo.locked.delete(id); },
  overview: () => (inTauri ? api.chatsOverview() : mock.mockChats()),
  get: (id: number) => (inTauri ? api.chatGet(id) : mock.mockChat(id)),
  create: (name: string, isGroup = false) => (inTauri ? api.chatCreate(name, isGroup) : mock.mockCreate(name, isGroup)),
  setAlias: (id: number, alias: string) => (inTauri ? api.chatSetAlias(id, alias) : mock.mockAlias(id, alias)),
  assign: (ids: number[], chat: number) => (inTauri ? api.chatsAssign(ids, chat) : mock.mockAssign(ids, chat)),
  unassign: (ids: number[]) => (inTauri ? api.chatsUnassign(ids) : mock.mockUnassign(ids)),
  merge: (ids: number[]) => (inTauri ? api.chatsMerge(ids) : mock.mockMerge(ids)),
  remove: (id: number) => (inTauri ? api.chatDelete(id) : mock.mockDelete(id)),
  resolve: (sourceId: number | null, backupPath: string, contactsPath: string | null) => (inTauri ? api.chatsResolveBackup(sourceId, backupPath, contactsPath) : mock.mockResolve()),
  keyGet: (sourceId: number | null) => (inTauri ? api.waKeyGet(sourceId) : mock.mockKeyGet(sourceId)),
  keySet: (sourceId: number | null, reference: string, remember: boolean) => (inTauri ? api.waKeySet(sourceId, reference, remember) : mock.mockKeySet(sourceId, reference, remember)),
  keyForget: (sourceId: number | null) => (inTauri ? api.waKeyForget(sourceId) : mock.mockKeyForget(sourceId)),
  keyTest: (sourceId: number | null, reference: string) => (inTauri ? api.waKeyTest(sourceId, reference) : mock.mockKeyTest(reference))
};
