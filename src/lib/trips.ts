// One entry point for trips: the Rust commands in the desktop app, a mutable mock in the browser.
import * as api from '#lib/api';
import * as mock from '#lib/mock/trips';
import { inTauri } from '#lib/api';

export const trips = {
  list: () => (inTauri ? api.tripsList() : mock.mockTrips()),
  get: (id: number) => (inTauri ? api.tripGet(id) : mock.mockTrip(id)),
  detect: () => (inTauri ? api.tripsDetect() : mock.mockDetect()),
  markReviewed: () => (inTauri ? api.tripsMarkReviewed() : mock.mockMarkReviewed()),
  rename: (id: number, name: string) => (inTauri ? api.tripRename(id, name) : mock.mockRename(id, name)),
  setCover: (id: number, asset: number) => (inTauri ? api.tripSetCover(id, asset) : mock.mockCover(id, asset)),
  setLocked: (id: number, v: boolean) => (inTauri ? api.tripSetLocked(id, v) : mock.mockLock(id, v)),
  removeItems: (id: number, ids: number[]) => (inTauri ? api.tripRemoveItems(id, ids) : mock.mockRemove(id, ids)),
  addItems: (id: number, ids: number[]) => (inTauri ? api.tripAddItems(id, ids) : mock.mockAdd(id, ids)),
  merge: (ids: number[]) => (inTauri ? api.tripsMerge(ids) : mock.mockMerge(ids)),
  split: (id: number, day: string) => (inTauri ? api.tripSplit(id, day) : mock.mockSplit(id, day)),
  remove: (id: number) => (inTauri ? api.tripDelete(id) : mock.mockDelete(id)),
  getSettings: () => (inTauri ? api.tripsGetSettings() : mock.mockGetSettings()),
  setSettings: (s: api.TripSettings) => (inTauri ? api.tripsSetSettings(s) : mock.mockSetSettings(s))
};
