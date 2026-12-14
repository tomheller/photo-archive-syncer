<script lang="ts">
  import { onMount } from 'svelte';
  import Icon from './Icon.svelte';
  import FaceCrop from './FaceCrop.svelte';
  import { library } from '#lib/library.svelte';
  import { people } from '#lib/people.svelte';
  import { toasts } from '#lib/toasts.svelte';
  import { inTauri, mediaClassSet, mediaUrl, videoPrepare, thumbUrl, getDetail, type Detail } from '#lib/api';
  import { fmtBytes, fmtDateTime, DATE_SOURCE, waLabel } from '#lib/format';

  type Props = { index: number; trashView?: boolean; onclose: () => void; onindex: (i: number) => void; onfavorite: (id: number, value: boolean) => void; ontrash: (id: number) => void };
  let { index, trashView = false, onclose, onindex, onfavorite, ontrash }: Props = $props();

  let root: HTMLDivElement;
  let infoOpen = $state(false);
  let chromeVisible = $state(true);
  let idle: ReturnType<typeof setTimeout>;
  let detail = $state<Detail | null>(null);
  let drafts = $state<Record<number, string>>({});
  async function notGraphic() {
    if (!detail) return;
    try { await mediaClassSet([detail.id], null); detail = { ...detail, mediaClass: null }; toasts.show('Marked as a real photo.'); }
    catch (e) { toasts.show(String(e)); }
  }
  async function nameFace(pid: number) {
    const v = (drafts[pid] ?? '').trim();
    if (!v || !detail) return;
    try {
      await people.rename(pid, v);
      detail = { ...detail, people: detail.people?.map((x) => (x.id === pid ? { ...x, name: v } : x)) };
      toasts.show(`Named ${v}. Applies to every photo of this person.`);
    } catch (e) { toasts.show(String(e)); }
  }
  let fellBack = $state<number | null>(null); // asset id whose original failed to decode (e.g. HEIC)

  const item = $derived(library.item(index));
  // keep neighbours loaded so arrow keys never land on a blank frame
  $effect(() => library.ensure(Math.max(0, index - 3), index + 3));

  $effect(() => {
    const id = item?.id;
    detail = null;
    if (!inTauri || id === undefined) return;
    getDetail(id).then((d) => { if (item?.id === id) detail = d; }, () => {});
  });

  // Swipe sideways for the next or previous item; swipe down closes.
  let swipe: { x: number; y: number } | null = null;
  function swipeStart(e: PointerEvent) { swipe = e.pointerType === 'touch' ? { x: e.clientX, y: e.clientY } : null; }
  function swipeEnd(e: PointerEvent) {
    if (!swipe) return;
    const dx = e.clientX - swipe.x, dy = e.clientY - swipe.y;
    swipe = null;
    if (Math.abs(dx) > 60 && Math.abs(dx) > Math.abs(dy) * 1.5) go(dx < 0 ? 1 : -1);
    else if (dy > 110 && dy > Math.abs(dx) * 1.5 && !infoOpen) onclose();
  }
  function wake() {
    chromeVisible = true;
    clearTimeout(idle);
    idle = setTimeout(() => (chromeVisible = false), 2000);
  }
  onMount(() => { root.focus(); wake(); return () => clearTimeout(idle); });

  const go = (d: number) => {
    const n = index + d;
    if (n >= 0 && n < library.total) onindex(n);
  };
  // Video: a file the engine cannot decode (often HEVC from a phone) gets a converted copy; keys control playback.
  let vid = $state<HTMLVideoElement | null>(null);
  let conv = $state<{ id: number; state: 'working' | 'ready' | 'failed'; msg?: string } | null>(null);
  const SPEEDS = [0.5, 1, 1.5, 2];
  let speed = $state(Number(localStorage.getItem('pas.vspeed')) || 1);
  let toast = $state('');
  let toastT: ReturnType<typeof setTimeout> | undefined;
  function say(t: string) { toast = t; clearTimeout(toastT); toastT = setTimeout(() => (toast = ''), 1200); }
  async function convert(id: number) {
    if (conv?.id === id) return;
    conv = { id, state: 'working' };
    try { await videoPrepare(id); if (item?.id === id) conv = { id, state: 'ready' }; }
    catch (e) { if (item?.id === id) conv = { id, state: 'failed', msg: String(e) }; }
  }
  function undecodable() { if (item && item.kind === 'video' && conv?.id !== item.id) void convert(item.id); }
  function vready() {
    if (!vid) return;
    if (!root.contains(document.activeElement)) root.focus(); // the video element was replaced: keep the shortcuts working
    vid.volume = Number(localStorage.getItem('pas.vvol') ?? 1);
    vid.muted = localStorage.getItem('pas.vmuted') === '1';
    vid.playbackRate = speed;
    if (vid.videoWidth === 0) undecodable(); // audio plays but there is no picture: the video codec is unsupported
  }
  function vchange() { if (vid) { localStorage.setItem('pas.vvol', String(vid.volume)); localStorage.setItem('pas.vmuted', vid.muted ? '1' : '0'); } }
  function videoKey(e: KeyboardEvent): boolean {
    const v = vid;
    if (!v || item?.kind !== 'video') return false;
    const seek = (d: number) => { v.currentTime = Math.max(0, Math.min(v.duration || 0, v.currentTime + d)); say(`${d > 0 ? '+' : '−'}${Math.abs(d)} s`); };
    if (e.key === ' ' || e.key === 'k' || e.key === 'K') { if (v.paused) void v.play(); else v.pause(); say(v.paused ? 'Paused' : 'Playing'); }
    else if (e.key === 'j' || e.key === 'J') seek(-10);
    else if (e.key === 'l' || e.key === 'L') seek(10);
    else if (e.shiftKey && e.key === 'ArrowLeft') seek(-5);
    else if (e.shiftKey && e.key === 'ArrowRight') seek(5);
    else if (e.key === 'm' || e.key === 'M') { v.muted = !v.muted; say(v.muted ? 'Muted' : 'Sound on'); }
    else if (e.key === ',' || e.key === '.') { v.pause(); v.currentTime += e.key === '.' ? 1 / 30 : -1 / 30; }
    else if (e.key === '<' || e.key === '>') {
      const i = Math.max(0, SPEEDS.indexOf(speed)) + (e.key === '>' ? 1 : -1);
      speed = SPEEDS[Math.max(0, Math.min(SPEEDS.length - 1, i))];
      v.playbackRate = speed; localStorage.setItem('pas.vspeed', String(speed)); say(`${speed}×`);
    } else if (e.key === 'Home') { v.currentTime = 0; }
    else return false;
    return true;
  }

  function onkeydown(e: KeyboardEvent) {
    wake();
    if ((e.target as HTMLElement)?.tagName === 'INPUT' || (e.target as HTMLElement)?.tagName === 'TEXTAREA') return;
    if (videoKey(e)) { e.preventDefault(); e.stopPropagation(); return; }
    if (e.key === 'Escape') onclose();
    else if (e.key === 'ArrowLeft') go(-1);
    else if (e.key === 'ArrowRight') go(1);
    else if ((e.key === 'f' || e.key === 'F') && item) onfavorite(item.id, !item.favorite);
    else if (e.key === 'i' || e.key === 'I') infoOpen = !infoOpen;
    else if ((e.key === 'Delete' || e.key === 'Backspace') && item) ontrash(item.id);
    else return;
    e.preventDefault();
    e.stopPropagation();
  }

  const when = $derived(item ? fmtDateTime(item.takenAtUtc, item.utcOffsetMin) : null);
  const original = $derived(item && inTauri && item.kind === 'photo' && fellBack !== item.id ? mediaUrl(item.id) : item ? thumbUrl(item.id, 1024) : '');
