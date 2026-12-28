import { devices } from '#lib/devices.svelte';
import { takeout } from '#lib/takeout.svelte';
import { inTauri, onJobProgress, importFolder, cancelJob, pickFolder, type JobEvent, type RestoreSummary } from '#lib/api';

class Jobs {
  current = $state<JobEvent | null>(null);
  error = $state<string | null>(null);
  /** Bumped when an import finishes so views can refetch. */
  revision = $state(0);
  /** How the last restore went. Kept, because the checks that follow it take over `current` at once. */
  restored = $state<RestoreSummary | null>(null);
  private started = false;

  async init() {
    if (!inTauri || this.started) return;
    this.started = true;
    await onJobProgress((e) => {
      // A final event (done/cancelled/failed) carries done=0; keep the last counts for display.
      this.current = e.state === 'running' ? e : { ...e, done: this.current?.done ?? 0, total: this.current?.total ?? 0 };
      if (e.kind === 'restore') this.restored = e.state === 'done' ? e.summary : null;
      if (e.state !== 'running') this.revision++;
      devices.onJob(e);
      takeout.onJob(e);
    });
  }

  async importFolder() {
    this.error = null;
    try {
      const path = await pickFolder();
      if (!path) return;
      this.current = null;
      await importFolder(path);
    } catch (e) {
      this.error = String(e);
    }
  }

  cancel() {
    if (this.current?.state === 'running') void cancelJob(this.current.id);
  }

  dismiss() {
    if (this.current?.state !== 'running') {
      this.current = null;
      this.error = null;
    }
  }
}

export const jobs = new Jobs();
