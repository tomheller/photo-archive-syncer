// One entry point for chats: Rust commands in the desktop app, a mutable mock in the browser.
import * as api from '#lib/api';
import * as mock from '#lib/mock/chats';
import { inTauri } from '#lib/api';

export const chats = {
  setHidden: async (id: number, hidden: boolean) => { if (inTauri) return api.chatSetHidden(id, hidden); },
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
  keySave: (sourceId: number | null, key: string, keep: boolean) => (inTauri ? api.waKeySave(sourceId, key, keep) : mock.mockKeySave(sourceId, keep)),
  keyTry: (sourceId: number | null, k: { key?: string; reference?: string }) => (inTauri ? api.waKeyTry(sourceId, k) : sourceId === null ? mock.mockKeyVerify(0) : k.reference ? mock.mockKeyTest(k.reference) : mock.mockKeyVerify(sourceId)),
  keyVerify: (sourceId: number) => (inTauri ? api.waKeyVerify(sourceId) : mock.mockKeyVerify(sourceId)),
  keyForget: (sourceId: number | null) => (inTauri ? api.waKeyForget(sourceId) : mock.mockKeyForget(sourceId)),
  keyTest: (sourceId: number | null, reference: string) => (inTauri ? api.waKeyTest(sourceId, reference) : mock.mockKeyTest(reference))
};