</script>

<div class="viewer" bind:this={root} tabindex="-1" role="dialog" aria-modal="true" aria-label="Viewer" {onkeydown} onmousemove={wake} class:hide={!chromeVisible}>
  <header class="vbar">
    <button class="btn ghost icon" onclick={onclose} aria-label="Back to library" title="Back (Esc)"><svg class="i" viewBox="0 0 24 24"><path d="M15 5l-7 7 7 7" /></svg></button>
    <div class="grow">
      {#if when}<div class="h15">{when.date}</div><div class="t11 dim">{when.time}{#if index >= 0}&nbsp;· {(index + 1).toLocaleString('en')} of {library.total.toLocaleString('en')}{/if}</div>{/if}
    </div>
    {#if item}
      <button class="btn ghost icon" class:fav={item.favorite} onclick={() => onfavorite(item.id, !item.favorite)} aria-label={item.favorite ? 'Remove from favorites' : 'Add to favorites'} aria-pressed={item.favorite} title="Favorite (F)"><Icon name="heart" filled={item.favorite} /></button>
    {/if}
    {#if item}
      <button class="btn ghost" onclick={() => ontrash(item.id)} aria-label={trashView ? 'Restore from Trash' : 'Move to Trash'} title={trashView ? 'Restore' : 'Move to Trash (Delete)'}>{#if trashView}Restore{:else}<Icon name="trash" />{/if}</button>
    {/if}
    <button class="btn ghost icon" class:on={infoOpen} onclick={() => (infoOpen = !infoOpen)} aria-label="Info" aria-pressed={infoOpen} title="Info (I)"><svg class="i" viewBox="0 0 24 24"><circle cx="12" cy="12" r="8.5" /><path d="M12 11v5M12 8h.01" /></svg></button>
  </header>

  {#if item?.stackId != null && (item.stackCount ?? 0) >= 2}
    <a class="dupbar" href="/duplicates/{item.stackId}" onclick={onclose}>
      <Icon name="copy" />
      <span><b>Possible duplicate</b> · {item.stackCount} similar copies are stacked here.</span>
      <span class="go">Review copies</span>
    </a>
  {/if}

  <div class="stage" class:withinfo={infoOpen} onpointerdown={swipeStart} onpointerup={swipeEnd} onpointercancel={() => (swipe = null)} role="presentation">
    <button class="nav l" onclick={() => go(-1)} disabled={index <= 0} aria-label="Previous"><svg class="i l" viewBox="0 0 24 24"><path d="M15 5l-7 7 7 7" /></svg></button>
    {#if !item}
      <span class="spin"></span>
    {:else if item.kind === 'video' && inTauri}
      {#if conv?.id === item.id && conv.state !== 'ready'}
        <div class="vmsg">
          {#if conv.state === 'working'}<span class="spin"></span><div>Making a copy this screen can play…</div><div class="t11 dim">First time only; it can take a minute for a long clip.</div>
          {:else}<div>This video can’t be played here.</div><div class="t11 dim">{conv.msg}</div>{/if}
        </div>
      {:else}
        {#key item.id + (conv?.id === item.id ? 'w' : 'o')}<video bind:this={vid} src={conv?.id === item.id ? mediaUrl(item.id) + '/web' : mediaUrl(item.id)} controls autoplay playsinline
          poster={item.hasThumb ? thumbUrl(item.id, 1024) : undefined} onerror={undecodable} onloadedmetadata={vready} onvolumechange={vchange}><track kind="captions" /></video>{/key}
      {/if}
      {#if toast}<div class="vtoast" aria-live="polite">{toast}</div>{/if}
    {:else if inTauri}
      {#key item.id}<img src={original} alt="" onerror={() => (fellBack = item.id)} draggable="false" />{/key}
    {:else}
      <div class="mockimg" style="background:{item.bg}"></div>
    {/if}
    <button class="nav r" onclick={() => go(1)} disabled={index >= library.total - 1} aria-label="Next"><svg class="i l" viewBox="0 0 24 24"><path d="M9 5l7 7-7 7" /></svg></button>
  </div>

  {#if infoOpen && item}
    <aside class="info" aria-label="Details">
      <h3 class="h20">Details</h3>
      {#if when}
        <dl class="kv">
          <dt>Taken</dt><dd>{when.date}, {when.time}<div class="t11 dim">{DATE_SOURCE[detail?.takenAtSource ?? ''] ?? ''}</div></dd>
          {#if item.width && item.height}<dt>Size</dt><dd>{item.width} × {item.height} · {Math.max(0.1, (item.width * item.height) / 1e6).toFixed(1)} MP{#if detail} · {fmtBytes(detail.sizeBytes)}{/if}</dd>{/if}
          {#if detail?.cameraModel}<dt>Camera</dt><dd>{[detail.cameraMake, detail.cameraModel].filter(Boolean).join(' ')}</dd>{/if}
          {#each detail?.shooting ?? [] as [k, v]}<dt>{k}</dt><dd>{v}</dd>{/each}
          {#if detail?.albums?.length}<dt>Albums</dt><dd>{#each detail.albums as a, i}{#if i}, {/if}<a class="triplink" href="/albums/{a.id}" onclick={onclose}>{a.name}</a>{/each}</dd>{/if}
          {#if detail?.lat != null && detail.lon != null}<dt>Location</dt><dd>{#if detail.place}<a class="triplink" href="/search?q={encodeURIComponent(detail.place.split(', ')[0])}" onclick={onclose} title="Search this place">{detail.place}</a>{/if}<div class="t11 dim">{detail.lat.toFixed(4)}, {detail.lon.toFixed(4)}</div></dd>{/if}
          {#if detail}<dt>File</dt><dd class="t11" style="word-break:break-all">{detail.path}</dd>{/if}
        </dl>
      {/if}
      {#if detail?.mediaClass}
        <div class="fx ai g8" style="margin-top:20px"><span class="chip">Looks like {({ gif: 'a GIF', sticker: 'a sticker', screenshot: 'a screenshot', meme: 'a meme' })[detail.mediaClass]}</span>
          <button class="btn ghost sm" onclick={notGraphic}>It’s a real photo</button></div>
      {/if}
      {#if detail?.trip}
        <h4 class="up" style="margin:20px 0 8px">Trip</h4>
        <a class="t12 triplink" href="/trips/{detail.trip.id}" onclick={onclose}>{detail.trip.name}</a>
      {/if}
      {#if detail?.kind === 'photo'}
        <h4 class="up" style="margin:20px 0 8px">Looks like</h4>
        {#if detail.tags?.length}
          <div class="fx g4" style="flex-wrap:wrap">{#each detail.tags as t (t)}<a class="chip" href="/search?q={t}" onclick={onclose}>{t}</a>{/each}</div>
        {:else if detail.weakTags?.length}
          <div class="fx g4" style="flex-wrap:wrap">{#each detail.weakTags as t (t)}<a class="chip" style="opacity:.7;border-style:dashed" href="/search?q={t}" onclick={onclose}>{t}</a>{/each}</div>
          <div class="t11 dim" style="margin-top:6px">Nothing stood out clearly; these are the closest matches.</div>
        {:else}
          <div class="t12 dim">{detail.scanned ? 'No tags.' : 'Not scanned yet. Install the tagging model and run the scan in Settings.'}</div>
        {/if}
      {/if}
      {#if detail?.people?.length}
        <h4 class="up" style="margin:20px 0 8px">People</h4>
        <div class="fx wrap g8">
          {#each detail.people as p (p.face.id)}
            {#if p.name}
              <a class="pchip" href="/people/{p.id}" onclick={onclose} title={p.name}><FaceCrop face={p.face} size={256} px={24} /><span class="t12">{p.name}</span></a>
            {:else}
              <div class="nameface">
                <a class="pchip unn" href="/people/{p.id}" onclick={onclose} title="Not named yet"><FaceCrop face={p.face} size={256} px={24} /><span class="t12">Unnamed</span></a>
                <input class="nf" placeholder="Name this face" aria-label="Name this face" bind:value={drafts[p.id]} onkeydown={(e) => e.key === 'Enter' && void nameFace(p.id)} />
                {#if drafts[p.id]?.trim()}<button class="btn pri sm" onclick={() => nameFace(p.id)}>Save</button>{/if}
              </div>
            {/if}
          {/each}
        </div>
      {/if}
      {#if detail?.occurrences.length}
        <h4 class="up" style="margin:20px 0 8px">Seen in</h4>
        {#each detail.occurrences as o (o.sourcePath)}
          <div class="seen">
            {#if o.whatsapp && o.chatId != null && o.chat}<a class="triplink t12" href="/chats/{o.chatId}" onclick={onclose}><b>{o.chat}</b></a>
            {:else if o.whatsapp}<span class="t12 dim">Not in a chat yet</span>{/if}
            <div class="t12">{o.sourceName}{#if o.whatsapp} · WhatsApp{#if o.direction} · {waLabel({ direction: o.direction, owner: o.owner })}{/if}{/if}</div>
            <div class="t11 dim" style="word-break:break-all">{o.sourcePath}</div>
          </div>
        {/each}
      {/if}
    </aside>
  {/if}
</div>

<style>
  .viewer { position: fixed; inset: 0; z-index: 60; background: #0a0a0a; color: #ecebe8; display: flex; flex-direction: column; outline: none;
    --text: #ecebe8; --text-dim: #a3a29e; --surface-2: #1e1e20; --surface-3: #2a2a2d; --border: #2c2c2f; --favorite: #ff6b81; --accent: #e8b66b; --accent-soft: rgba(232,182,107,.14); }
  .vbar { position: absolute; top: 0; left: 0; right: 0; z-index: 3; display: flex; align-items: center; gap: 8px; padding: 10px 16px 28px; background: linear-gradient(rgba(10,10,10,.85) 0%, rgba(10,10,10,.6) 55%, transparent); text-shadow: 0 1px 3px rgba(0,0,0,.7); transition: opacity var(--ease-panel, 200ms); }
  .vmsg { display: flex; flex-direction: column; align-items: center; gap: 8px; color: #ecebe8; text-align: center; padding: 24px; }
  .vtoast { position: absolute; top: 50%; left: 50%; transform: translate(-50%, -50%); z-index: 3; padding: 8px 16px; border-radius: 999px; background: rgba(20,20,22,.8); color: #fff; font-size: 14px; pointer-events: none; }
  .viewer.hide .vbar, .viewer.hide .nav { opacity: 0; pointer-events: none; }
  .viewer.hide { cursor: none; }
  .dupbar { position: absolute; top: 56px; left: 50%; transform: translateX(-50%); z-index: 3; display: flex; align-items: center; gap: 10px; padding: 8px 14px; border-radius: 999px; background: rgba(30,30,32,.92); border: 1px solid #2c2c2f; color: #ecebe8; font-size: 12px; text-decoration: none; transition: opacity var(--ease-panel, 200ms); }
  .dupbar .go { color: var(--accent); font-weight: 600; }
  .dupbar:hover .go { text-decoration: underline; }
  .viewer.hide .dupbar { opacity: 0; pointer-events: none; }
  .stage { flex: 1; min-height: 0; min-width: 0; display: grid; grid-template: minmax(0, 1fr) / minmax(0, 1fr); place-items: center; overflow: hidden; position: relative; transition: margin-right var(--ease-panel, 200ms); }
  .stage.withinfo { margin-right: 320px; }
  .stage img, .stage video { width: 100%; height: 100%; object-fit: contain; min-width: 0; min-height: 0; }
  .mockimg { max-width: 100%; max-height: 100%; }
  .mockimg { width: min(80%, 120vh); aspect-ratio: 4/3; border-radius: 2px; }
  .nav { position: absolute; top: 50%; transform: translateY(-50%); width: 44px; height: 64px; display: grid; place-items: center; color: #fff; background: none; border: 0; cursor: pointer; z-index: 2; transition: opacity var(--ease-panel, 200ms); border-radius: 6px; }
  .nav:hover:not(:disabled) { background: rgba(255,255,255,.08); }
  .nav:disabled { opacity: .2; cursor: default; }
  .nav.l { left: 8px; } .nav.r { right: 8px; }
  .info { position: absolute; top: 0; right: 0; bottom: 0; width: 320px; background: #161617; border-left: 1px solid #2c2c2f; padding: 64px 20px 20px; overflow-y: auto; z-index: 2; animation: slide 200ms ease-out; }
  @keyframes slide { from { transform: translateX(24px); opacity: 0; } }
  .kv { display: grid; grid-template-columns: 72px 1fr; gap: 10px 12px; font-size: 12px; margin: 12px 0 0; }
  .kv dt { color: #a3a29e; } .kv dd { margin: 0; }
  .fav { color: var(--favorite); }
  .pchip { display: inline-flex; align-items: center; gap: 6px; padding: 3px 10px 3px 3px; border-radius: 999px; background: var(--surface-2); color: inherit; text-decoration: none; }
  .pchip:hover { background: var(--surface-3); }
  .seen { padding: 6px 0; display: flex; flex-direction: column; gap: 2px; }
  .seen + .seen { border-top: 1px solid var(--border); }
  .triplink { color: var(--accent); text-decoration: none; } .triplink:hover { text-decoration: underline; }
  .btn { height: 32px; min-width: 32px; padding: 0 8px; gap: 6px; display: inline-flex; align-items: center; justify-content: center; border-radius: 6px; border: 1px solid transparent; background: none; color: inherit; cursor: pointer; }
  .btn:hover { background: rgba(255,255,255,.1); } .btn.on { background: var(--accent-soft); border-color: var(--accent); }
  @media (prefers-reduced-motion: reduce) { .info { animation: none; } }
  .stage { touch-action: pan-y; }
  @media (max-width: 760px) {
    .vbar { padding: 8px 8px 8px 4px; gap: 2px; }
    .stage.withinfo { margin-right: 0; }
    .nav { display: none; } /* swipe instead */
    .info { top: auto; left: 0; right: 0; bottom: 0; width: auto; max-height: 62dvh; padding: 18px 16px calc(20px + env(safe-area-inset-bottom)); border-left: 0; border-top: 1px solid #2c2c2f; border-radius: 16px 16px 0 0; animation: rise 200ms ease-out; }
    .dupbar { max-width: calc(100vw - 24px); top: 52px; }
    .dupbar span:nth-child(2) { display: none; }
  }
  @keyframes rise { from { transform: translateY(24px); opacity: 0; } }
  .nameface { display: flex; align-items: center; gap: 6px; width: 100%; }
  .nf { flex: 1; min-width: 0; height: 28px; padding: 0 8px; border-radius: 6px; background: var(--surface-2); border: 1px solid var(--border); color: inherit; font: inherit; font-size: 12px; }
  .nf:focus { outline: none; border-color: var(--accent); }
</style>
