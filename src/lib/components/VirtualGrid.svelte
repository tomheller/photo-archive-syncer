<script lang="ts">
  import { tick, untrack } from 'svelte';
  import Tile from './Tile.svelte';
  import Scrubber from './Scrubber.svelte';
  import { library } from '#lib/library.svelte';
  import { ui } from '#lib/ui.svelte';
  import { buildLayout, visibleRuns, sectionAt, itemRect, anchorIndexAt, moveFocus } from '#lib/grid';
  import { sectionLabel, countLabel } from '#lib/format';
  import type { Granularity } from '#lib/api';

  type Props = {
    zoom: Granularity;
    cols: number;
    selected: Set<number>;
    focusIndex: number;
    showWa?: boolean;
    selectMode?: boolean;
    onopen: (index: number) => void;
    ontoggle: (id: number) => void;
    onfavorite: (id: number, value: boolean) => void;
    onstack?: (groupId: number) => void;
    /** Custom section heading (trip days). */
    labelFor?: (key: string) => string;
    onescape?: () => void;
    ondelete?: () => void;
  };
  let { zoom, cols, selected, focusIndex = $bindable(0), showWa = true, selectMode = false, onopen, ontoggle, onfavorite, onstack, labelFor, onescape, ondelete }: Props = $props();

  // left gutter; right gutter holds the scrubber
  const SIDE_L = $derived(ui.phone ? 6 : 20), SIDE_R = $derived(ui.phone ? 34 : 52);
  let scroller: HTMLDivElement;
  let cw = $state(0);
  let viewH = $state(0);
  let scrollTop = $state(0);
  let raf = 0;

  const headerH = $derived(zoom === 'year' ? 72 : 56);
  const contentW = $derived(Math.max(100, cw - SIDE_L - SIDE_R));
  const layout = $derived(buildLayout(library.sections, contentW, cols, headerH));

  const overscan = $derived(viewH * 1.5);
  const runs = $derived(visibleRuns(layout, scrollTop - overscan, scrollTop + viewH + overscan));
  const visible = $derived.by(() => {
    const out: number[] = [];
    for (const r of runs) for (let i = r.from; i <= r.to; i++) out.push(i);
    return out;
  });

  // Load the pages under the viewport.
  $effect(() => {
    void library.tick; // a refresh leaves old pages in place; this refetches them
    if (runs.length) library.ensure(runs[0].from, runs[runs.length - 1].to);
  });

  // Section headers: pinned one for the section at the top, plus absolute ones for sections starting below it.
  const curSec = $derived(sectionAt(layout, scrollTop));
  const lastSec = $derived(sectionAt(layout, scrollTop + viewH));
  const following = $derived.by(() => {
    const out = [];
    for (let i = Math.max(0, curSec + 1); i <= lastSec; i++) out.push(layout.sections[i]);
    return out;
  });
  const pinnedY = $derived.by(() => {
    const next = layout.sections[curSec + 1];
    return next ? Math.min(0, next.top - scrollTop - headerH) : 0;
  });

  // Tiles sliding under a resting pointer would each light up and go dark again, which looks like flashing.
  let still: ReturnType<typeof setTimeout> | undefined;
  function onscroll() {
    if (still) clearTimeout(still); else scroller.classList.add('moving');
    still = setTimeout(() => { still = undefined; scroller?.classList.remove('moving'); }, 150);
    if (raf) return;
    raf = requestAnimationFrame(() => {
      raf = 0;
      scrollTop = scroller.scrollTop;
      anchor = anchorIndexAt(layout, scrollTop);
    });
  }

  // Keep your place when the grid reflows (zoom level, tile size, window width): re-anchor on the same photo.
  let anchor = 0;
  let shape = '';
  $effect(() => {
    const s = `${library.granularity}|${layout.cols}|${Math.round(layout.tile)}|${headerH}`;
    void library.sections;
    untrack(() => {
      if (shape && s !== shape) {
        const a = anchor;
        void tick().then(() => {
          const r = itemRect(layout, a);
          if (r) {
            scroller.scrollTop = Math.max(0, r.y - headerH);
            scrollTop = scroller.scrollTop;
          }
        });
      }
      shape = s;
    });
  });

  export function scrollToY(y: number) {
    scroller.scrollTop = y;
    scrollTop = scroller.scrollTop;
  }

  function reveal(index: number) {
    const r = itemRect(layout, index);
    if (!r) return;
    if (r.y < scrollTop + headerH + 4) scrollToY(r.y - headerH - 8);
    else if (r.y + r.size > scrollTop + viewH - 4) scrollToY(r.y + r.size - viewH + 8);
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    if (['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', 'PageUp', 'PageDown', 'Home', 'End'].includes(e.key)) {
      e.preventDefault();
      const rows = Math.max(1, Math.floor(viewH / (layout.tile + layout.gap)) - 1);
      focusIndex = moveFocus(layout, focusIndex, e.key, rows);
      reveal(focusIndex);
      return;
    }
    const it = library.item(focusIndex);
    if (e.key === 'Enter' && it) { e.preventDefault(); onopen(focusIndex); }
    else if (e.key === ' ' && it) { e.preventDefault(); ontoggle(it.id); }
    else if ((e.key === 'f' || e.key === 'F') && it) { e.preventDefault(); onfavorite(it.id, !it.favorite); }
    else if ((e.key === 's' || e.key === 'S') && it?.stackId != null) { e.preventDefault(); onstack?.(it.stackId); }
    else if (e.key === 'Delete' || e.key === 'Backspace') { e.preventDefault(); ondelete?.(); }
    else if (e.key === 'Escape') onescape?.();
  }

  // One delegated handler instead of three listeners per tile.
  // Touch: press and hold selects, like in a phone gallery. The tap that ends the hold must not also open the photo.
  let hold: { timer: ReturnType<typeof setTimeout>; x: number; y: number } | null = null;
  let held = false;
  function cancelHold() { if (hold) clearTimeout(hold.timer); hold = null; }
  function onpointerdown(e: PointerEvent) {
    held = false;
    if (e.pointerType !== 'touch') return;
    const tile = (e.target as HTMLElement).closest<HTMLElement>('[data-i]');
    const it = tile ? library.item(Number(tile.dataset.i)) : undefined;
    if (!it) return;
    cancelHold();
    hold = { x: e.clientX, y: e.clientY, timer: setTimeout(() => { held = true; hold = null; navigator.vibrate?.(12); ontoggle(it.id); }, 450) };
  }
  function onpointermove(e: PointerEvent) { if (hold && Math.hypot(e.clientX - hold.x, e.clientY - hold.y) > 8) cancelHold(); }
  function onclick(e: MouseEvent) {
    if (held) { held = false; return; }
    const tile = (e.target as HTMLElement).closest<HTMLElement>('[data-i]');
    if (!tile) return;
    const index = Number(tile.dataset.i);
    const it = library.item(index);
    if (!it) return;
    focusIndex = index;
    const act = (e.target as HTMLElement).closest<HTMLElement>('[data-act]')?.dataset.act;
    if (act === 'favorite') onfavorite(it.id, !it.favorite);
    else if (act === 'stack' && it.stackId != null) onstack?.(it.stackId);
    else if (act === 'select' || e.ctrlKey || e.metaKey || selectMode || selected.size > 0) ontoggle(it.id);
    else onopen(index);
  }
