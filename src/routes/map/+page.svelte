<script lang="ts">
  import { goto } from '$app/navigation';
  import { onMount } from 'svelte';
  import MediaThumb from '#lib/components/MediaThumb.svelte';
  import { inTauri, mapClusters, type Cluster } from '#lib/api';
  import { loadLand, type Land } from '#lib/geo';

  // A plain equirectangular plot over bundled country outlines (no map tiles): everything stays offline. Longitude → x, latitude → y.
  let canvas: HTMLCanvasElement;
  let land = $state<Land>([]);
  let box: HTMLDivElement;
  let w = $state(900), h = $state(600);
  let cx = $state(10), cy = $state(30);          // centre (lon, lat)
  let dpp = $state(0.3);                           // degrees per pixel
  let clusters = $state<Cluster[]>([]);
  let hot = $state<Cluster | null>(null);
  let loaded = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  let seq = 0;

  const mock = (): Cluster[] => [
    { lat: 52.5, lon: 13.4, count: 420, place: 'Berlin', sample: 1, bbox: [52.4, 13.3, 52.6, 13.5] },
    { lat: 48.2, lon: 16.4, count: 180, place: 'Vienna', sample: 2, bbox: [48.1, 16.3, 48.3, 16.5] },
    { lat: 47.8, lon: 13.0, count: 60, place: 'Salzburg', sample: 3, bbox: [47.7, 12.9, 47.9, 13.1] },
    { lat: 41.9, lon: 12.5, count: 95, place: 'Rome', sample: 4, bbox: [41.8, 12.4, 42, 12.6] },
    { lat: 40.7, lon: -74, count: 33, place: 'New York', sample: 5, bbox: [40.6, -74.1, 40.8, -73.9] }
  ];

  const sx = (lon: number) => w / 2 + (lon - cx) / dpp;
  const sy = (lat: number) => h / 2 - (lat - cy) / dpp;
  const radius = (n: number) => Math.min(30, 6 + Math.sqrt(n) * 1.1);

  function fit(cs: Cluster[]) {
    if (!cs.length) return;
    const lats = cs.map((c) => c.lat), lons = cs.map((c) => c.lon);
    const [s, n, we, e] = [Math.min(...lats), Math.max(...lats), Math.min(...lons), Math.max(...lons)];
    cx = (we + e) / 2; cy = (s + n) / 2;
    dpp = Math.max(0.002, Math.max((e - we) * 1.3 / w, (n - s) * 1.3 / h));
  }

  async function load() {
    const mine = ++seq;
    const cell = Math.max(0.002, dpp * 36);
    const r = inTauri ? await mapClusters(cell) : mock();
    if (mine !== seq) return;
    const first = !loaded;
    clusters = r;
    loaded = true;
    if (first) { fit(r); schedule(); }
  }
  const schedule = () => { clearTimeout(timer); timer = setTimeout(() => void load(), 250); };

  onMount(() => {
    const ro = new ResizeObserver(() => { w = box.clientWidth; h = box.clientHeight; });
    ro.observe(box);
    w = box.clientWidth; h = box.clientHeight;
    void load();
    return () => ro.disconnect();
  });

  let panned = false; // the click that ends a drag must not open the place under the pointer
  let drag: { x: number; y: number; cx: number; cy: number; moved: boolean } | null = null;
  const down = (e: PointerEvent) => { panned = false; drag = { x: e.clientX, y: e.clientY, cx, cy, moved: false }; };
  const move = (e: PointerEvent) => {
    if (!drag) return;
    const dx = e.clientX - drag.x, dy = e.clientY - drag.y;
    if (Math.abs(dx) + Math.abs(dy) > 3) drag.moved = true;
    cx = drag.cx - dx * dpp; cy = drag.cy + dy * dpp;
  };
  const up = () => { if (drag?.moved) { panned = true; schedule(); } drag = null; };
  function wheel(e: WheelEvent) {
    e.preventDefault();
    const k = Math.exp(e.deltaY * 0.0015);
    const r = box.getBoundingClientRect();
    const lon = cx + (e.clientX - r.left - w / 2) * dpp, lat = cy - (e.clientY - r.top - h / 2) * dpp;
    const nd = Math.min(1, Math.max(0.0005, dpp * k));
    cx = lon - (e.clientX - r.left - w / 2) * nd; cy = lat + (e.clientY - r.top - h / 2) * nd;
    dpp = nd;
    schedule();
  }
  function open(c: Cluster) {
    if (panned) return;
    void goto(`/map/photos?b=${c.bbox.join(',')}&name=${encodeURIComponent(c.place ?? '')}`);
  }
  function zoomBy(f: number) { dpp = Math.min(1, Math.max(0.0005, dpp * f)); schedule(); }

  // Graticule every 10° (30° when zoomed far out), only the lines on screen.
  const grid = $derived.by(() => {
    const step = dpp > 0.2 ? 30 : dpp > 0.04 ? 10 : dpp > 0.01 ? 1 : 0.1;
    const out: { v: number; lon: boolean }[] = [];
    const [w0, e0] = [cx - (w / 2) * dpp, cx + (w / 2) * dpp], [s0, n0] = [cy - (h / 2) * dpp, cy + (h / 2) * dpp];
    for (let v = Math.ceil(w0 / step) * step; v <= e0 && out.length < 80; v += step) out.push({ v, lon: true });
    for (let v = Math.ceil(s0 / step) * step; v <= n0 && out.length < 160; v += step) out.push({ v, lon: false });
    return out;
  });
  // Outlines at 50 m zoomed out, 10 m once closer than ~0.05°/px.
  const res = $derived(dpp < 0.05 ? '10m' : '50m');
  $effect(() => { const r = res; void loadLand(r).then((l) => { if (r === res) land = l; }); });
  let frame = 0;
  $effect(() => {
    const L = land, W = w, H = h, X = cx, Y = cy, D = dpp;
    if (!canvas) return;
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(() => {
      if (!canvas) return; // left the page meanwhile
      const dr = window.devicePixelRatio || 1;
      if (canvas.width !== Math.round(W * dr) || canvas.height !== Math.round(H * dr)) { canvas.width = Math.round(W * dr); canvas.height = Math.round(H * dr); }
      const g = canvas.getContext('2d')!;
      g.setTransform(1, 0, 0, 1, 0, 0);
      g.clearRect(0, 0, canvas.width, canvas.height);
      // lon/lat → pixels as one transform; line width is in lon/lat units, hence × D.
      g.setTransform(dr / D, 0, 0, -dr / D, dr * (W / 2 - X / D), dr * (H / 2 + Y / D));
      const edge = getComputedStyle(canvas).getPropertyValue('--border') || '#444';
      g.fillStyle = edge; g.strokeStyle = edge; g.lineWidth = D; g.lineJoin = 'round';
      const [w0, e0, s0, n0] = [X - (W / 2) * D, X + (W / 2) * D, Y - (H / 2) * D, Y + (H / 2) * D];
      for (const c of L) {
        if (c.bbox[2] < w0 || c.bbox[0] > e0 || c.bbox[3] < s0 || c.bbox[1] > n0) continue;
        for (const r of c.rings) {
          const b = r.bbox;
          if (b[2] < w0 || b[0] > e0 || b[3] < s0 || b[1] > n0) continue;
          if ((b[2] - b[0]) < D && (b[3] - b[1]) < D) continue; // smaller than a pixel
          g.globalAlpha = 0.3; g.fill(r.path); g.globalAlpha = 1; g.stroke(r.path);
        }
      }
    });
  });
  const total = $derived(clusters.reduce((n, c) => n + c.count, 0));
  const biggest = $derived([...clusters].sort((a, b) => b.count - a.count).slice(0, 6));
