<script lang="ts">
  import { onMount } from 'svelte';
  import MediaThumb from '#lib/components/MediaThumb.svelte';
  import Icon from '#lib/components/Icon.svelte';
  import { dateReview } from '#lib/datereview.svelte';
  import { toasts } from '#lib/toasts.svelte';
  import { fmtDateTime } from '#lib/format';
  import type { GuessedItem } from '#lib/api';

  type Why = GuessedItem['source'];
  const WHY: Record<Why, { label: string; text: string }> = {
    mtime: { label: 'File time', text: 'Nothing in the file or its export says when it was taken, so the date is when the file was last saved.' },
    video_meta: { label: 'Video tag', text: 'The video\'s own tag, which is often when it was saved or exported rather than when it was filmed.' },
    filename: { label: 'File name', text: 'Read from the file name. Only the day is known, so the time is set to noon.' }
  };

  onMount(() => void dateReview.load().then(() => (loaded = true)));
  let loaded = $state(false);
  let why = $state<Why | undefined>(undefined);
  let picked = $state(new Set<number>());
  /** Edited date per item, `YYYY-MM-DDTHH:MM`; absent = untouched. */
  let draft = $state<Record<number, string>>({});
  let bulk = $state('');
  let busy = $state(false);

  const o = $derived(dateReview.overview);
  const shown = $derived((o?.items ?? []).filter((i) => !why || i.source === why));
  const tabs = $derived([
    { id: undefined as Why | undefined, label: 'All', n: o?.items.length ?? 0 },
    { id: 'mtime' as Why, label: WHY.mtime.label, n: o?.mtime ?? 0 },
    { id: 'filename' as Why, label: WHY.filename.label, n: o?.filename ?? 0 },
    { id: 'video_meta' as Why, label: WHY.video_meta.label, n: o?.videoMeta ?? 0 }
  ].filter((t) => t.id === undefined || t.n > 0));

  const local = (i: GuessedItem) => new Date((i.takenAtUtc + i.utcOffsetMin * 60) * 1000).toISOString().slice(0, 16);
  const value = (i: GuessedItem) => draft[i.id] ?? local(i);
  const changed = (i: GuessedItem) => draft[i.id] !== undefined && draft[i.id] !== local(i);
  const n = (v: number) => v.toLocaleString('en');

  function toggle(id: number) {
    const s = new Set(picked);
    s.has(id) ? s.delete(id) : s.add(id);
    picked = s;
  }
  const allPicked = $derived(shown.length > 0 && shown.every((i) => picked.has(i.id)));
  const pickAll = () => (picked = allPicked ? new Set() : new Set(shown.map((i) => i.id)));

  async function apply(ids: number[], when?: string) {
    if (!ids.length || busy) return;
    busy = true;
    try {
      await dateReview.set(ids, when);
      picked = new Set([...picked].filter((id) => !ids.includes(id)));
      for (const id of ids) delete draft[id];
      toasts.show(when ? `Date set for ${n(ids.length)} ${ids.length === 1 ? 'item' : 'items'}` : `Kept the date of ${n(ids.length)} ${ids.length === 1 ? 'item' : 'items'}`);
    } catch (e) {
      toasts.show(`Could not save: ${e}`);
    } finally {
      busy = false;
    }
  }
</script>

