// Pure layout math for the virtual grid. Sections are laid out top to bottom: [header][rows of tiles].
// Everything here is O(log sections) per lookup so scrolling 100k items stays cheap.

export type SectionSummary = { key: string; photos: number; videos: number; offsetIndex: number };

export type LaidSection = {
  key: string;
  index: number;
  start: number; // first item index (newest-first list)
  count: number;
  top: number; // y of the header's top edge
  gridTop: number; // y of the first tile row
  bottom: number; // y just past the last row
};

export type Layout = {
  cols: number;
  tile: number; // tile edge in px
  gap: number;
  headerH: number;
  sections: LaidSection[];
  total: number; // item count
  height: number; // content height in px
};

export function buildLayout(sections: SectionSummary[], width: number, cols: number, headerH: number, gap = 2): Layout {
  cols = Math.max(1, Math.floor(cols));
  const tile = Math.max(1, (width - gap * (cols - 1)) / cols);
  let y = 0;
  let total = 0;
  const out: LaidSection[] = sections.map((s, index) => {
    const count = s.photos + s.videos;
    const rows = Math.ceil(count / cols);
    const top = y;
    const gridTop = top + headerH;
    const bottom = gridTop + rows * (tile + gap) - (rows ? gap : 0) + (rows ? 8 : 0); // 8px breathing room below a section
    y = bottom;
    total += count;
    return { key: s.key, index, start: s.offsetIndex, count, top, gridTop, bottom };
  });
  return { cols, tile, gap, headerH, sections: out, total, height: y };
}

/** Index of the section containing y (clamped). */
export function sectionAt(l: Layout, y: number): number {
  const s = l.sections;
  if (!s.length) return -1;
  let lo = 0, hi = s.length - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (s[mid].top <= y) lo = mid;
    else hi = mid - 1;
  }
  return lo;
}

/** Section containing item `index`. */
export function sectionOfItem(l: Layout, index: number): number {
  const s = l.sections;
  if (!s.length) return -1;
  let lo = 0, hi = s.length - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (s[mid].start <= index) lo = mid;
    else hi = mid - 1;
  }
  return lo;
}

export function itemRect(l: Layout, index: number): { x: number; y: number; size: number } | null {
  const si = sectionOfItem(l, index);
  if (si < 0) return null;
  const sec = l.sections[si];
  const local = index - sec.start;
  if (local < 0 || local >= sec.count) return null;
  const row = Math.floor(local / l.cols), col = local % l.cols;
  return { x: col * (l.tile + l.gap), y: sec.gridTop + row * (l.tile + l.gap), size: l.tile };
}

/** Item indices whose tiles intersect [y0, y1]. Returned as per-section contiguous runs. */
export function visibleRuns(l: Layout, y0: number, y1: number): { section: number; from: number; to: number }[] {
  const runs: { section: number; from: number; to: number }[] = [];
  if (!l.sections.length) return runs;
  const step = l.tile + l.gap;
  for (let si = sectionAt(l, y0); si < l.sections.length; si++) {
    const sec = l.sections[si];
    if (sec.top > y1) break;
    if (sec.count === 0 || sec.bottom < y0) continue;
    const rows = Math.ceil(sec.count / l.cols);
    const r0 = Math.max(0, Math.floor((y0 - sec.gridTop) / step));
    const r1 = Math.min(rows - 1, Math.floor((y1 - sec.gridTop) / step));
    if (r1 < r0) continue;
    runs.push({ section: si, from: sec.start + r0 * l.cols, to: Math.min(sec.start + sec.count - 1, sec.start + (r1 + 1) * l.cols - 1) });
  }
  return runs;
}

/** First item index at or below y — used to keep your place when the zoom level changes. */
export function anchorIndexAt(l: Layout, y: number): number {
  const si = sectionAt(l, y);
  if (si < 0) return 0;
  const sec = l.sections[si];
  if (y <= sec.gridTop) return sec.start;
  const row = Math.floor((y - sec.gridTop) / (l.tile + l.gap));
  return Math.min(sec.start + sec.count - 1, sec.start + row * l.cols);
}

/** Move keyboard focus. Returns the new index, clamped to the list. */
export function moveFocus(l: Layout, index: number, key: string, rowsPerPage: number): number {
  const last = l.total - 1;
  let n = index;
  switch (key) {
    case 'ArrowLeft': n = index - 1; break;
    case 'ArrowRight': n = index + 1; break;
    case 'ArrowUp': n = index - l.cols; break;
    case 'ArrowDown': n = index + l.cols; break;
    case 'PageUp': n = index - l.cols * rowsPerPage; break;
    case 'PageDown': n = index + l.cols * rowsPerPage; break;
    case 'Home': n = 0; break;
    case 'End': n = last; break;
  }
  return Math.max(0, Math.min(last, n));
}