</script>

<header class="top">
  <div class="ttl"><h1 class="h20">Map</h1><span class="dim t12">{total.toLocaleString('en')} located {total === 1 ? 'item' : 'items'}</span></div>
  <div class="grow"></div>
  <span class="t11 dim fx ai g8">Zoom <span class="kbd">scroll</span> Pan <span class="kbd">drag</span></span>
  <button class="btn icon" aria-label="Zoom in" onclick={() => zoomBy(0.5)}>+</button>
  <button class="btn icon" aria-label="Zoom out" onclick={() => zoomBy(2)}>−</button>
  <button class="btn" onclick={() => { fit(clusters); schedule(); }}>Show all</button>
</header>

<div class="content">
  <div class="map" bind:this={box} role="application" aria-label="Photo locations" onpointerdown={down} onpointermove={move} onpointerup={up} onpointercancel={up} onwheel={wheel}>
    <canvas bind:this={canvas} style="width:{w}px;height:{h}px" aria-hidden="true"></canvas>
    <svg width={w} height={h} aria-hidden="true">
      {#each grid as g, i (i)}
        {#if g.lon}<line x1={sx(g.v)} x2={sx(g.v)} y1="0" y2={h} />{:else}<line y1={sy(g.v)} y2={sy(g.v)} x1="0" x2={w} />{/if}
      {/each}
      {#each clusters as c (c.lat + ',' + c.lon)}
        {@const x = sx(c.lon)} {@const y = sy(c.lat)}
        {#if x > -40 && x < w + 40 && y > -40 && y < h + 40}
          <g class="dot" class:on={hot === c} role="button" tabindex="0" aria-label="{c.place ?? 'Place'}: {c.count} items"
            onpointerenter={() => (hot = c)} onpointerleave={() => (hot = null)} onclick={() => open(c)} onkeydown={(e) => { if (e.key === 'Enter') open(c); }}>
            <circle cx={x} cy={y} r={radius(c.count)} />
            {#if c.count > 1}<text x={x} y={y + 4} text-anchor="middle">{c.count > 999 ? Math.round(c.count / 100) / 10 + 'k' : c.count}</text>{/if}
          </g>
        {/if}
      {/each}
    </svg>
    {#if hot}
      <div class="tip" style="left:{Math.min(w - 190, Math.max(8, sx(hot.lon) + 14))}px;top:{Math.min(h - 80, Math.max(8, sy(hot.lat) - 30))}px">
        <span class="tth"><MediaThumb id={hot.sample} hasThumb={hot.sample > 0} bg="#3a3a3a" /></span>
        <span><b class="t13">{hot.place ?? 'Somewhere'}</b><br /><span class="t11 dim">{hot.count.toLocaleString('en')} {hot.count === 1 ? 'item' : 'items'}</span></span>
      </div>
    {/if}
    {#if loaded && !clusters.length}
      <div class="empty"><h2 class="h20">No locations yet</h2><p class="dim">Photos with GPS data appear here once they are imported.</p></div>
    {/if}
    <div class="legend t11 dim">{#each biggest as c (c.lat + ',' + c.lon)}<button class="lk" onclick={() => open(c)}>{c.place ?? 'Somewhere'} · {c.count.toLocaleString('en')}</button>{/each}</div>
  </div>
</div>

<style>
  .map { position: absolute; inset: 0; overflow: hidden; cursor: grab; touch-action: none; background: var(--bg); }
  .map:active { cursor: grabbing; }
  canvas { position: absolute; inset: 0; }
  svg { position: absolute; inset: 0; }
  line { stroke: var(--border); stroke-width: 1; opacity: .35; }
  .dot { cursor: pointer; outline: none; }
  .dot circle { fill: color-mix(in srgb, var(--accent) 55%, transparent); stroke: var(--accent); stroke-width: 1.5; }
  .dot.on circle, .dot:focus-visible circle { fill: color-mix(in srgb, var(--accent) 85%, transparent); }
  .dot text { fill: var(--bg); font-size: 11px; font-weight: 600; pointer-events: none; }
  .tip { position: absolute; display: flex; gap: 10px; align-items: center; padding: 6px 12px 6px 6px; border-radius: var(--r-ctl); background: var(--surface-2); border: 1px solid var(--border); pointer-events: none; width: 180px; }
  .tth { width: 44px; height: 44px; border-radius: 6px; overflow: hidden; position: relative; flex: none; }
  .empty { position: absolute; inset: 0; display: grid; place-content: center; text-align: center; gap: 6px; }
  .legend { position: absolute; left: 12px; bottom: 12px; right: 12px; display: flex; gap: 6px; flex-wrap: wrap; pointer-events: none; }
  .lk { pointer-events: auto; background: var(--surface-2); border: 1px solid var(--border); color: var(--text); border-radius: 999px; padding: 3px 10px; font: inherit; font-size: 12px; cursor: pointer; }
  .lk:hover { border-color: var(--accent); }
</style>
