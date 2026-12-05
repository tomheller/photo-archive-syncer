// Paged, cached view of the library for the virtual grid. Sections are cheap and refetched on every zoom change;
// item pages are keyed by position in the newest-first list, so they survive a Year/Month/Day switch.
import { inTauri, getSections, getItems, setFavorite, type Granularity, type Item, type Section, type Filter } from '#lib/api';
import { MOCK_TOTAL, mockSections, mockItems } from '#lib/mock/library';

const PAGE = 256;
const KEEP_PAGES = 48; // ~12k items cached

class LibrarySource {
  sections = $state.raw<Section[]>([]);
  total = $state(0);
  granularity = $state<Granularity>('month');
  loaded = $state(false);
  /** Bumped whenever a page arrives or is patched, so tiles re-read their item. */
  tick = $state(0);
  filter: Filter = {};

  private pages = new Map<number, Item[]>();
  private inflight = new Set<number>();
  private gen = 0;

  async loadSections(g: Granularity) {
    const secs = inTauri ? await getSections(g, this.filter) : mockSections(g);
    const total = secs.reduce((n, s) => n + s.photos + s.videos, 0);
    if (total !== this.total) this.invalidate();
    this.sections = secs;
    this.total = inTauri ? total : MOCK_TOTAL;
    this.granularity = g;
    this.loaded = true;
  }

  invalidate() {
    this.pages.clear();
    this.inflight.clear();
    this.gen++;
    this.tick++;
  }

  /** Item at a list position, or undefined while its page is loading. Reactive via `tick`. */
  item(index: number): Item | undefined {
    void this.tick;
    return this.pages.get(Math.floor(index / PAGE))?.[index % PAGE];
  }

  /** Favorite state of a cached item; unknown (not cached) counts as not favorite. */
  isFavorite(id: number): boolean {
    for (const items of this.pages.values()) for (const it of items) if (it.id === id) return it.favorite;
    return false;
  }

  /** Make sure pages covering [from, to] are loaded or loading. */
  ensure(from: number, to: number) {
    const p0 = Math.max(0, Math.floor(from / PAGE) - 1), p1 = Math.min(Math.floor(Math.max(0, this.total - 1) / PAGE), Math.floor(to / PAGE) + 1);
    for (let p = p0; p <= p1; p++) {
      if (this.pages.has(p) || this.inflight.has(p)) continue;
      this.inflight.add(p);
      const gen = this.gen;
      const done = (items: Item[]) => {
        if (gen !== this.gen) return;
        this.inflight.delete(p);
        this.pages.set(p, items);
        this.evict(p0, p1);
        this.tick++;
      };
      if (inTauri) getItems(p * PAGE, PAGE, this.filter).then(done, () => this.inflight.delete(p));
      else queueMicrotask(() => done(mockItems(p * PAGE, PAGE)));
    }
  }

  private evict(keepFrom: number, keepTo: number) {
    if (this.pages.size <= KEEP_PAGES) return;
    const mid = (keepFrom + keepTo) / 2;
    [...this.pages.keys()].sort((a, b) => Math.abs(b - mid) - Math.abs(a - mid)).slice(0, this.pages.size - KEEP_PAGES).forEach((k) => this.pages.delete(k));
  }

  /** Optimistic favorite toggle for a set of ids that are currently cached. */
  async favorite(ids: number[], value: boolean) {
    for (const items of this.pages.values()) for (const it of items) if (ids.includes(it.id)) it.favorite = value;
    this.tick++;
    if (inTauri) {
      try { await setFavorite(ids, value); } catch { this.invalidate(); }
    }
  }
}

export const library = new LibrarySource();
