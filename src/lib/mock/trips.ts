// Browser-only trips over the mock library: a dozen trips with edit operations that behave like the Rust ones.
import type { TripCard, TripDetail, TripDay, TripsOverview, TripSettings, DetectSummary } from '#lib/api';
import { dayOf, mockItem, MOCK_TOTAL } from '#lib/mock/library';
import { tripState, type MockTrip } from '#lib/mock/tripstate';
import { touch } from '#lib/mock/links';

const SEEDS: [string, string[]][] = [
  ['Lisbon, Portugal', ['Lisbon', 'Sintra', 'Cascais']], ['Lake Garda', ['Riva', 'Malcesine']], ['Weekend in Berlin', ['Berlin']],
  ['Scottish Highlands', ['Fort William', 'Skye', 'Glencoe']], ['Amsterdam, Netherlands', ['Amsterdam', 'Haarlem']], ['Tyrol, Austria', ['Innsbruck', 'Seefeld']],
  ['Provence, France', ['Avignon', 'Gordes', 'Arles']], ['Copenhagen, Denmark', ['Copenhagen']], ['Portugal & Spain', ['Porto', 'Vigo', 'Santiago']],
  ['Dolomites, Italy', ['Cortina', 'Bolzano']], ['Vienna, Austria', ['Vienna']], ['Istria, Croatia', ['Rovinj', 'Pula']]
];

let nextId = 1;
const dayKey = (i: number) => dayOf(i).key;

function init() {
  if (tripState.all().length) return;
  SEEDS.forEach(([name, places], k) => {
    const from = 400 + k * 3900, len = 140 + ((k * 97) % 260);
    const members = new Set<number>();
    for (let i = from; i < Math.min(MOCK_TOTAL, from + len); i++) members.add(i);
    tripState.set({ id: nextId++, name, places, auto: k % 3 !== 0, locked: false, reviewed: k > 2, cover: from + (len >> 1), members });
  });
}

function bounds(t: MockTrip) {
  const m = [...t.members].sort((a, b) => a - b); // ascending index = newest first
  return { newest: m[0], oldest: m[m.length - 1], sorted: m };
}

function card(t: MockTrip): TripCard {
  const { newest, oldest, sorted } = bounds(t);
  let videos = 0, inferred = 0;
  const days = new Set<string>();
  for (const i of sorted) { const it = mockItem(i); if (it.kind === 'video') videos++; if (tripState.inferred(i)) inferred++; days.add(dayKey(i)); }
  return {
    id: t.id, name: t.name, startUtc: mockItem(oldest).takenAtUtc, endUtc: mockItem(newest).takenAtUtc, utcOffsetMin: 0, auto: t.auto, locked: t.locked,
    reviewed: t.reviewed, items: sorted.length, photos: sorted.length - videos, videos, dayCount: days.size, inferred, places: t.places,
    coverId: t.cover + 1, centerLat: 47, centerLon: 8
  };
}

const live = () => { init(); return tripState.all().filter((t) => t.members.size > 0); };

export async function mockTrips(): Promise<TripsOverview> {
  const trips = live().map(card).sort((a, b) => b.startUtc - a.startUtc);
  return { trips, unreviewed: trips.filter((t) => t.auto && !t.reviewed).length };
}

export async function mockTrip(id: number): Promise<TripDetail> {
  init();
  const t = tripState.get(id);
  if (!t) throw new Error('Trip not found');
  const byDay = new Map<string, number>();
  for (const i of [...t.members].sort((a, b) => b - a)) byDay.set(dayKey(i), (byDay.get(dayKey(i)) ?? 0) + 1);
  const days: TripDay[] = [...byDay].map(([date, items], k) => ({ date, items, place: t.places[Math.floor((k * t.places.length) / byDay.size)] ?? null, lat: 40 + k * 0.2, lon: -9 + k * 0.2 }));
  return { ...card(t), days };
}

const edited = (t: MockTrip) => { t.auto = false; t.reviewed = true; tripState.bump(); touch(); };

export async function mockMarkReviewed() { live().forEach((t) => (t.reviewed = true)); }
export async function mockRename(id: number, name: string) { const t = tripState.get(id)!; if (!name.trim()) throw new Error('A trip needs a name.'); t.name = name.trim(); edited(t); }
export async function mockCover(id: number, asset: number) { const t = tripState.get(id)!; t.cover = asset - 1; edited(t); }
export async function mockLock(id: number, locked: boolean) { const t = tripState.get(id)!; t.locked = locked; edited(t); }
export async function mockRemove(id: number, ids: number[]) {
  const t = tripState.get(id)!;
  ids.forEach((a) => t.members.delete(a - 1));
  if (!t.members.has(t.cover)) t.cover = bounds(t).sorted[0] ?? 0;
  edited(t);
}
export async function mockAdd(id: number, ids: number[]) {
  const t = tripState.get(id)!;
  for (const a of ids) { for (const o of tripState.all()) o.members.delete(a - 1); t.members.add(a - 1); }
  tripState.all().forEach((o) => o.members.size === 0 && tripState.delete(o.id));
  edited(t);
}
export async function mockMerge(ids: number[]) {
  if (ids.length < 2) throw new Error('Pick at least two trips to merge.');
  const ts = ids.map((i) => tripState.get(i)!).sort((a, b) => bounds(b).newest - bounds(a).newest); // earliest = largest index
  const [target, ...rest] = ts;
  for (const o of rest) { o.members.forEach((m) => target.members.add(m)); tripState.delete(o.id); }
  edited(target);
  return target.id;
}
export async function mockSplit(id: number, day: string) {
  const t = tripState.get(id)!;
  const moved = [...t.members].filter((i) => dayKey(i) >= day); // that day and later = smaller indexes
  if (!moved.length || moved.length === t.members.size) throw new Error('Pick a day inside the trip, after its first day.');
  const n: MockTrip = { id: nextId++, name: `${t.places[t.places.length - 1] ?? 'Trip'}, continued`, places: t.places.slice(-1), auto: false, locked: false, reviewed: true, cover: moved[moved.length >> 1], members: new Set(moved) };
  moved.forEach((i) => t.members.delete(i));
  tripState.set(n);
  edited(t);
  return n.id;
}
export async function mockDelete(id: number) { tripState.delete(id); tripState.bump(); touch(); }

let settings: TripSettings = { homes: [{ lat: 47.37, lon: 8.54 }], homesAuto: true, minKm: 50, gapHours: 36, homeNames: ['Zürich, Switzerland'] };
export async function mockGetSettings() { return structuredClone(settings); }
export async function mockSetSettings(s: TripSettings): Promise<DetectSummary> { settings = structuredClone(s); return { trips: live().length, newTrips: 0, homeFound: true }; }
export async function mockDetect(): Promise<DetectSummary> { return { trips: live().length, newTrips: 0, homeFound: true }; }
