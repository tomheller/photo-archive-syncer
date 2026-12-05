<script lang="ts">
  import { onMount } from 'svelte';
  import { trips } from '#lib/trips';
  import { toasts } from '#lib/toasts.svelte';
  import type { TripSettings } from '#lib/api';

  let { ondone, oncancel }: { ondone: () => void; oncancel: () => void } = $props();
  let s = $state<TripSettings | null>(null);
  let busy = $state(false);
  let error = $state('');

  onMount(() => void trips.getSettings().then((v) => (s = v)));

  async function save() {
    if (!s) return;
    busy = true; error = '';
    try {
      const r = await trips.setSettings(s);
      toasts.show(r.homeFound ? `Trips updated · ${r.trips} found` : 'No home place found yet. Import photos with locations first.');
      ondone();
    } catch (e) { error = String(e); busy = false; }
  }
</script>

<svelte:window onkeydown={(e) => { if (e.key === 'Escape') { e.stopPropagation(); oncancel(); } }} />

<div class="veil" style="position:fixed" role="presentation" onclick={(e) => e.target === e.currentTarget && oncancel()}>
  <div class="dlg" role="dialog" aria-modal="true" aria-labelledby="ts-title" style="width:480px">
    <h3 id="ts-title">How trips are found</h3>
    {#if s}
      <p class="dim" style="margin-top:8px">A trip is a run of photos taken far from home. Trips you have edited or locked are never changed.</p>
      <div class="f">
        <span class="b">Home</span>
        <span>
          {#if s.homeNames.length}{s.homeNames.join(' · ')}{:else}Not found yet{/if}
          <span class="dim t12" style="display:block">{s.homesAuto ? 'Found automatically: the place where you took photos on the most days.' : 'Set by you.'}</span>
        </span>
      </div>
      <div class="f">
        <span class="b">Find it automatically</span>
        <button class="sw" class:on={s.homesAuto} role="switch" aria-checked={s.homesAuto} aria-label="Find home automatically" onclick={() => (s!.homesAuto = !s!.homesAuto)}></button>
      </div>
      <label class="f"><span class="b">Away means more than</span><span class="fx ai g8"><input class="num" type="number" min="1" max="2000" bind:value={s.minKm} /> km from home</span></label>
      <label class="f"><span class="b">A trip ends after a pause of</span><span class="fx ai g8"><input class="num" type="number" min="1" max="720" bind:value={s.gapHours} /> hours</span></label>
      {#if error}<p class="t12" style="color:var(--danger);margin-top:10px" role="alert">{error}</p>{/if}
    {:else}<p class="dim" style="margin-top:12px">Loading…</p>{/if}
    <div class="acts">
      <button class="btn" onclick={oncancel}>Cancel</button>
      <button class="btn pri" disabled={!s || busy} onclick={save}>{busy ? 'Finding trips…' : 'Save and find trips'}</button>
    </div>
  </div>
</div>

<style>
  .f { display: flex; justify-content: space-between; align-items: flex-start; gap: 16px; padding: 12px 0; border-bottom: 1px solid var(--border); }
  .f:first-of-type { margin-top: 12px; }
  .num { width: 72px; height: 28px; padding: 0 8px; border-radius: var(--r-ctl); background: var(--surface-2); border: 1px solid var(--border); color: var(--text); font: inherit; }
</style>
