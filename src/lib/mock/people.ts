// Browser-only stand-in for the people backend: a few made-up people with faces drawn as colour blocks.
import type { FaceRef, FaceStats, PeopleOverview, PersonCard, PersonDetail, SimilarPerson } from '#lib/api';

type MockPerson = { id: number; name: string | null; faces: FaceRef[]; hidden: boolean };
let nextFace = 1;
const BASE = 1_560_000_000; // mid 2019
const mk = (id: number, name: string | null, n: number): MockPerson => ({
  id, name, hidden: false,
  faces: Array.from({ length: n }, (_, k) => ({ id: nextFace++, assetId: nextFace * 7, x: 0.4, y: 0.3, w: 0.2, h: 0.25, imgW: 1024, imgH: 768, takenAtUtc: BASE + ((k * 37 + id * 11) % 2400) * 86400 * 1.1, utcOffsetMin: 60 }))
});
const NAMES: [string | null, number][] = [['Nora', 520], ['Alex', 198], ['Mama', 164], ['Papa', 120], ['Jonas', 111], ['Maya', 43], ['Oma Gerti', 38], ['Lukas', 31], [null, 212], [null, 184], [null, 151], [null, 96], [null, 74], [null, 37], [null, 29], [null, 7], [null, 5], [null, 3], [null, 2], [null, 1], [null, 1]];
let people: MockPerson[] = NAMES.map(([n, c], i) => mk(i + 1, n, c));
let scanned = 480;
let pending = 120;
let consent = true;
let auto = true, paused = false;

const card = (p: MockPerson): PersonCard => ({ id: p.id, name: p.name, faces: p.faces.length, photos: p.faces.length, cover: p.faces[0] ?? null });

export function mockPeople(includeSingles: boolean): PeopleOverview {
  const live = people.filter((p) => !p.hidden && p.faces.length > 0).sort((a, b) => Number(b.name !== null) - Number(a.name !== null) || b.faces.length - a.faces.length);
  const singles = live.filter((p) => p.name === null && p.faces.length < 2).length;
  return { people: live.filter((p) => includeSingles || p.name !== null || p.faces.length >= 2).map(card), pending, scanned, singles, faces: people.reduce((n, p) => n + p.faces.length, 0), consent };
}
export function mockPerson(id: number, offset: number, limit: number): PersonDetail {
  const p = people.find((x) => x.id === id);
  if (!p) throw new Error('No such person');
  const ts = p.faces.map((f) => f.takenAtUtc);
  const years: Record<number, number> = {};
  for (const t of ts) { const y = new Date(t * 1000).getUTCFullYear(); years[y] = (years[y] ?? 0) + 1; }
  const check = p.faces.length >= 8 ? Math.round(p.faces.length * 0.04) : 0;
  return {
    ...card(p), shown: p.faces.slice(offset, offset + limit), offset,
    firstUtc: ts.length ? Math.min(...ts) : null, lastUtc: ts.length ? Math.max(...ts) : null,
    years: Object.entries(years).map(([y, c]) => ({ year: +y, photos: c })).sort((a, b) => a.year - b.year),
    toCheck: check, sure: p.faces.length - check
  };
}
export function mockSimilar(id: number): SimilarPerson[] {
  return people.filter((p) => p.id !== id && !p.hidden && p.faces.length > 1).slice(3, 6).map((p, i) => ({ ...card(p), sim: 0.5 - i * 0.07 }));
}
export const mockRename = (id: number, name: string) => { const p = people.find((x) => x.id === id); if (p) p.name = name.trim() || null; };
export const mockHide = (id: number, hidden: boolean) => { const p = people.find((x) => x.id === id); if (p) p.hidden = hidden; };
export const mockCover = (id: number, faceId: number) => { const p = people.find((x) => x.id === id); const f = p?.faces.find((x) => x.id === faceId); if (p && f) { p.faces = [f, ...p.faces.filter((x) => x !== f)]; } };
type Undo = { from: MockPerson; into: number; faceIds: number[]; intoName: string | null };
export function mockMerge(ids: number[], into: number): Undo[] {
  const t = people.find((x) => x.id === into);
  const out: Undo[] = [];
  if (!t) return out;
  for (const id of ids.filter((i) => i !== into)) {
    const p = people.find((x) => x.id === id);
    if (!p) continue;
    out.push({ from: { ...p, faces: [...p.faces] }, into, faceIds: p.faces.map((f) => f.id), intoName: t.name });
    t.faces.push(...p.faces);
    t.name ??= p.name;
    people = people.filter((x) => x !== p);
  }
  return out;
}
export function mockUnmerge(undo: Undo[]) {
  for (const u of undo) {
    const t = people.find((x) => x.id === u.into);
    if (!t) continue;
    t.faces = t.faces.filter((f) => !u.faceIds.includes(f.id));
    t.name = u.intoName;
    people.push(u.from);
  }
}
export function mockSplit(faceIds: number[]) {
  const moved: FaceRef[] = [];
  for (const p of people) { moved.push(...p.faces.filter((f) => faceIds.includes(f.id))); p.faces = p.faces.filter((f) => !faceIds.includes(f.id)); }
  const id = Math.max(...people.map((p) => p.id)) + 1;
  people.push({ id, name: null, faces: moved, hidden: false });
  return id;
}
export function mockMove(faceIds: number[], to: number) {
  const dest = people.find((p) => p.id === to);
  if (!dest) return;
  const moved: FaceRef[] = [];
  for (const p of people) { moved.push(...p.faces.filter((f) => faceIds.includes(f.id))); p.faces = p.faces.filter((f) => !faceIds.includes(f.id)); }
  dest.faces.push(...moved);
  people = people.filter((p) => p.name !== null || p.faces.length > 0);
}
export function mockScan() { consent = true; scanned += pending; pending = 0; }
export const mockStats = (): FaceStats => ({ faces: people.reduce((n, p) => n + p.faces.length, 0), people: people.length, bytes: 38_000_000, auto, paused });
export const mockOption = (k: 'auto' | 'paused', v: boolean) => { if (k === 'auto') auto = v; else paused = v; };
export function mockDeleteAll() { people = []; scanned = 0; pending = 480; consent = false; }
