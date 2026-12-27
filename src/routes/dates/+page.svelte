<script lang="ts">
  import { onMount } from 'svelte';
  import MediaThumb from '#lib/components/MediaThumb.svelte';
  import Icon from '#lib/components/Icon.svelte';
  import { dateReview } from '#lib/datereview.svelte';
  import { toasts } from '#lib/toasts.svelte';
  import { fmtDateTime } from '#lib/format';
  import type { GuessedItem } from '#lib/api';

  type Why = GuessedItem['source'];
  const WHY: Record<Why, { label: string; short: string; text: string; level: number }> = {
    mtime: { label: 'File time', short: 'File time only', level: 1, text: 'Nothing in the file or its export says when it was taken, so the date is when the file was last saved. This is the least reliable guess.' },
    video_meta: { label: 'Video tag', short: 'From the video tag', level: 2, text: 'The video\'s own tag, which is often when it was saved or exported rather than when it was filmed.' },
    filename: { label: 'File name', short: 'From the file name', level: 2, text: 'Read from the file name. Only the day is known, so the time is set to noon.' }
  };

  let loaded = $state(false);
  let started = $state(0);
  onMount(() => void dateReview.load().then(() => { loaded = true; started = dateReview.total; }));
  let why = $state<Why | undefined>(undefined);
  let cur = $state<number | null>(null);
  let picked = $state(new Set<number>());
  let busy = $state(false);
  let editing = $state(false);
  let bulkOpen = $state(false);
  let dDate = $state(''); // YYYY-MM-DD
  let dTime = $state('12:00');

  const o = $derived(dateReview.overview);
  const shown = $derived((o?.items ?? []).filter((i) => !why || i.source === why));
  const item = $derived(shown.find((i) => i.id === cur) ?? shown[0] ?? null);
  const idx = $derived(item ? shown.indexOf(item) : -1);
  const prev = $derived(idx > 0 ? shown[idx - 1] : null);
  const tabs = $derived([
    { id: undefined as Why | undefined, label: 'All', n: o?.items.length ?? 0 },
    { id: 'mtime' as Why, label: WHY.mtime.label, n: o?.mtime ?? 0 },
    { id: 'filename' as Why, label: WHY.filename.label, n: o?.filename ?? 0 },
    { id: 'video_meta' as Why, label: WHY.video_meta.label, n: o?.videoMeta ?? 0 }
  ].filter((t) => t.id === undefined || t.n > 0));
  const n = (v: number) => v.toLocaleString('en');
  const localIso = (i: GuessedItem) => new Date((i.takenAtUtc + i.utcOffsetMin * 60) * 1000).toISOString().slice(0, 16);
  const when = (i: GuessedItem) => { const f = fmtDateTime(i.takenAtUtc, i.utcOffsetMin); return `${f.date.replace(/^\w+, /, '')}, ${f.time}`; };

  function openEdit(base?: string) {
    if (!item) return;
    const v = base ?? localIso(item);
    dDate = v.slice(0, 10); dTime = v.slice(11, 16);
    editing = true;
  }
  function shiftDay(d: number) {
    if (!dDate) return; // the field was cleared
    const t = new Date(dDate + 'T00:00:00Z'); t.setUTCDate(t.getUTCDate() + d);
    dDate = t.toISOString().slice(0, 10);
  }
  async function apply(ids: number[], when?: string) {
    if (!ids.length || busy) return;
    busy = true;
    const nextId = shown.find((i) => !ids.includes(i.id) && shown.indexOf(i) > Math.max(0, idx))?.id ?? shown.find((i) => !ids.includes(i.id))?.id ?? null;
    try {
      await dateReview.set(ids, when);
      picked = new Set([...picked].filter((id) => !ids.includes(id)));
      editing = bulkOpen = false;
      cur = nextId;
      toasts.show(when ? `Date set for ${n(ids.length)} ${ids.length === 1 ? 'item' : 'items'}` : `Kept the date of ${n(ids.length)} ${ids.length === 1 ? 'item' : 'items'}`);
    } catch (e) { toasts.show(`Could not save: ${e}`); }
    finally { busy = false; }
  }
  function toggle(id: number) { const s = new Set(picked); s.has(id) ? s.delete(id) : s.add(id); picked = s; }
  function onkey(e: KeyboardEvent) {
    if ((e.target as HTMLElement)?.closest('input,textarea') || !shown.length) return;
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); cur = shown[Math.min(shown.length - 1, Math.max(0, idx + (e.key === 'ArrowDown' ? 1 : -1)))].id; }
    else if (e.key === 'Escape') { editing = bulkOpen = false; picked = new Set(); }
  }
