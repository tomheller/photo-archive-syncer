// What the Clean-up page offers, and the total for the sidebar badge.
import { inTauri, cleanupOverview, type CleanupKind } from '#lib/api';

const mock = (): CleanupKind[] => [
  { kind: 'screenshots', count: 28, bytes: 41_000_000, sample: [] },
  { kind: 'memes', count: 36, bytes: 12_000_000, sample: [] },
  { kind: 'animated', count: 4, bytes: 9_000_000, sample: [] },
  { kind: 'black', count: 8, bytes: 3_000_000, sample: [] },
  { kind: 'small', count: 17, bytes: 1_000_000, sample: [] }
];

class Cleanup {
  kinds = $state.raw<CleanupKind[]>([]);
  get total() { return this.kinds.reduce((n, k) => n + k.count, 0); }
  async load() { this.kinds = inTauri ? await cleanupOverview() : mock(); }
}
export const cleanup = new Cleanup();