<header class="top">
  <div class="ttl"><h1 class="h20">Review dates</h1>{#if o}<span class="dim t12">{o.items.length === 0 ? 'Nothing to review' : `${n(o.items.length)} to check`}</span>{/if}</div>
  <div class="grow"></div>
  {#if picked.size}
    <span class="t12 dim">{n(picked.size)} selected</span>
    <input class="inp bulk" type="datetime-local" bind:value={bulk} aria-label="Date for the selected items" />
    <button class="btn pri" disabled={!bulk || busy} onclick={() => apply([...picked], bulk)}>Set date</button>
    <button class="btn" disabled={busy} onclick={() => apply([...picked])}>Looks right</button>
  {/if}
</header>

<div class="content">
  <div class="scroller">
    <div class="page-in" style="max-width:980px;margin:0 auto">
      {#if !loaded}
        <div class="col g8">{#each [0, 1, 2] as i (i)}<div class="card" style="height:96px"></div>{/each}</div>
      {:else if !o || o.items.length === 0}
        <div style="text-align:center;margin:10vh auto;max-width:420px">
          <h2 class="h20">Every date is accounted for</h2>
          <p class="dim" style="margin:8px 0 0">Each photo and video has a date from its own data or one you set.</p>
        </div>
      {:else}
        <p class="dim lead">These were dated by a guess, because the file carried no capture time. Check each one: fix the date, or say it is right. Either way it leaves this list and is never guessed again.</p>
        <div class="fx jb ai wrap g12" style="margin-bottom:12px">
          <div class="fx wrap g8" role="group" aria-label="How the date was guessed">
            {#each tabs as t (t.label)}
              <button class="chip" class:on={why === t.id} aria-pressed={why === t.id} onclick={() => { why = t.id; picked = new Set(); }}>{t.label} · {n(t.n)}</button>
            {/each}
          </div>
          <label class="fx ai g8 t12 dim"><input type="checkbox" checked={allPicked} onchange={pickAll} /> Select all shown</label>
        </div>
        {#if why}<p class="t12 dim" style="margin:0 0 12px">{WHY[why].text}</p>{/if}
        <ul class="col g8 rows">
          {#each shown as i (i.id)}
            {@const f = fmtDateTime(i.takenAtUtc, i.utcOffsetMin)}
            <li class="card row" class:sel={picked.has(i.id)}>
              <input type="checkbox" checked={picked.has(i.id)} onchange={() => toggle(i.id)} aria-label="Select {i.name}" />
              <div class="th tile"><MediaThumb id={i.id} hasThumb={i.hasThumb} bg={i.bg} />{#if i.kind === 'video'}<span class="vid"><Icon name="play" /></span>{/if}</div>
              <div class="grow col g4 info">
                <div class="b nm" title={i.name}>{i.name}</div>
                <div class="t12">Now {f.date.replace(/^\w+, /, "")}, {f.time}</div>
                {#if i.folder}<div class="t12 dim">From the folder “{i.folder}”</div>{/if}
                <div><span class="chip warn" title={WHY[i.source].text}>Guessed from {WHY[i.source].label.toLowerCase()}</span></div>
              </div>
              <div class="fx ai g8 acts">
                <input class="inp when" type="datetime-local" value={value(i)} oninput={(e) => (draft[i.id] = e.currentTarget.value)} aria-label="Date taken for {i.name}" />
                <button class="btn pri" disabled={!changed(i) || busy} onclick={() => apply([i.id], draft[i.id])}>Set date</button>
                <button class="btn" disabled={busy} onclick={() => apply([i.id])} title="Keep this date and stop guessing">Looks right</button>
              </div>
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  </div>
</div>

<style>
  .scroller { position: absolute; inset: 0; overflow-y: auto; }
  .lead { margin: 0 0 16px; max-width: 70ch; }
  .rows { list-style: none; padding: 0; margin: 0; }
  .row { display: flex; align-items: center; gap: 14px; padding: 10px 14px 10px 12px; }
  .row.sel { border-color: var(--accent); background: var(--accent-soft); }
  .th { width: 84px; flex: none; }
  .vid { position: absolute; inset: auto 4px 4px auto; width: 20px; height: 20px; display: grid; place-items: center; border-radius: 50%; background: rgba(10, 10, 10, .66); color: #fff; }
  .vid :global(.i) { width: 10px; height: 10px; fill: currentColor; }
  .info { min-width: 0; }
  .nm { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .when { width: 200px; }
  .bulk { width: 200px; }
  input[type='checkbox'] { accent-color: var(--accent); }
</style>