</script>

<div class="vg" id="timeline-grid">
  <div
    class="vgs"
    bind:this={scroller}
    bind:clientWidth={cw}
    bind:clientHeight={viewH}
    {onscroll}
    {onkeydown}
    {onclick}
    {onpointerdown}
    {onpointermove}
    onpointerup={cancelHold}
    onpointercancel={cancelHold}
    oncontextmenu={(e) => { if ((e as unknown as PointerEvent).pointerType === 'touch') e.preventDefault(); }}
    tabindex="0"
    role="grid"
    aria-label="Photos and videos"
    aria-rowcount={Math.ceil(layout.total / layout.cols)}
  >
    <div class="vgc" style="height:{layout.height}px;margin:0 {SIDE_R}px 0 {SIDE_L}px">
      {#each following as s (s.key)}
        <div class="sec" class:y={zoom === 'year'} style="position:absolute;left:0;right:0;top:{s.top}px;height:{headerH}px">
          <h2>{labelFor ? labelFor(s.key) : sectionLabel(s.key, zoom)}</h2><span class="cnt">{countLabel(library.sections[s.index].photos, library.sections[s.index].videos)}</span>
        </div>
      {/each}
      {#each visible as i (i)}
        {@const r = itemRect(layout, i)}
        {#if r}<Tile item={library.item(i)} index={i} x={r.x} y={r.y} size={r.size} selected={library.item(i) ? selected.has(library.item(i)!.id) : false} focused={i === focusIndex} {showWa} />{/if}
      {/each}
    </div>
  </div>

  {#if layout.sections[curSec]}
    {@const s = layout.sections[curSec]}
    <div class="sec pin" class:y={zoom === 'year'} style="left:{SIDE_L}px;right:{SIDE_R}px;height:{headerH}px;transform:translateY({pinnedY}px)">
      <h2>{labelFor ? labelFor(s.key) : sectionLabel(s.key, zoom)}</h2><span class="cnt">{countLabel(library.sections[curSec].photos, library.sections[curSec].videos)}</span>
    </div>
  {/if}

  <Scrubber {layout} {zoom} {scrollTop} {viewH} onseek={scrollToY} />
</div>

<style>
  .vg { position: absolute; inset: 0; overflow: hidden; }
  .vgs { position: absolute; inset: 0; overflow-y: auto; overflow-x: hidden; scrollbar-width: none; outline: none; }
  .vgs::-webkit-scrollbar { display: none; }
  .vgc { position: relative; }
  .vgs:global(.moving) .vgc { pointer-events: none; }
  .vg :global(.sec) { box-sizing: border-box; padding: 0 0 10px; align-items: flex-end; background: var(--bg); }
  .vg :global(.sec.pin) { position: absolute; top: 0; z-index: 4; pointer-events: none; box-sizing: border-box; max-width: calc(100% - 20px - 52px); }
  .vg :global(.sec.pin) { will-change: transform; }
  .vg :global(.tile.sel .ph) { filter: brightness(.75); }
  /* S opens the pile's review (see onkeydown) */
  .vgs:focus-visible { outline: none; }
</style>
