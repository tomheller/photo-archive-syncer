// Paged, cached view of the library for the virtual grid. Sections are cheap and refetched on every zoom change;
// item pages are keyed by position in the newest-first list, so they survive a Year/Month/Day switch.
import { inTauri, getSections, getItems, setFavorite, setTrashed, trashStats, deletePermanently, type Granularity, type Item, type Section, type Filter, type TrashStats } from '#lib/api';
import { mockSections, mockItems, mockSetFavorite, mockSetTrashed, mockTrashStats, mockDelete } from '#lib/mock/library';

const PAGE = 256;
const KEEP_PAGES = 48; // ~12k items cached

class LibrarySource {
  sections = $state.raw<Section[]>([]);
  total = $state(0);
  granularity = $state<Granularity>('month');
  loaded = $state(false);
  /** A different list was asked for and has not arrived yet. */
  loading = $state(false);
  /** Bumped whenever a page arrives or is patched, so tiles re-read their item. */
  tick = $state(0);
  filter: Filter = {};

  private pages = new Map<number, Item[]>();
  private inflight = new Set<number>();
  private gen = 0;
  /** Pages shown from before a refresh: kept on screen until their replacement arrives, so tiles never flash back to placeholders. */
  private stale = new Set<number>();

  async loadSections(g: Granularity) {
    const filter = this.filter;
    this.loading = !this.loaded;
    let secs: Section[];
    try { secs = inTauri ? await getSections(g, filter) : mockSections(g, filter); }
    catch (e) { if (filter === this.filter) this.loading = false; throw e; }
    if (filter !== this.filter) return; // the filter changed while this request was in flight
    this.loading = false;
    const total = secs.reduce((n, s) => n + s.photos + s.videos, 0);
    if (total !== this.total) this.soften();
    this.sections = secs;
    this.total = total;
    this.granularity = g;
    this.loaded = true;
  }

  /** Switch what the library shows. A new filter drops cached pages because positions mean something else now. */
  setFilter(f: Filter) {
    if (JSON.stringify(f) === JSON.stringify(this.filter)) return false;
    this.filter = f;
    this.invalidate();
    this.loaded = false;
    return true;
  }

  /** Refetch everything, but keep showing the old pages meanwhile. */
  soften() {
    this.inflight.clear();
    this.gen++;
    this.stale = new Set(this.pages.keys());
    this.tick++;
  }

  invalidate() {
    this.pages.clear();
    this.stale.clear();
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
      if ((this.pages.has(p) && !this.stale.has(p)) || this.inflight.has(p)) continue;
      this.inflight.add(p);
      const gen = this.gen;
      const done = (items: Item[]) => {
        if (gen !== this.gen) return;
        this.inflight.delete(p);
        this.pages.set(p, items);
        this.stale.delete(p);
        this.evict(p0, p1);
        this.tick++;
      };
      if (inTauri) getItems(p * PAGE, PAGE, this.filter).then(done, () => this.inflight.delete(p));
      else queueMicrotask(() => done(mockItems(p * PAGE, PAGE, this.filter)));
    }
  }

  private evict(keepFrom: number, keepTo: number) {
    if (this.pages.size <= KEEP_PAGES) return;
    const mid = (keepFrom + keepTo) / 2;
    [...this.pages.keys()].sort((a, b) => Math.abs(b - mid) - Math.abs(a - mid)).slice(0, this.pages.size - KEEP_PAGES).forEach((k) => this.pages.delete(k));
  }

  /** Favorite toggle. In the Favorites view an un-favorited item must leave the list, so that view reloads. */
  async favorite(ids: number[], value: boolean) {
    for (const items of this.pages.values()) for (const it of items) if (ids.includes(it.id)) it.favorite = value;
    this.tick++;
    try {
      if (inTauri) await setFavorite(ids, value); else mockSetFavorite(ids, value);
    } catch { this.invalidate(); }
    if (this.filter.favoritesOnly && !value) await this.reload();
  }

  /** Move to trash / restore. Either way the item leaves the current list, so reload it. */
  async trash(ids: number[], trashed: boolean) {
    if (inTauri) await setTrashed(ids, trashed); else mockSetTrashed(ids, trashed);
    await this.reload();
  }

  async stats(ids?: number[]): Promise<TrashStats> {
    return inTauri ? trashStats(ids) : mockTrashStats(ids);
  }

  async deleteForever(ids: number[]): Promise<TrashStats> {
    const r = inTauri ? await deletePermanently(ids) : mockDelete(ids);
    await this.reload();
    return r;
  }

  async reload() {
    this.soften();
    await this.loadSections(this.granularity);
  }
}

export const library = new LibrarySource();
