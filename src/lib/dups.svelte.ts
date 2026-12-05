// Duplicate groups for the overview, the review screen and the sidebar badge.
import {
  inTauri, dupOverview, dupGroup, dupMerge, dupDismiss, dupMergeAllExact, dupUndo, dupScan, dupGetSensitivity, dupSetSensitivity,
  type DupGroup, type DupOverview, type Tier, type Sensitivity
} from '#lib/api';
import { mockDupOverview, mockDupGroup, mockDupMerge, mockDupDismiss, mockDupMergeAllExact, mockDupUndo, mockDupRescan } from '#lib/mock/dups';
import { library } from '#lib/library.svelte';

class Dups {
  overview = $state.raw<DupOverview | null>(null);
  tier = $state<Tier | undefined>(undefined);
  sort = $state<'size' | 'date'>('size');
  sensitivity = $state<Sensitivity>('normal');

  /** Open groups across every tier — drives the sidebar badge. */
  get total() {
    const c = this.overview?.counts;
    return c ? c.exact + c.very + c.similar : 0;
  }
  /** The queue the review screen steps through: whatever the overview is currently showing. */
  get queue(): DupGroup[] {
    return this.overview?.groups ?? [];
  }

  async load() {
    this.overview = inTauri ? await dupOverview(this.tier, this.sort) : mockDupOverview(this.tier, this.sort);
  }
  async loadSensitivity() {
    if (inTauri) this.sensitivity = await dupGetSensitivity();
  }
  async setSensitivity(level: Sensitivity) {
    this.sensitivity = level;
    if (inTauri) {
      await dupSetSensitivity(level);
      await dupScan(); // thresholds changed, so look again; the job tray shows progress and the overview refreshes when it ends
    }
  }
  async scan() {
    if (inTauri) await dupScan(); else { mockDupRescan(); await this.load(); }
  }

  async group(id: number): Promise<DupGroup> {
    return inTauri ? dupGroup(id) : mockDupGroup(id);
  }
  async merge(groupId: number, primaryId: number) {
    const r = inTauri ? await dupMerge(groupId, primaryId) : mockDupMerge(groupId, primaryId);
    await this.afterChange();
    return r;
  }
  async dismiss(groupId: number) {
    if (inTauri) await dupDismiss(groupId); else mockDupDismiss(groupId);
    await this.afterChange();
  }
  async mergeAllExact(): Promise<number[]> {
    const ids = inTauri ? await dupMergeAllExact() : mockDupMergeAllExact();
    await this.afterChange();
    return ids;
  }
  async undo(groupIds: number[]) {
    if (inTauri) await dupUndo(groupIds); else mockDupUndo(groupIds);
    await this.afterChange();
  }
  /** Merging trashes files, so the timeline's cached pages are stale too. */
  private async afterChange() {
    await this.load();
    void library.reload();
  }
}

export const dups = new Dups();
