// Mock trip membership, shared by the mock gallery (to filter by trip) and the mock trip operations.
// Items are mock indexes: 0 is the newest.
export type MockTrip = {
  id: number; name: string; auto: boolean; locked: boolean; reviewed: boolean; cover: number; places: string[];
  members: Set<number>;
};
const trips = new Map<number, MockTrip>();
export const tripState = {
  version: 0,
  get: (id: number) => trips.get(id),
  all: () => [...trips.values()],
  set: (t: MockTrip) => void trips.set(t.id, t),
  delete: (id: number) => void trips.delete(id),
  bump() { this.version++; },
  /** The mock has no GPS; a stable share of items stands in for "attached by date only". */
  inferred: (i: number) => ((i * 2654435761) >>> 0) % 7 === 0
};