</script>

<svelte:window onkeydown={onkey} />

<header class="top">
  <div class="ttl"><h1 class="h20">Review dates</h1>{#if o}<span class="dim t12">{o.items.length === 0 ? 'Nothing to review' : `${n(o.items.length)} to check`}</span>{/if}</div>
</header>

<div class="content">
  {#if !loaded}
    <div style="padding:24px"><div class="card" style="height:96px"></div></div>
  {:else if !o || o.items.length === 0}
    <div class="done">
      <div class="ok"><Icon name="check" size="xl" /></div>
      <h2 class="serif" style="font-size:26px;font-weight:400;margin:6px 0 0">{started > 0 ? 'All dates checked' : 'Every date is accounted for'}</h2>
      <p class="dim" style="margin:0;max-width:420px">{started > 0 ? `You went through ${n(started)} ${started === 1 ? 'item' : 'items'}. None of them will be guessed again.` : 'Each photo and video has a date from its own data or one you set.'}</p>
      <a class="btn pri lg" href="/" style="margin-top:12px">Back to the library</a>
    </div>
  {:else}
    <div class="two">
      <aside class="left">
        <p class="dim t12 lead">These were dated by a guess, because the file carried no capture time. Check each one. It leaves this list either way and is never guessed again.</p>
        <div class="fx wrap g8" role="group" aria-label="How the date was guessed" style="padding:0 12px 8px">
          {#each tabs as t (t.label)}
            <button class="chip" class:on={why === t.id} aria-pressed={why === t.id} onclick={() => { why = t.id; picked = new Set(); cur = null; }}>{t.label} · {n(t.n)}</button>
          {/each}
        </div>
        <div class="rows">
          {#each shown as i (i.id)}
            <div class="drow" class:cur={item?.id === i.id} role="button" tabindex="-1" onclick={() => { cur = i.id; editing = false; }} onkeydown={() => {}}>
              <input type="checkbox" checked={picked.has(i.id)} onclick={(e) => e.stopPropagation()} onchange={() => toggle(i.id)} aria-label="Select {i.name}" style="accent-color:var(--accent)" />
              <div class="th tile"><MediaThumb id={i.id} hasThumb={i.hasThumb} bg={i.bg} /></div>
              <div class="grow" style="min-width:0"><div class="b nm" title={i.name}>{i.name}</div><div class="t12 dim">{when(i)}</div></div>
              <span class="chip" style="height:18px;padding:0 6px;font-size:11px">{WHY[i.source].label}</span>
            </div>
          {/each}
        </div>
      </aside>
      <section class="right">
        {#if item}
          <div class="big tile"><MediaThumb id={item.id} hasThumb={item.hasThumb} bg={item.bg} size={1024} fit="contain" /></div>
          <div class="info">
            <div class="b" style="word-break:break-all">{item.name}</div>
            {#if item.folder}<div class="t12 dim">From the folder “{item.folder}”</div>{/if}
            <div class="fx ai g12" style="margin-top:10px">
              <span class="rel" class:low={WHY[item.source].level < 2}><b>{#each [1, 2, 3] as k (k)}<i class:on={k <= WHY[item.source].level}></i>{/each}</b>{WHY[item.source].short}</span>
            </div>
            <p class="t12 dim" style="margin:6px 0 0;max-width:60ch">{WHY[item.source].text}</p>
            <div class="cur-date"><span class="t11 faint up">Currently</span><div class="serif" style="font-size:22px">{when(item)}</div></div>
            <div class="fx ai g8 wrap" style="margin-top:12px;position:relative">
              <button class="btn pri" disabled={busy} onclick={() => apply([item.id])}><Icon name="check" />Looks right</button>
              <button class="btn" disabled={busy} onclick={() => openEdit()}><Icon name="calendar" />Edit date…</button>
              {#if editing}
                <div class="pop datepop" role="dialog" aria-label="Edit date">
                  <div class="fx ai g8"><button class="btn icon" aria-label="One day earlier" onclick={() => shiftDay(-1)}><Icon name="chevl" /></button>
                    <input class="inp" type="date" bind:value={dDate} aria-label="Date" /><button class="btn icon" aria-label="One day later" onclick={() => shiftDay(1)}><Icon name="chevr" /></button></div>
                  <div class="fx ai g8" style="margin-top:8px"><span class="t12 dim">Time</span><input class="inp" type="time" bind:value={dTime} aria-label="Time" /></div>
                  {#if prev}<button class="btn ghost sm" style="margin-top:8px" onclick={() => { dDate = localIso(prev).slice(0, 10); }}>Same day as the previous photo</button>{/if}
                  <div class="fx g8" style="margin-top:12px;justify-content:flex-end"><button class="btn" onclick={() => (editing = false)}>Cancel</button><button class="btn pri" disabled={!dDate || !dTime || busy} onclick={() => apply([item.id], `${dDate}T${dTime}`)}>Set date</button></div>
                </div>
              {/if}
            </div>
            <p class="t11 faint" style="margin-top:16px">↑ ↓ moves between photos. After you decide, the next one opens.</p>
          </div>
        {/if}
      </section>
    </div>
    {#if picked.size}
      <div class="selbar" role="toolbar" aria-label="Selected items">
        <span class="t13">{n(picked.size)} selected</span>
        <button class="btn pri" onclick={() => { dDate = (item ? localIso(item) : '').slice(0, 10); dTime = '12:00'; bulkOpen = !bulkOpen; }}>Set one date…</button>
        <button class="btn" disabled={busy} onclick={() => apply([...picked])}>Looks right</button>
        <button class="btn ghost" onclick={() => (picked = new Set())}>Clear</button>
        {#if bulkOpen}
          <div class="pop datepop up-pop" role="dialog" aria-label="Date for the selection">
            <div class="fx ai g8"><input class="inp" type="date" bind:value={dDate} aria-label="Date" /><input class="inp" type="time" bind:value={dTime} aria-label="Time" /></div>
            <div class="fx g8" style="margin-top:12px;justify-content:flex-end"><button class="btn" onclick={() => (bulkOpen = false)}>Cancel</button><button class="btn pri" disabled={!dDate || !dTime || busy} onclick={() => apply([...picked], `${dDate}T${dTime}`)}>Set date</button></div>
          </div>
        {/if}
      </div>
    {/if}
  {/if}
</div>

<style>
  .two { position: absolute; inset: 0; display: grid; grid-template-columns: 420px 1fr; }
  .left { display: flex; flex-direction: column; min-height: 0; border-right: 1px solid var(--border); }
  .lead { margin: 0; padding: 14px 12px 10px; }
  .rows { flex: 1; min-height: 0; overflow-y: auto; padding: 0 6px 80px; }
  .drow .th { position: relative; }
  .nm { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .right { padding: 20px 28px; overflow-y: auto; display: flex; flex-direction: column; gap: 16px; }
  .big { position: relative; height: min(52vh, 520px); flex: none; }
  .cur-date { margin-top: 14px; }
  .up { text-transform: uppercase; letter-spacing: .06em; }
  .datepop { position: absolute; left: 0; top: 44px; width: 300px; padding: 14px; z-index: 30; }
  .up-pop { top: auto; bottom: 52px; left: 50%; transform: translateX(-50%); }
  .done { display: flex; flex-direction: column; align-items: center; gap: 8px; margin: 14vh auto; text-align: center; }
  .ok { width: 56px; height: 56px; border-radius: 50%; display: grid; place-items: center; background: var(--accent-soft); color: var(--accent); }
</style>
