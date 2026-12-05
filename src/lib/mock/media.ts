// Placeholder media so the UI can be built before the Rust ingest exists (M1/M2).
export type MockTile = { id: number; bg?: string; src?: string; fav: boolean; wa: boolean; vid: boolean; dur: string };
export type MockSection = { key: string; label: string; count: string; tiles: MockTile[] };

function rng(seed: number) {
  let s = seed;
  return () => (s = (s * 16807) % 2147483647) / 2147483647;
}

export function makeTiles(n: number, seed: number): MockTile[] {
  const r = rng(seed);
  return Array.from({ length: n }, (_, i) => {
    const h = Math.floor(r() * 360);
    const a = `hsl(${h} 30% ${Math.floor(20 + r() * 28)}%)`;
    const b = `hsl(${(h + 35) % 360} 38% ${Math.floor(40 + r() * 30)}%)`;
    const c = `hsl(${(h + 190) % 360} 28% ${Math.floor(10 + r() * 18)}%)`;
    const bg = [
      `linear-gradient(180deg,${b},${a} 55%,${c} 55%)`,
      `linear-gradient(135deg,${b},${a} 50%,${c} 50%)`,
      `radial-gradient(circle at 32% 36%,${b},${a} 42%,${c})`,
      `linear-gradient(200deg,${a},${b} 46%,${c} 46%,${a})`
    ][i % 4];
    return { id: seed * 1000 + i, bg, fav: r() < 0.06, wa: r() < 0.14, vid: r() < 0.06, dur: `0:${10 + Math.floor(r() * 49)}` };
  });
}

const MONTHS = ['November 2024', 'October 2024', 'September 2024', 'August 2024', 'July 2024', 'June 2024'];
export const mockSections = (): MockSection[] =>
  MONTHS.map((label, i) => ({
    key: label,
    label,
    count: `${[312, 486, 1204, 640, 275, 398][i].toLocaleString('en')} photos · ${[14, 9, 38, 21, 5, 12][i]} videos`,
    tiles: makeTiles(40 + i * 8, 3 + i * 7)
  }));
