<script lang="ts">
  import { onMount } from 'svelte';
  import MediaThumb from '#lib/components/MediaThumb.svelte';
  import { toasts } from '#lib/toasts.svelte';
  import { inTauri, isWeb, calendarCandidates, calendarPicks, calendarSetPick, calendarExport, type CalendarSlot, type CalendarOrientation } from '#lib/api';

  const now = new Date();
  const thisYear = now.getFullYear();
  // From autumn on you are planning next year's calendar; before that, this year's.
  let target = $state(now.getMonth() >= 8 ? thisYear + 1 : thisYear);
  let orientation = $state<CalendarOrientation>('landscape');
  let perSlot = $state(12);
  let slots = $state<CalendarSlot[]>([]);
  let aesthetics = $state(true);
  let picks = $state<Record<string, number>>({});
  let busy = $state(false);
  let loaded = $state(false);

  const source = $derived(target - 1);
  const monthName = (m: number) => (m === 0 ? 'Cover' : new Date(2000, m - 1, 1).toLocaleString('en', { month: 'long' }));
  const filled = $derived(Object.keys(picks).length);
  // What each empty slot would get: the cover first (it is the strongest photo of the year), then the months. Never the same photo twice,
  // and photos that look like one already chosen or suggested come last.
  const suggest = $derived.by(() => {
    const taken = new Set(Object.values(picks));
    const out: Record<number, number> = {};
    for (const s of [...slots].sort((a, b) => Number(b.month === 0) - Number(a.month === 0))) {
      if (picks[s.month] != null) continue;
      const c = s.candidates.find((c) => !taken.has(c.id) && !c.similar.some((o) => taken.has(o))) ?? s.candidates.find((c) => !taken.has(c.id));
      if (c) { out[s.month] = c.id; taken.add(c.id); }
    }
    return out;
  });
  const lookalike = (c: { id: number; similar: number[] }, slot: number) => !usedIn(c.id, slot) && c.similar.some((o) => Object.entries(picks).some(([k, v]) => v === o && Number(k) !== slot));
  const usedIn = (id: number, slot: number) => { const e = Object.entries(picks).find(([k, v]) => v === id && Number(k) !== slot); return e ? monthName(Number(e[0])) : null; };
  const day = (utc: number) => new Date(utc * 1000).toLocaleDateString('en', { day: 'numeric', month: 'short', year: 'numeric', timeZone: 'UTC' });
  const years = $derived([thisYear + 1, thisYear, thisYear - 1, thisYear - 2]);
  const canExport = $derived(inTauri && !isWeb);

  let seq = 0;
  async function load() {
    const mine = ++seq; // switching the year again while this one loads: only the last answer counts
    busy = true;
    try {
      const [plan, p] = await Promise.all([calendarCandidates(source, target, perSlot, orientation), calendarPicks(target)]);
      if (mine !== seq) return;
      slots = plan.slots; aesthetics = plan.aesthetics; picks = p;
    } catch (e) { if (mine !== seq) return; toasts.show(String(e)); }
    busy = false; loaded = true;
  }
  onMount(() => void load());

  async function pick(slot: number, id: number | null) {
    try { picks = await calendarSetPick(target, slot, id); } catch (e) { toasts.show(String(e)); }
  }
  async function fillEmpty() {
    const todo = Object.entries(suggest);
    try { for (const [slot, id] of todo) picks = await calendarSetPick(target, Number(slot), id); } catch (e) { toasts.show(String(e)); return; }
    toasts.show(todo.length ? `Filled ${todo.length} empty ${todo.length === 1 ? 'slot' : 'slots'} with the best-scoring photos.` : 'Nothing left to fill.');
  }
  async function exportAll() {
    try {
      const r = await calendarExport(target);
      if (!r) return;
      const notes = [r.missingSlots.length ? `${r.missingSlots.length} months have no photo yet` : '', r.lowRes.length ? `low resolution: ${r.lowRes.join(', ')}` : '', r.notJpeg.length ? `not JPEG/PNG: ${r.notJpeg.join(', ')}` : ''].filter(Boolean);
      toasts.show(`Copied ${r.files} photos to ${r.folder}${notes.length ? '. Note: ' + notes.join('; ') : ''}`);
    } catch (e) { toasts.show(String(e)); }
  }
  const why = (c: { score: number; reasons: string[] }) => `${Math.round(c.score * 100)} points: ${c.reasons.join(', ') || 'no particular strengths'}`;
</script>

