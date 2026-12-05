// Google Photos exports: the inbox, what is waiting in it, and the import.
import { inTauri, takeoutStatus, takeoutSetInbox, takeoutSetAuto, takeoutImport, onTakeoutChanged, pickFolder, type TakeoutStatus, type TakeoutSummary } from '#lib/api';

const mockStatus = (): TakeoutStatus => ({
  inbox: '/home/you/Takeout inbox', exists: true, autoImport: false, lastImportAt: Math.floor(Date.now() / 1000) - 86400 * 20, itemsImported: 18_204,
  items: [
    { name: 'takeout-20261201T080000Z-001.zip', kind: 'zip', size: 38_200_000_000, mtime: 1, ready: true, imported: false },
    { name: 'takeout-20261201T080000Z-002.zip', kind: 'zip', size: 3_100_000_000, mtime: 1, ready: true, imported: false },
    { name: 'takeout-20261001T080000Z-001.zip', kind: 'zip', size: 29_000_000_000, mtime: 1, ready: true, imported: true }
  ]
});

export type TakeoutOutcome = { summary: TakeoutSummary | null; error: string | null; cancelled: boolean };

class Takeout {
  status = $state<TakeoutStatus | null>(null);
  running = $state(false);
  fake = $state<{ done: number; total: number } | null>(null);
  outcome = $state<TakeoutOutcome | null>(null);
  error = $state<string | null>(null);
  private started = false;
  private mock = mockStatus();

  async init() {
    if (this.started) return;
    this.started = true;
    await this.load();
    if (inTauri) await onTakeoutChanged(() => void this.load());
  }

  async load() { this.status = inTauri ? await takeoutStatus() : structuredClone(this.mock); }

  get pending() { return this.status?.items.filter((i) => i.ready && !i.imported) ?? []; }
  get unfinished() { return this.status?.items.filter((i) => !i.ready && !i.imported) ?? []; }

  onJob(e: { kind: string; state: string; summary: unknown; error: string | null }) {
    if (e.kind !== 'takeout_import') return;
    if (e.state === 'running') { this.running = true; return; }
    this.running = false;
    this.outcome = { summary: (e.summary as TakeoutSummary) ?? null, error: e.error, cancelled: e.state === 'cancelled' };
    void this.load();
  }

  private async guard(fn: () => Promise<unknown>) {
    this.error = null;
    try { await fn(); await this.load(); } catch (e) { this.error = String(e); }
  }

  setInbox(path: string) { return this.guard(() => (inTauri ? takeoutSetInbox(path) : Promise.resolve((this.mock.inbox = path)))); }
  async chooseInbox() { const p = await pickFolder(); if (p) await this.setInbox(p); }
  setAuto(on: boolean) { return this.guard(() => (inTauri ? takeoutSetAuto(on) : Promise.resolve((this.mock.autoImport = on)))); }

  async start() {
    this.outcome = null;
    this.error = null;
    try {
      this.running = true;
      if (inTauri) await takeoutImport(); else this.pretend();
    } catch (e) { this.running = false; this.error = String(e); }
  }
  cancel() { if (inTauri) void import('#lib/jobs.svelte').then((m) => m.jobs.cancel()); }

  private pretend() {
    const total = 160;
    this.fake = { done: 0, total };
    const t = setInterval(() => {
      this.fake = { done: Math.min(total, (this.fake?.done ?? 0) + 8), total };
      if (this.fake.done >= total) {
        clearInterval(t);
        this.fake = null;
        this.mock.items.forEach((i) => (i.imported = true));
        this.onJob({ kind: 'takeout_import', state: 'done', error: null, summary: { discovered: 18_300, skippedUnchanged: 0, newAssets: 2310, alreadyInLibrary: 15_990, thumbFailures: 0, failed: 0, errors: [], cancelled: false, archives: 2, withSidecar: 18_100, withoutSidecar: 200, skippedTrash: 41, favorites: 214 } });
      }
    }, 300);
  }
}

export const takeout = new Takeout();
