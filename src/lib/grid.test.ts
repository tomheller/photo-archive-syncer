import { describe, expect, it } from 'vitest';
import { anchorIndexAt, buildLayout, itemRect, moveFocus, sectionAt, sectionOfItem, visibleRuns, type SectionSummary } from './grid';

// 3 sections: 25, 0 (empty, must not break), 7 items; 5 columns, 100px wide, gap 2 → tile (100-8)/5 = 18.4
const secs: SectionSummary[] = [
  { key: 'c', photos: 20, videos: 5, offsetIndex: 0 },
  { key: 'b', photos: 0, videos: 0, offsetIndex: 25 },
  { key: 'a', photos: 7, videos: 0, offsetIndex: 25 }
];
const L = buildLayout(secs, 100, 5, 40);

describe('buildLayout', () => {
  it('sizes tiles from width and columns', () => expect(L.tile).toBeCloseTo(18.4));
  it('stacks sections without overlap', () => {
    for (let i = 1; i < L.sections.length; i++) expect(L.sections[i].top).toBeGreaterThanOrEqual(L.sections[i - 1].bottom);
    expect(L.height).toBe(L.sections.at(-1)!.bottom);
    expect(L.total).toBe(32);
  });
  it('handles zero sections', () => {
    const e = buildLayout([], 100, 5, 40);
    expect(e.height).toBe(0);
    expect(sectionAt(e, 10)).toBe(-1);
    expect(visibleRuns(e, 0, 100)).toEqual([]);
  });
});

describe('lookups', () => {
  it('finds sections by y and by item', () => {
    expect(sectionAt(L, 0)).toBe(0);
    expect(sectionAt(L, L.sections[2].top + 1)).toBe(2);
    expect(sectionOfItem(L, 24)).toBe(0);
    expect(sectionOfItem(L, 25)).toBe(2); // skips the empty section that shares offset 25
    expect(sectionOfItem(L, 31)).toBe(2);
  });
  it('places items on the grid', () => {
    const r0 = itemRect(L, 0)!;
    expect([r0.x, r0.y]).toEqual([0, 40]);
    const r6 = itemRect(L, 6)!; // row 1, col 1
    expect(r6.x).toBeCloseTo(18.4 + 2);
    expect(r6.y).toBeCloseTo(40 + 18.4 + 2);
    expect(itemRect(L, 32)).toBeNull();
    expect(itemRect(L, -1)).toBeNull();
  });
});

describe('visibleRuns', () => {
  it('returns only rows in the window', () => {
    const step = L.tile + 2;
    const runs = visibleRuns(L, 40 + step, 40 + step + 1); // exactly row 1 of section 0
    expect(runs).toEqual([{ section: 0, from: 5, to: 9 }]);
  });
  it('covers a window spanning two sections and clamps the last row', () => {
    const runs = visibleRuns(L, 0, L.height);
    expect(runs[0]).toEqual({ section: 0, from: 0, to: 24 });
    expect(runs.at(-1)).toEqual({ section: 2, from: 25, to: 31 });
  });
  it('is empty when scrolled past the end or over only headers', () => {
    expect(visibleRuns(L, L.height + 500, L.height + 900)).toEqual([]);
    expect(visibleRuns(L, 0, 10)).toEqual([]);
  });
  it('stays cheap on 50k items', () => {
    const big: SectionSummary[] = Array.from({ length: 2000 }, (_, i) => ({ key: String(i), photos: 25, videos: 0, offsetIndex: i * 25 }));
    const bl = buildLayout(big, 1200, 10, 56);
    const t = performance.now();
    for (let i = 0; i < 2000; i++) visibleRuns(bl, i * 300, i * 300 + 900);
    expect(performance.now() - t).toBeLessThan(200);
  });
});

describe('anchor and focus', () => {
  it('anchor survives a relayout at the same item', () => {
    const narrow = buildLayout(secs, 100, 3, 40);
    const y = itemRect(L, 12)!.y;
    const idx = anchorIndexAt(L, y);
    expect(idx).toBe(10); // first item in that row
    expect(itemRect(narrow, idx)).not.toBeNull();
  });
  it('moves focus and clamps', () => {
    expect(moveFocus(L, 0, 'ArrowLeft', 4)).toBe(0);
    expect(moveFocus(L, 0, 'ArrowDown', 4)).toBe(5);
    expect(moveFocus(L, 30, 'ArrowDown', 4)).toBe(31);
    expect(moveFocus(L, 3, 'PageDown', 2)).toBe(13);
    expect(moveFocus(L, 3, 'End', 2)).toBe(31);
    expect(moveFocus(L, 3, 'Home', 2)).toBe(0);
  });
});
