// Browser-only stand-in for the people backend: a few made-up people with faces drawn as colour blocks.
import type { FaceRef, PeopleOverview, PersonCard, PersonDetail } from '#lib/api';

type MockPerson = { id: number; name: string | null; faces: FaceRef[]; hidden: boolean };
let nextFace = 1;
const mk = (id: number, name: string | null, n: number): MockPerson => ({
  id, name, hidden: false,
  faces: Array.from({ length: n }, () => ({ id: nextFace++, assetId: nextFace * 7, x: 0.4, y: 0.3, w: 0.2, h: 0.25, imgW: 1024, imgH: 768 }))
});
let people: MockPerson[] = [mk(1, 'Katharina', 41), mk(2, 'Jakob', 33), mk(3, 'Nora', 52), mk(4, null, 12), mk(5, null, 7), mk(6, null, 3), mk(7, null, 2), mk(8, null, 1), mk(9, null, 1)];
let scanned = 480;
let pending = 120;

const card = (p: MockPerson): PersonCard => ({ id: p.id, name: p.name, faces: p.faces.length, photos: p.faces.length, cover: p.faces[0] ?? null });

export function mockPeople(includeSingles: boolean): PeopleOverview {
  const live = people.filter((p) => !p.hidden && p.faces.length > 0).sort((a, b) => Number(b.name !== null) - Number(a.name !== null) || b.faces.length - a.faces.length);
  const singles = live.filter((p) => p.name === null && p.faces.length < 2).length;
  return { people: live.filter((p) => includeSingles || p.name !== null || p.faces.length >= 2).map(card), pending, scanned, singles };
}
export function mockPerson(id: number, limit: number): PersonDetail {
  const p = people.find((x) => x.id === id);
  if (!p) throw new Error('No such person');
  return { ...card(p), shown: p.faces.slice(0, limit) };
}
export const mockCover = (id: number, faceId: number) => { const p = people.find((x) => x.id === id); const f = p?.faces.find((x) => x.id === faceId); if (p && f) { p.faces = [f, ...p.faces.filter((x) => x !== f)]; } };
export const mockRename = (id: number, name: string) => { const p = people.find((x) => x.id === id); if (p) p.name = name.trim() || null; };
export const mockHide = (id: number, hidden: boolean) => { const p = people.find((x) => x.id === id); if (p) p.hidden = hidden; };
export function mockMerge(ids: number[], into: number) {
  const t = people.find((x) => x.id === into);
  if (!t) return;
  for (const id of ids.filter((i) => i !== into)) {
    const p = people.find((x) => x.id === id);
    if (!p) continue;
    t.faces.push(...p.faces);
    t.name ??= p.name;
    people = people.filter((x) => x !== p);
  }
}
export function mockSplit(faceIds: number[]) {
  const moved: FaceRef[] = [];
  for (const p of people) { moved.push(...p.faces.filter((f) => faceIds.includes(f.id))); p.faces = p.faces.filter((f) => !faceIds.includes(f.id)); }
  const id = Math.max(...people.map((p) => p.id)) + 1;
  people.push({ id, name: null, faces: moved, hidden: false });
  return id;
}
export function mockScan() { scanned += pending; pending = 0; }
