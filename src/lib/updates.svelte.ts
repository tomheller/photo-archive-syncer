// New versions of the app: when to look, and what to say. Nothing downloads until the user chooses Install.
import { inTauri, isWeb, updateCheck, updateInstall, updateRestart, updateAutoGet, updateAutoSet, type UpdateInfo } from '#lib/api';
import { jobs } from '#lib/jobs.svelte';

const DAY = 24 * 3600 * 1000;
export const RELEASES = 'https://github.com/tomheller/photo-archive-syncer/releases';

class Updates {
  state = $state<'idle' | 'checking' | 'available' | 'installing' | 'ready' | 'failed'>('idle');
  info = $state<UpdateInfo | null>(null);
  error = $state('');
  /** What the last check by hand found, for Settings. */
  said = $state('');
  auto = $state(true);
  /** Version put off with Later, until the app is started again. */
  later = $state('');
  private started = false;

  /** Only the app itself updates; a browser on the network, or the preview, does not. */
  get possible() { return inTauri && !isWeb; }

  start() {
    if (this.started || !this.possible) return;
    this.started = true;
    void updateAutoGet().then((v) => (this.auto = v)).catch(() => {});
    setTimeout(() => void this.tick(), 30_000);
  }
  private async tick() {
    if (jobs.current?.state === 'running') { setTimeout(() => void this.tick(), 60_000); return; } // never in the way of an import
    if (this.auto && this.state === 'idle') await this.check(false);
    setTimeout(() => void this.tick(), DAY);
  }

  async check(byHand = true) {
    if (this.state === 'checking' || this.state === 'installing' || this.state === 'ready') return;
    const before = this.state;
    this.state = 'checking'; this.said = '';
    try {
      const found = await updateCheck();
      if (found) { this.info = found; this.state = 'available'; if (byHand) this.later = ''; }
      else { this.state = 'idle'; if (byHand) this.said = 'You have the newest version.'; }
    } catch (e) {
      this.state = before;
      if (byHand) this.said = String(e);
    }
  }
  async install() {
    if (this.state !== 'available' && this.state !== 'failed') return;
    this.state = 'installing'; this.error = '';
    try { await updateInstall(); this.state = 'ready'; } catch (e) { this.error = String(e); this.state = 'failed'; }
  }
  async restart() { this.error = ''; try { await updateRestart(); } catch (e) { this.error = String(e); } }
  async setAuto(on: boolean) { this.auto = on; try { await updateAutoSet(on); } catch { this.auto = !on; } }
}
export const updates = new Updates();
