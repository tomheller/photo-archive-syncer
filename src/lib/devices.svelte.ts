// Phones: what is plugged in, which are set up, and the one sync that may run at a time.
import { inTauri, devicesList, deviceRegister, deviceRename, sourceSetOwner, deviceSetRoots, deviceSetSince, deviceSync, onDevicesChanged, type DevicesView, type DeviceInfo, type DeviceRoot, type SyncSummary } from '#lib/api';
import { mockDevices, mockRegister, mockRename, mockSetOwner, mockSetRoots, mockSetSince, mockFinishSync } from '#lib/mock/devices';
import { jobs } from '#lib/jobs.svelte';

export type SyncOutcome = { at: number; summary: SyncSummary | null; error: string | null; cancelled: boolean };

class Devices {
  view = $state<DevicesView>({ adb: null, devices: [] });
  loaded = $state(false);
  /** Source id of the phone being synced, and (browser build only) its pretend progress. */
  activeId = $state<number | null>(null);
  fake = $state<{ done: number; total: number } | null>(null);
  outcomes = $state<Record<number, SyncOutcome>>({});
  error = $state<string | null>(null);
  private started = false;
  private queue: number[] = [];

  async init() {
    if (this.started) return;
    this.started = true;
    await this.load();
    if (inTauri) await onDevicesChanged(() => void this.load());
  }

  async load() {
    this.view = inTauri ? await devicesList() : await mockDevices();
    this.loaded = true;
  }

  get ready() { return this.view.devices.filter((d) => d.registered && d.state === 'ready'); }
  get connected() { return this.view.devices.filter((d) => d.state !== 'disconnected'); }
  get syncing() { return this.activeId !== null; }
  progress(id: number) {
    if (this.activeId !== id) return null;
    if (!inTauri) return this.fake;
    const j = jobs.current;
    return j && j.kind === 'device_sync' && j.state === 'running' ? { done: j.done, total: j.total } : { done: 0, total: 0 };
  }

  /** Called when a job event arrives: finishes the active sync and starts the next queued one. */
  onJob(e: { kind: string; state: string; summary: unknown; error: string | null }) {
    if (e.kind !== 'device_sync' || e.state === 'running' || this.activeId === null) return;
    this.outcomes[this.activeId] = { at: Date.now(), summary: (e.summary as SyncSummary) ?? null, error: e.error, cancelled: e.state === 'cancelled' };
    this.activeId = null;
    void this.load().then(() => this.next());
  }

  private next() {
    const id = this.queue.shift();
    if (id === undefined) return;
    // The import chains a duplicate check; the next phone starts once that has let go of the single job slot.
    // That can take a while (face and tag scans follow the import), so keep trying for an hour. A failed start empties the
    // queue, so the phones after this one are put back for the next try.
    const rest = this.queue;
    const attempt = async (left: number) => {
      await this.sync(id);
      if (this.error?.includes('already running') && left > 0) { this.error = null; this.queue = rest; setTimeout(() => void attempt(left - 1), 1500); }
    };
    void attempt(2400);
  }

  /** Sync one phone, or several one after another (only one copy job runs at a time). */
  async syncAll(ids: number[]) {
    this.queue = ids.slice(1);
    if (ids.length) await this.sync(ids[0]);
  }

  async sync(id: number, full = false) {
    this.error = null;
    delete this.outcomes[id];
    try {
      this.activeId = id;
      if (inTauri) { jobs.current = null; await deviceSync(id, full); } else this.pretend(id);
    } catch (e) {
      this.activeId = null;
      this.queue = [];
      this.error = String(e);
    }
  }

  cancel() { this.queue = []; if (inTauri) jobs.cancel(); else this.fakeStop = true; }
  private fakeStop = false;
  private pretend(id: number) {
    this.fakeStop = false;
    const total = 180;
    this.fake = { done: 0, total };
    const t = setInterval(() => {
      if (!this.fake) return clearInterval(t);
      this.fake = { done: Math.min(total, this.fake.done + 9), total };
      if (this.fake.done >= total || this.fakeStop) {
        clearInterval(t);
        const done = this.fake.done;
        this.fake = null;
        if (!this.fakeStop) mockFinishSync(id);
        this.onJob({ kind: 'device_sync', state: this.fakeStop ? 'cancelled' : 'done', error: null,
          summary: { discovered: 2310, skippedUnchanged: 2130, newAssets: Math.round(done * 0.77), alreadyInLibrary: Math.round(done * 0.23), thumbFailures: 0, failed: 0, errors: [], cancelled: this.fakeStop, roots: [], skippedOlder: 2130, cutoff: null, whatsappDb: null } });
      }
    }, 300);
  }

  async register(d: DeviceInfo, name: string) {
    this.error = null;
    try { await (inTauri ? deviceRegister(d.serial, name) : mockRegister(d.serial, name)); await this.load(); return true; }
    catch (e) { this.error = String(e); return false; }
  }
  async setOwner(id: number, owner: string) {
    this.error = null;
    try { await (inTauri ? sourceSetOwner(id, owner) : mockSetOwner(id, owner)); await this.load(); }
    catch (e) { this.error = String(e); }
  }
  async rename(id: number, name: string) {
    this.error = null;
    try { await (inTauri ? deviceRename(id, name) : mockRename(id, name)); await this.load(); return true; }
    catch (e) { this.error = String(e); await this.load(); return false; }
  }
  async setSince(id: number, since: number | null) {
    this.error = null;
    try { await (inTauri ? deviceSetSince(id, since) : mockSetSince(id, since)); await this.load(); }
    catch (e) { this.error = String(e); }
  }
  async setRoots(id: number, roots: DeviceRoot[]) {
    await (inTauri ? deviceSetRoots(id, roots) : mockSetRoots(id, roots));
    await this.load();
  }
}

export const devices = new Devices();
