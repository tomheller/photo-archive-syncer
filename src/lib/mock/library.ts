// Deterministic fake library for the browser (npm run dev) so the grid can be built and benchmarked at 50k items.
import type { Item, Section, Granularity, Filter } from '#lib/api';
import { stacks, links } from '#lib/mock/links';
import { tripState } from '#lib/mock/tripstate';
import { chatState } from '#lib/mock/chatstate';

const N = 50_000;
const hash = (i: number) => { let h = (i + 1) * 2654435761 >>> 0; h ^= h >>> 15; h = Math.imul(h, 2246822519) >>> 0; return (h ^ (h >>> 13)) >>> 0; };

type Day = { key: string; start: number; count: number; midnight: number };
const days: Day[] = (() => {
  const out: Day[] = [];
  let t = Date.UTC(2025, 10, 30), start = 0;
  while (start < N) {
    const count = Math.min(N - start, 1 + (hash(out.length) % 40));
    out.push({ key: new Date(t).toISOString().slice(0, 10), start, count, midnight: t / 1000 });
    start += count;
    t -= 86400_000 * (1 + (hash(out.length + 7) % 3)); // gaps between shooting days
  }
  return out;
})();

export const MOCK_TOTAL = N;

// Mutable state so favorites and trash behave in the browser exactly like the real backend.
const favs = new Set<number>(Array.from({ length: N }, (_, i) => i).filter((i) => hash(i) % 23 === 0));
const trashed = new Map<number, number>(); // mock index -> trashed_at
const SIZE = 4_200_000;
let orderKey = '';
let order: number[] = [];

function isVideo(i: number) { return hash(i) % 17 === 0; }

/** Mock indexes matching the filter, newest first (= ascending index, the list is generated newest-first). */
function matching(f: Filter): number[] {
  const key = JSON.stringify([f, favs.size, trashed.size, links.version, f.tripId !== undefined ? tripState.version : 0, chatState.version]);
  if (key === orderKey) return order;
  // Other copies of an open duplicate group fold into the stack, while its recommended copy is still around.
  const folded = new Set<number>();
  if (f.stackDuplicates && !f.trashed) for (const st of stacks) if (st.open && !trashed.has(st.primary)) for (const m of st.members) if (m !== st.primary) folded.add(m);
  const out: number[] = [];
  const trip = f.tripId !== undefined ? tripState.get(f.tripId) : undefined;
  if (f.tripId !== undefined && !trip) return (orderKey = key, order = out);
  for (let i = 0; i < N; i++) {
    if (folded.has(i)) continue;
    if (trip && (!trip.members.has(i) || (f.hideInferred && tripState.inferred(i)))) continue;
    if (!!f.trashed !== trashed.has(i)) continue;
    if (f.favoritesOnly && !favs.has(i)) continue;
    if (f.hideWhatsapp && chatState.isWa(i)) continue;
    if (f.direction || f.phoneId !== undefined) {
      const hit = chatState.waDirs(i).some((w) => (!f.direction || w.direction === f.direction) && (f.phoneId === undefined || chatState.owners[f.phoneId] === w.owner));
      if (!hit) continue;
    }
    if (f.personId !== undefined && (i + f.personId) % (f.personId + 2) !== 0) continue; // made-up: each mock person is in a different slice
    if (f.chatId !== undefined && chatState.chatOf(i) !== f.chatId) continue;
    if (f.unsorted && !(chatState.isWa(i) && chatState.chatOf(i) === null)) continue;
    if (f.kind && (f.kind === 'video') !== isVideo(i)) continue;
    if (f.hasLocation) continue; // the mock has no GPS
    out.push(i);
  }
  if (trip) out.reverse(); // a trip reads oldest first
  orderKey = key; order = out;
  return out;
}

export function mockSections(g: Granularity, f: Filter = {}): Section[] {
  const len = g === 'year' ? 4 : g === 'month' ? 7 : 10;
  const list = matching(f);
  const out: Section[] = [];
  for (let pos = 0; pos < list.length; pos++) {
    const i = list[pos], key = dayOf(i).key.slice(0, len);
    let last = out[out.length - 1];
    if (!last || last.key !== key) { last = { key, photos: 0, videos: 0, offsetIndex: pos }; out.push(last); }
    if (isVideo(i)) last.videos++; else last.photos++;
  }
  return out;
}

export function dayOf(i: number): Day {
  let lo = 0, hi = days.length - 1;
  while (lo < hi) { const mid = (lo + hi + 1) >> 1; if (days[mid].start <= i) lo = mid; else hi = mid - 1; }
  return days[lo];
}

function chatNameOf(i: number): string | null {
  const c = chatState.chatOf(i);
  const chat = c === null ? undefined : chatState.get(c);
  return chat ? (chat.alias ?? chat.name) : null;
}

export function mockItem(i: number): Item {
  const h = hash(i), hue = h % 360, d = dayOf(i);
  const a = `hsl(${hue} 30% ${20 + (h >> 8) % 26}%)`, b = `hsl(${(hue + 35) % 360} 38% ${40 + (h >> 12) % 28}%)`, c = `hsl(${(hue + 190) % 360} 28% ${10 + (h >> 16) % 16}%)`;
  const bg = [`linear-gradient(180deg,${b},${a} 55%,${c} 55%)`, `linear-gradient(135deg,${b},${a} 50%,${c} 50%)`,
    `radial-gradient(circle at 32% 36%,${b},${a} 42%,${c})`, `linear-gradient(200deg,${a},${b} 46%,${c} 46%,${a})`][i % 4];
  const video = isVideo(i);
  return { id: i + 1, kind: video ? 'video' : 'photo', favorite: favs.has(i), hasThumb: false, width: 4032, height: 3024,
    durationMs: video ? 8000 + (h % 50000) : null, takenAtUtc: d.midnight + 9 * 3600 + (i - d.start) * 600, utcOffsetMin: 0, bg, inferred: tripState.inferred(i), whatsapp: chatState.isWa(i), chat: chatNameOf(i), waDirs: chatState.waDirs(i) };
}

export function mockItems(offset: number, limit: number, f: Filter = {}): Item[] {
  return matching(f).slice(offset, offset + limit).map((i) => {
    const it = mockItem(i);
    if (f.tripId === undefined) it.inferred = false;
    const st = f.stackDuplicates && !f.trashed ? stacks.find((s) => s.open && s.primary === i) : undefined;
    const live = st ? st.members.filter((m) => !trashed.has(m)).length : 0;
    if (st && live >= 2) { it.stackId = st.gid; it.stackCount = live; }
    return it;
  });
}

export const mockCount = (f: Filter = {}) => matching(f).length;
export function mockSetFavorite(ids: number[], v: boolean) { for (const id of ids) v ? favs.add(id - 1) : favs.delete(id - 1); }
export function mockSetTrashed(ids: number[], v: boolean) { for (const id of ids) v ? trashed.set(id - 1, Date.now()) : trashed.delete(id - 1); }
export function mockDelete(ids: number[]) { const n = ids.filter((id) => trashed.delete(id - 1)).length; return { count: n, bytes: n * SIZE }; }
export function mockTrashStats(ids?: number[]) {
  const n = ids ? ids.filter((id) => trashed.has(id - 1)).length : trashed.size;
  return { count: n, bytes: n * SIZE };
}
