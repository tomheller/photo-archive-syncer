// Deterministic fake library for the browser (npm run dev) so the grid can be built and benchmarked at 50k items.
import type { Item, Section, Granularity } from '#lib/api';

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

export function mockSections(g: Granularity): Section[] {
  const len = g === 'year' ? 4 : g === 'month' ? 7 : 10;
  const out: Section[] = [];
  for (const d of days) {
    const key = d.key.slice(0, len);
    const last = out[out.length - 1];
    const videos = Math.round(d.count * 0.06);
    if (last && last.key === key) { last.photos += d.count - videos; last.videos += videos; }
    else out.push({ key, photos: d.count - videos, videos, offsetIndex: d.start });
  }
  return out;
}

function dayOf(i: number): Day {
  let lo = 0, hi = days.length - 1;
  while (lo < hi) { const mid = (lo + hi + 1) >> 1; if (days[mid].start <= i) lo = mid; else hi = mid - 1; }
  return days[lo];
}

export function mockItem(i: number): Item {
  const h = hash(i), hue = h % 360, d = dayOf(i);
  const a = `hsl(${hue} 30% ${20 + (h >> 8) % 26}%)`, b = `hsl(${(hue + 35) % 360} 38% ${40 + (h >> 12) % 28}%)`, c = `hsl(${(hue + 190) % 360} 28% ${10 + (h >> 16) % 16}%)`;
  const bg = [`linear-gradient(180deg,${b},${a} 55%,${c} 55%)`, `linear-gradient(135deg,${b},${a} 50%,${c} 50%)`,
    `radial-gradient(circle at 32% 36%,${b},${a} 42%,${c})`, `linear-gradient(200deg,${a},${b} 46%,${c} 46%,${a})`][i % 4];
  const video = h % 17 === 0;
  return { id: i + 1, kind: video ? 'video' : 'photo', favorite: h % 23 === 0, hasThumb: false, width: 4032, height: 3024,
    durationMs: video ? 8000 + (h % 50000) : null, takenAtUtc: d.midnight + 9 * 3600 + (i - d.start) * 600, utcOffsetMin: 0, bg };
}

export function mockItems(offset: number, limit: number): Item[] {
  const out: Item[] = [];
  for (let i = offset; i < Math.min(N, offset + limit); i++) out.push(mockItem(i));
  return out;
}
