import type { Granularity } from '#lib/api';

const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];
const DAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];
const n = (v: number) => v.toLocaleString('en');

/** Section heading, human-first: "2024" · "September 2024" · "Saturday, 14 September 2024". */
export function sectionLabel(key: string, g: Granularity): string {
  const [y, m = 1, d = 1] = key.split('-').map(Number);
  if (g === 'year') return String(y);
  if (g === 'month') return `${MONTHS[m - 1]} ${y}`;
  const dow = DAYS[new Date(Date.UTC(y, m - 1, d)).getUTCDay()];
  return `${dow}, ${d} ${MONTHS[m - 1]} ${y}`;
}

/** Short scrubber label: "Aug 2023" (or just the year for year view). */
export function shortLabel(key: string, g: Granularity): string {
  const [y, m = 1] = key.split('-').map(Number);
  return g === 'year' ? String(y) : `${MONTHS[m - 1].slice(0, 3)} ${y}`;
}

export const countLabel = (photos: number, videos: number) =>
  `${n(photos)} ${photos === 1 ? 'photo' : 'photos'}${videos ? ` · ${n(videos)} ${videos === 1 ? 'video' : 'videos'}` : ''}`;

export function fmtBytes(b: number): string {
  if (b < 1024) return `${b} B`;
  const u = ['KB', 'MB', 'GB', 'TB'];
  let v = b / 1024, i = 0;
  while (v >= 1024 && i < u.length - 1) { v /= 1024; i++; }
  return `${v < 10 ? v.toFixed(1) : Math.round(v)} ${u[i]}`;
}

export function fmtDuration(ms: number | null): string {
  const s = Math.round((ms ?? 0) / 1000);
  const two = (v: number) => String(v).padStart(2, '0'), h = Math.floor(s / 3600);
  return h ? `${h}:${two(Math.floor((s % 3600) / 60))}:${two(s % 60)}` : `${Math.floor(s / 60)}:${two(s % 60)}`;
}

/** Local capture time: UTC + the offset recorded at capture, so it reads as the photographer saw it. */
export function fmtDateTime(utc: number, offsetMin: number): { date: string; time: string } {
  const d = new Date((utc + offsetMin * 60) * 1000);
  const date = `${DAYS[d.getUTCDay()]}, ${d.getUTCDate()} ${MONTHS[d.getUTCMonth()]} ${d.getUTCFullYear()}`;
  const time = `${String(d.getUTCHours()).padStart(2, '0')}:${String(d.getUTCMinutes()).padStart(2, '0')}`;
  return { date, time };
}

export const DATE_SOURCE: Record<string, string> = {
  exif: 'from photo data', video_meta: 'from video data', filename: 'from file name', mtime: 'from file date', manual: 'set by you'
};

const MON = MONTHS.map((m) => m.slice(0, 3));
const parts = (utc: number, off: number) => { const d = new Date((utc + off * 60) * 1000); return { y: d.getUTCFullYear(), m: d.getUTCMonth(), d: d.getUTCDate() }; };

/** "4–9 Mar 2024" · "28 Feb – 3 Mar 2024" · "28 Dec 2023 – 3 Jan 2024" · "4 Mar 2024". */
export function dateRange(startUtc: number, endUtc: number, off = 0): string {
  const a = parts(startUtc, off), b = parts(endUtc, off);
  if (a.y === b.y && a.m === b.m) return a.d === b.d ? `${a.d} ${MON[a.m]} ${a.y}` : `${a.d}–${b.d} ${MON[a.m]} ${a.y}`;
  if (a.y === b.y) return `${a.d} ${MON[a.m]} – ${b.d} ${MON[b.m]} ${a.y}`;
  return `${a.d} ${MON[a.m]} ${a.y} – ${b.d} ${MON[b.m]} ${b.y}`;
}

/** Trip day heading: "Day 2 · Tue 5 Mar · Sintra". `first` is the trip's first local day, YYYY-MM-DD. */
export function tripDayLabel(key: string, first: string, place?: string | null): string {
  // Not a calendar day (e.g. the undated group): show it as it is rather than failing.
  if (!/^\d{4}-\d{2}-\d{2}$/.test(key)) return key || 'No date';
  if (!/^\d{4}-\d{2}-\d{2}$/.test(first)) first = key;
  const t = (k: string) => { const [y, m, d] = k.split('-').map(Number); return Date.UTC(y, m - 1, d); };
  const n = Math.round((t(key) - t(first)) / 86_400_000) + 1;
  const [y, m, d] = key.split('-').map(Number);
  const dow = DAYS[new Date(Date.UTC(y, m - 1, d)).getUTCDay()].slice(0, 3);
  return `Day ${n} · ${dow} ${d} ${MON[m - 1]}${place ? ` · ${place}` : ''}`;
}

/** "Sent by Alex", "Received by Nora"; without an owner, "Sent by me" / "Received". */
export function waLabel(w: { direction: 'sent' | 'received'; owner?: string | null }): string {
  return w.direction === 'sent' ? `Sent by ${w.owner ?? 'me'}` : w.owner ? `Received by ${w.owner}` : 'Received';
}
export function waLabels(ws: { direction: 'sent' | 'received'; owner?: string | null }[] | undefined): string {
  return (ws ?? []).map(waLabel).join(' · ');
}
