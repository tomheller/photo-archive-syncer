// Optional parts of the app, switched on in Settings. Off means out of sight: whatever was made with them is kept.
import { inTauri, featuresGet, featuresSet, type Features } from '#lib/api';

class FeatureStore {
  calendar = $state(false);
  loaded = $state(false);

  async load() {
    try { if (inTauri) this.apply(await featuresGet()); } catch { /* stay with what is shown */ }
    this.loaded = true;
  }

  async set(key: keyof Features, on: boolean) {
    if (inTauri) this.apply(await featuresSet(key, on));
    else this[key] = on;
  }

  private apply(f: Features) {
    this.calendar = f.calendar;
  }
}

export const features = new FeatureStore();
