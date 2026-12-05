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
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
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
