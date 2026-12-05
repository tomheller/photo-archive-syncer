// Fake duplicate groups for the browser build, with the same rules as the Rust side (merge/undo/dismiss).
import type { DupGroup, DupMember, DupOverview, Tier } from '#lib/api';
import { mockItem, mockSetTrashed } from '#lib/mock/library';
import { stacks, touch } from '#lib/mock/links';

const SOURCES = ['Import · Holiday 2024', 'Alex\'s Pixel 8', 'WhatsApp — Family', 'WhatsApp — Climbing crew', 'Google Photos', 'Import · Camera roll'];
const h = (n: number) => { let x = (n + 1) * 2654435761 >>> 0; x ^= x >>> 15; x = Math.imul(x, 2246822519) >>> 0; return (x ^ (x >>> 13)) >>> 0; };

type Rec = { g: DupGroup; undo?: DupMember[] };
const recs: Rec[] = Array.from({ length: 37 }, (_, k) => {
  const tier: Tier = k < 12 ? 'exact' : k < 27 ? 'very' : 'similar';
  const copies = 2 + (h(k) % 3 === 0 ? 1 : 0) + (h(k + 99) % 11 === 0 ? 1 : 0);
  const base = 200 + k * 13;
  const full = h(k) % 2 ? 4032 : 3264;
  const members: DupMember[] = Array.from({ length: copies }, (_, m) => {
    const scale = m === 0 ? 1 : tier === 'exact' ? 1 : [0.4, 0.5, 0.75][h(k + m) % 3];
    const w = Math.round(full * scale);
    const it = mockItem(base + (tier === 'exact' ? 0 : m));
    return {
      assetId: base + m + 1, width: w, height: Math.round(w * 0.75), sizeBytes: Math.round(w * w * 0.75 * (tier === 'exact' ? 0.22 : 0.2) * (m === 0 ? 1 : 0.9)),
      isPrimary: m === 0, hasLocation: m === 0 && h(k) % 3 !== 0, favorite: h(k + m) % 9 === 0,
      takenAtUtc: it.takenAtUtc, utcOffsetMin: 0, hasThumb: false, sources: [SOURCES[(k + m * 2) % SOURCES.length]], bg: it.bg
    };
  });
  const lowest = members.slice(1).reduce((a, b) => a + b.sizeBytes, 0);
  return { g: { id: k + 1, tier, status: 'open', members, reclaimableBytes: lowest, newestTaken: members[0].takenAtUtc,
    reason: members.some((m) => m.hasLocation) ? 'Higher resolution, has location' : tier === 'exact' ? 'Imported first' : 'Higher resolution' } };
});
for (const r of recs) stacks.push({ gid: r.g.id, members: r.g.members.map((m) => m.assetId - 1), primary: r.g.members[0].assetId - 1, open: true });
const stackOf = (gid: number) => stacks.find((s) => s.gid === gid)!;
let lastScan = Date.now() / 1000 - 7200;

const open = () => recs.filter((r) => r.g.status === 'open');
const clone = <T,>(x: T): T => structuredClone(x);

export function mockDupOverview(tier?: Tier, sort: 'size' | 'date' = 'size'): DupOverview {
  const all = open().map((r) => r.g);
  const counts = { exact: 0, very: 0, similar: 0 };
  for (const g of all) counts[g.tier]++;
  let groups = all.filter((g) => !tier || g.tier === tier);
  groups = [...groups].sort(sort === 'date' ? (a, b) => b.newestTaken - a.newestTaken : (a, b) => b.reclaimableBytes - a.reclaimableBytes || a.id - b.id);
  return { counts, reclaimableBytes: all.reduce((n, g) => n + g.reclaimableBytes, 0), lastScan, groups: clone(groups) };
}
export function mockDupGroup(id: number): DupGroup {
  const r = recs.find((r) => r.g.id === id);
  if (!r) throw new Error('group not found');
  return clone(r.g);
}
export function mockDupMerge(id: number, primaryId: number) {
  const r = recs.find((r) => r.g.id === id);
  if (!r || r.g.status !== 'open') throw new Error('this group has already been resolved');
  if (!r.g.members.some((m) => m.assetId === primaryId)) throw new Error('the copy to keep is not part of this group');
  const others = r.g.members.filter((m) => m.assetId !== primaryId);
  r.g.status = 'merged';
  r.undo = clone(r.g.members);
  r.g.members.forEach((m) => (m.isPrimary = m.assetId === primaryId));
  // like the real merge: the other copies go to the trash, and the pile dissolves
  mockSetTrashed(others.map((m) => m.assetId), true);
  Object.assign(stackOf(id), { open: false, primary: primaryId - 1 });
  touch();
  return { groupId: id, copiesTrashed: others.length, bytesReclaimable: others.reduce((n, m) => n + m.sizeBytes, 0) };
}
export function mockDupDismiss(id: number) { const r = recs.find((r) => r.g.id === id); if (r) { r.g.status = 'dismissed'; stackOf(id).open = false; touch(); } }
export function mockDupMergeAllExact(): number[] {
  const ids: number[] = [];
  for (const r of open().filter((r) => r.g.tier === 'exact')) { mockDupMerge(r.g.id, r.g.members.find((m) => m.isPrimary)!.assetId); ids.push(r.g.id); }
  return ids;
}
export function mockDupUndo(ids: number[]) {
  for (const id of ids) { const r = recs.find((r) => r.g.id === id); if (r?.undo) {
      mockSetTrashed(r.g.members.filter((m) => !m.isPrimary).map((m) => m.assetId), false);
      r.g.members = r.undo; r.g.status = 'open'; r.undo = undefined;
      Object.assign(stackOf(id), { open: true, primary: r.g.members.find((m) => m.isPrimary)!.assetId - 1 }); touch();
    } }
  return ids.length;
}
export const mockDupRescan = () => { lastScan = Date.now() / 1000; };
