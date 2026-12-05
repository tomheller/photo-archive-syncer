<script lang="ts">
  import { onMount } from 'svelte';
  import TripCover from './TripCover.svelte';
  import { trips } from '#lib/trips';
  import { dateRange } from '#lib/format';
  import type { TripCard } from '#lib/api';

  type Props = { title: string; hint?: string; exclude?: number; confirmLabel?: string; multi?: boolean; onpick: (ids: number[]) => void; oncancel: () => void };
  let { title, hint, exclude, confirmLabel = 'Choose', multi = false, onpick, oncancel }: Props = $props();
  let all = $state<TripCard[]>([]);
  let q = $state('');
  let chosen = $state<number[]>([]);
  let input: HTMLInputElement;
  const shown = $derived(all.filter((t) => t.id !== exclude && t.name.toLowerCase().includes(q.trim().toLowerCase())));

  onMount(() => { input.focus(); void trips.list().then((o) => (all = o.trips)); });
  const click = (id: number) => (multi ? (chosen = chosen.includes(id) ? chosen.filter((c) => c !== id) : [...chosen, id]) : onpick([id]));
</script>

<svelte:window onkeydown={(e) => { if (e.key === 'Escape') { e.stopPropagation(); oncancel(); } }} />

<div class="veil" style="position:fixed" role="presentation" onclick={(e) => e.target === e.currentTarget && oncancel()}>
  <div class="dlg" role="dialog" aria-modal="true" aria-labelledby="tp-title" style="width:480px">
    <h3 id="tp-title">{title}</h3>
    {#if hint}<p class="dim t12" style="margin-top:6px">{hint}</p>{/if}
    <label class="search" style="margin-top:14px"><input bind:this={input} bind:value={q} placeholder="Search trips" aria-label="Search trips" /></label>
    <ul class="tplist" aria-label="Trips">
      {#each shown as t (t.id)}
        <li>
          <button class:on={chosen.includes(t.id)} onclick={() => click(t.id)}>
            <span class="th"><TripCover id={t.coverId} size={256} /></span>
            <span class="tx"><span class="nm">{t.name}</span><span class="dim t12">{dateRange(t.startUtc, t.endUtc, t.utcOffsetMin)} · {t.items.toLocaleString('en')} items</span></span>
            {#if multi}<span class="ck" aria-hidden="true">{chosen.includes(t.id) ? '✓' : ''}</span>{/if}
          </button>
        </li>
      {:else}
        <li class="dim" style="padding:16px 4px">No trips match.</li>
      {/each}
    </ul>
    <div class="acts">
      <button class="btn" onclick={oncancel}>Cancel</button>
      {#if multi}<button class="btn pri" disabled={chosen.length === 0} onclick={() => onpick(chosen)}>{confirmLabel}</button>{/if}
    </div>
  </div>
</div>

<style>
  .tplist { list-style: none; margin: 12px 0 0; padding: 0; max-height: 320px; overflow-y: auto; display: flex; flex-direction: column; gap: 2px; }
  .tplist button { display: flex; align-items: center; gap: 12px; width: 100%; padding: 6px; border-radius: var(--r-ctl); text-align: left; background: none; border: 1px solid transparent; color: inherit; cursor: pointer; }
  .tplist button:hover { background: var(--surface-2); }
  .tplist button.on { border-color: var(--accent); background: var(--accent-soft); }
  .th { position: relative; width: 56px; height: 42px; border-radius: 4px; overflow: hidden; flex: none; background: var(--surface-2); }
  .tx { display: flex; flex-direction: column; min-width: 0; flex: 1; }
  .nm { font-size: 13px; font-weight: 500; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .ck { width: 18px; color: var(--accent-text); font-weight: 700; }
</style>