<header class="top">
  <div class="ttl">
    <h1 class="h20">Calendar</h1>
    <span class="dim t12">{filled} of 13 chosen · from the photos of {source}</span>
  </div>
  <div class="grow"></div>
  <label class="t12 dim">Calendar for
    <select class="sel" bind:value={target} onchange={() => void load()}>{#each years as y (y)}<option value={y}>{y}</option>{/each}</select>
  </label>
  <label class="t12 dim">Format
    <select class="sel" bind:value={orientation} onchange={() => void load()}>
      <option value="landscape">Landscape</option><option value="portrait">Portrait</option><option value="any">Either</option>
    </select>
  </label>
  <button class="btn" onclick={fillEmpty} disabled={busy || Object.keys(suggest).length === 0}>Fill empty slots</button>
  {#if canExport}<button class="btn pri" onclick={exportAll} disabled={filled === 0}>Export photos…</button>{/if}
</header>

<div class="content">
  <div class="cscroll">
    {#if busy && !loaded}
      <p class="dim" style="padding:12vh 0;text-align:center">Looking through {source}… the first time this measures every photo's sharpness, which can take a moment.</p>
    {:else}
      <p class="dim t12" style="margin-bottom:16px">Photos are ranked by sharpness, exposure, resolution, how good they look to the image model, people and favorites. Shots taken within a minute of each other count once, and suggestions avoid photos that look alike.{#if !aesthetics} Install the tagging model in Settings to also rate how good photos look.{/if} Your choices are saved in the album “Kalender {target}”.</p>
      <div class="cgrid">
        {#each slots as s (s.month)}
          {@const chosen = picks[s.month]}
          {@const shown = chosen ?? suggest[s.month]}
          {@const shownC = s.candidates.find((c) => c.id === shown)}
          <section class="card">
            <div class="fx ai g8"><h3 class="nm">{monthName(s.month)}</h3><span class="dim t12">{s.total.toLocaleString('en')} {s.total === 1 ? 'photo' : 'photos'}</span><div class="grow"></div>
              {#if chosen != null}<button class="btn sm ghost" onclick={() => pick(s.month, null)}>Clear</button>{/if}</div>
            <div class="big">
              {#if shown != null}<MediaThumb id={shown} hasThumb={true} size={1024} />{#if chosen == null}<span class="tag sug">Suggested</span>{/if}{:else}<span class="dim t12">{s.total ? 'Every photo of this month is used elsewhere' : 'No photos this month'}</span>{/if}
            </div>
            {#if shown != null}
              <div class="fx ai g8 t12 dim">
                <span class="grow">{shownC ? `${day(shownC.takenAtUtc)} · ${why(shownC)}` : ''}</span>
                {#if chosen == null}<button class="btn sm pri" onclick={() => pick(s.month, shown)}>Use this</button>{/if}
              </div>
            {/if}
            {#if s.candidates.length}
              <div class="strip">
                {#each s.candidates as c (c.id)}
                  {@const other = usedIn(c.id, s.month)}
                  <button class="cand" class:on={shown === c.id} class:used={other != null || lookalike(c, s.month)} title="{day(c.takenAtUtc)} · {why(c)}{other ? ` · already used for ${other}` : lookalike(c, s.month) ? ' · looks like another chosen photo' : ''}" aria-pressed={chosen === c.id} onclick={() => pick(s.month, c.id)} aria-label="Use this photo for {monthName(s.month)}, {day(c.takenAtUtc)}">
                    <MediaThumb id={c.id} hasThumb={true} />
                    {#if other}<span class="lr">in {other.slice(0, 3)}</span>{:else if lookalike(c, s.month)}<span class="lr">similar</span>{:else if c.lowRes}<span class="lr">low res</span>{/if}
                  </button>
                {/each}
              </div>
            {/if}
          </section>
        {/each}
      </div>
    {/if}
  </div>
</div>

<style>
  .cscroll { position: absolute; inset: 0; overflow-y: auto; padding: 20px 28px 48px; }
  .cgrid { display: grid; grid-template-columns: repeat(auto-fill, minmax(320px, 1fr)); gap: 24px 20px; }
  .card { display: flex; flex-direction: column; gap: 8px; }
  .nm { font-size: var(--fs-emph); font-weight: 600; }
  .big { position: relative; aspect-ratio: 3 / 2; background: var(--surface-2); border-radius: var(--r-card); overflow: hidden; display: grid; place-items: center; }
  .sug { position: absolute; left: 10px; top: 10px; }
  .strip { display: flex; gap: 4px; overflow-x: auto; padding-bottom: 4px; }
  .cand { position: relative; flex: 0 0 64px; height: 64px; padding: 0; border: 2px solid transparent; border-radius: var(--r-ctl); overflow: hidden; background: var(--surface-2); cursor: pointer; }
  .cand.on { border-color: var(--accent); }
  .cand.used { opacity: .5; }
  .cand:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  .lr { position: absolute; left: 0; right: 0; bottom: 0; font-size: 9px; text-align: center; background: var(--warn-soft); color: var(--warning); backdrop-filter: blur(4px); }
  .sel { margin-left: 6px; }
</style>
