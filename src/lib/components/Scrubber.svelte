<script lang="ts">
  import type { Layout } from '#lib/grid';
  import { sectionAt } from '#lib/grid';
  import { shortLabel } from '#lib/format';
  import type { Granularity } from '#lib/api';

  type Props = { layout: Layout; zoom: Granularity; scrollTop: number; viewH: number; onseek: (y: number) => void };
  let { layout, zoom, scrollTop, viewH, onseek }: Props = $props();

  const PAD = 14, THUMB = 32;
  let el: HTMLDivElement;
  let railH = $state(0);
  let hoverY = $state<number | null>(null); // pointer y within the scrubber
  let dragging = $state(false);

  const maxScroll = $derived(Math.max(1, layout.height - viewH));
  const track = $derived(Math.max(1, railH - THUMB));
  const pos = (y: number) => PAD + Math.min(1, Math.max(0, y / maxScroll)) * track + THUMB / 2 - THUMB / 2;

  // One tick per year (or per section in year view); skip ticks closer than 18px so labels never collide.
  const ticks = $derived.by(() => {
    const out: { top: number; label: string }[] = [];
    let lastYear = '', lastTop = -99;
    for (const s of layout.sections) {
      const year = s.key.slice(0, 4);
      if (year === lastYear) continue;
      lastYear = year;
      const top = pos(s.top) + THUMB / 2;
      if (top - lastTop < 18) continue;
      lastTop = top;
      out.push({ top, label: year });
    }
    return out;
  });

  const thumbTop = $derived(pos(scrollTop));
  const yFromPointer = (clientY: number) => {
    const r = el.getBoundingClientRect();
    const frac = (clientY - r.top - PAD - THUMB / 2) / track;
    return Math.min(1, Math.max(0, frac)) * maxScroll;
  };
  const labelAt = (clientY: number) => {
    const si = sectionAt(layout, yFromPointer(clientY));
    return si < 0 ? '' : shortLabel(layout.sections[si].key, zoom);
  };

  let label = $state('');
  function move(e: PointerEvent) {
    hoverY = e.clientY - el.getBoundingClientRect().top;
    label = labelAt(e.clientY);
    if (dragging) onseek(yFromPointer(e.clientY));
  }
  function down(e: PointerEvent) {
    e.preventDefault(); // no text selection while dragging
    getSelection()?.removeAllRanges();
    dragging = true;
    el.setPointerCapture(e.pointerId);
    onseek(yFromPointer(e.clientY));
  }
  function up(e: PointerEvent) {
    dragging = false;
    if (el.hasPointerCapture(e.pointerId)) el.releasePointerCapture(e.pointerId);
  }
</script>

<div
  class="scrub"
  bind:this={el}
  bind:clientHeight={railH}
  onpointermove={move}
  onpointerdown={down}
  onpointerup={up}
  onpointercancel={up}
  onpointerleave={() => !dragging && (hoverY = null)}
  role="scrollbar"
  aria-controls="timeline-grid"
  aria-orientation="vertical"
  aria-valuenow={Math.round((scrollTop / maxScroll) * 100)}
  aria-valuemin="0"
  aria-valuemax="100"
  tabindex="-1"
>
  <div class="rail"></div>
  {#each ticks as t (t.label)}<span class="tk" style="top:{t.top}px">{t.label}</span>{/each}
  <div class="th" style="top:{thumbTop}px"></div>
  {#if hoverY !== null || dragging}
    <div class="lb" style="top:{hoverY ?? thumbTop}px">{label}</div>
  {/if}
</div>
