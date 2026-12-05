<script lang="ts">
  import { inTauri, mediaUrl, thumbUrl, type DupMember } from '#lib/api';
  import { fmtBytes, fmtDateTime } from '#lib/format';
  import Icon from './Icon.svelte';

  export type View = { s: number; x: number; y: number };
  type Props = { member: DupMember; view: View; keep: boolean; recommended: boolean; reason: string; index: number; onkeep: () => void };
  let { member, view = $bindable(), keep, recommended, reason, index, onkeep }: Props = $props();

  let vp: HTMLDivElement;
  let drag: { x: number; y: number } | null = null;
  let fallback = $state(false);
  const n = (v: number | null) => (v ?? 0).toLocaleString('en');
  const when = $derived(fmtDateTime(member.takenAtUtc, member.utcOffsetMin));

  // Both panes share one `view`, so zooming or panning either one moves them together (synced zoom/pan).
  function clamp(v: View): View {
    const w = vp.clientWidth, h = vp.clientHeight;
    const s = Math.min(8, Math.max(1, v.s));
    return { s, x: Math.min(0, Math.max(w * (1 - s), v.x)), y: Math.min(0, Math.max(h * (1 - s), v.y)) };
  }
  function zoomAt(px: number, py: number, factor: number) {
    const s = Math.min(8, Math.max(1, view.s * factor));
    const k = s / view.s;
    view = clamp({ s, x: px - (px - view.x) * k, y: py - (py - view.y) * k });
  }
  function wheel(e: WheelEvent) {
    e.preventDefault();
    const r = vp.getBoundingClientRect();
    zoomAt(e.clientX - r.left, e.clientY - r.top, Math.exp(-e.deltaY * 0.0015));
  }
  function down(e: PointerEvent) {
    if (view.s <= 1) return;
    drag = { x: e.clientX, y: e.clientY };
    vp.setPointerCapture(e.pointerId);
  }
  function move(e: PointerEvent) {
    if (!drag) return;
    view = clamp({ ...view, x: view.x + e.clientX - drag.x, y: view.y + e.clientY - drag.y });
    drag = { x: e.clientX, y: e.clientY };
  }
  function dbl(e: MouseEvent) {
    const r = vp.getBoundingClientRect();
    if (view.s > 1) view = { s: 1, x: 0, y: 0 };
    else zoomAt(e.clientX - r.left, e.clientY - r.top, 3);
  }
  function key(e: KeyboardEvent) {
    if (e.key === '+' || e.key === '=') zoomAt(vp.clientWidth / 2, vp.clientHeight / 2, 1.5);
    else if (e.key === '-') zoomAt(vp.clientWidth / 2, vp.clientHeight / 2, 1 / 1.5);
    else if (e.key === '0') view = { s: 1, x: 0, y: 0 };
    else return;
    e.preventDefault();
  }
  // wheel must be non-passive to stop the page scrolling while zooming
  $effect(() => {
    vp.addEventListener('wheel', wheel, { passive: false });
    return () => vp.removeEventListener('wheel', wheel);
  });
</script>

<div class="pane" class:keep>
  <div class="vp" bind:this={vp} class:zoomed={view.s > 1} onpointerdown={down} onpointermove={move} onpointerup={() => (drag = null)} ondblclick={dbl} onkeydown={key} role="slider" aria-valuemin="1" aria-valuemax="8" aria-valuenow={Math.round(view.s * 10) / 10} aria-label="Zoom copy {index + 1}, {n(member.width)} by {n(member.height)} pixels. Scroll or use plus and minus to zoom, drag to pan." tabindex="0">
    <div class="layer" style="transform:translate({view.x}px,{view.y}px) scale({view.s})">
      {#if inTauri}
        <img src={fallback || !member.assetId ? thumbUrl(member.assetId, 1024) : mediaUrl(member.assetId)} alt="" draggable="false" onerror={() => (fallback = true)} />
      {:else}
        <div class="mock" style="background:{member.bg}"></div>
      {/if}
    </div>
    <span class="dims">{n(member.width)} × {n(member.height)}</span>
  </div>

  <div class="meta">
    <label class="pick">
      <input type="radio" name="keep" checked={keep} onchange={onkeep} />
      <span class="b">Keep this one</span>
      {#if recommended}<span class="chip ok">Recommended</span>{/if}
    </label>
    {#if recommended}<div class="t12 dim">{reason}</div>{/if}
    <div class="t12">{n(member.width)} × {n(member.height)} · {fmtBytes(member.sizeBytes)}</div>
    <div class="t12 dim">{when.date}, {when.time}</div>
    <div class="fx wrap g4">
      {#if member.hasLocation}<span class="chip"><Icon name="map" />Has location</span>{:else}<span class="chip faint">No location</span>{/if}
      {#if member.favorite}<span class="chip" style="color:var(--favorite)"><Icon name="heart" filled />Favorite</span>{/if}
    </div>
    <div class="t11 dim">Seen in: {member.sources.join(' · ') || 'unknown'}</div>
  </div>
</div>

<style>
  .pane { display: flex; flex-direction: column; min-width: 0; min-height: 0; background: var(--surface-1); border: 1px solid var(--border); border-radius: var(--r-card); overflow: hidden; }
  .pane.keep { border-color: var(--accent); box-shadow: 0 0 0 1px var(--accent); }
  .vp { position: relative; flex: 1; min-height: 160px; overflow: hidden; background: #0a0a0a; cursor: zoom-in; touch-action: none; }
  .vp.zoomed { cursor: grab; }
  .layer { position: absolute; inset: 0; transform-origin: 0 0; will-change: transform; }
  .layer img { width: 100%; height: 100%; object-fit: contain; display: block; user-select: none; }
  .mock { position: absolute; inset: 8%; border-radius: 2px; }
  .dims { position: absolute; left: 8px; bottom: 8px; padding: 2px 8px; border-radius: 999px; background: rgba(10,10,10,.66); color: #fff; font-size: 11px; pointer-events: none; }
  .meta { padding: 12px 14px 14px; display: flex; flex-direction: column; gap: 6px; border-top: 1px solid var(--border); }
  .pick { display: flex; align-items: center; flex-wrap: wrap; gap: 4px 8px; cursor: pointer; }
  .pick input { accent-color: var(--accent); width: 16px; height: 16px; margin: 0; }
</style>
