<script lang="ts">
  import Icon from '#lib/components/Icon.svelte';
  import Tile from '#lib/components/Tile.svelte';
  import { ui, type Zoom } from '#lib/ui.svelte';
  import { jobs } from '#lib/jobs.svelte';
  import { mockSections, type MockSection } from '#lib/mock/media';
  import { inTauri, getSections, getItems, libraryInfo, thumbUrl } from '#lib/api';

  const zooms: { id: Zoom; label: string }[] = [
    { id: 'year', label: 'Year' },
    { id: 'month', label: 'Month' },
    { id: 'day', label: 'Day' }
  ];
  // Tile size slider (1 large .. 5 small) → columns; denser for Year, larger for Day.
  const base: Record<Zoom, number> = { year: 14, month: 10, day: 6 };
  const cols = $derived(Math.max(3, base[ui.zoom] + (ui.tileSize - 3) * 2));

  let sections = $state<MockSection[]>(inTauri ? [] : mockSections());
  let total = $state(inTauri ? 0 : 48213);
  let loading = $state(inTauri);

  const n = (v: number) => v.toLocaleString('en');
  function label(key: string, z: Zoom) {
    const [y, m = 1, d = 1] = key.split('-').map(Number);
    const date = new Date(y, m - 1, d);
    if (z === 'year') return String(y);
    if (z === 'month') return date.toLocaleDateString('en-GB', { month: 'long', year: 'numeric' });
    return date.toLocaleDateString('en-GB', { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' });
  }
  const dur = (ms: number | null) => {
    const s = Math.round((ms ?? 0) / 1000);
    return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
  };

  // Real data: section summaries + item pages. Not virtualised yet (M2) — fine for first imports, will not scale to 100k.
  async function load(zoom: Zoom) {
    loading = true;
    try {
      const [secs, info] = await Promise.all([getSections(zoom), libraryInfo()]);
      total = info.items;
      const items: Awaited<ReturnType<typeof getItems>> = [];
      for (let off = 0; off < info.items; off += 2000) items.push(...(await getItems(off, 2000)));
      sections = secs.map((s) => ({
        key: s.key,
        label: label(s.key, zoom),
        count: `${n(s.photos)} photos${s.videos ? ` · ${n(s.videos)} videos` : ''}`,
        tiles: items.slice(s.offsetIndex, s.offsetIndex + s.photos + s.videos).map((it) => ({
          id: it.id,
          src: it.hasThumb ? thumbUrl(it.id) : undefined,
          bg: 'var(--surface-3)',
          fav: it.favorite,
          wa: false, // chat attribution arrives with M7
          vid: it.kind === 'video',
          dur: dur(it.durationMs)
        }))
      }));
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    if (!inTauri) return;
    void jobs.revision; // refetch when an import finishes
    void load(ui.zoom);
  });
  // also refresh while an import is running, but at a calm pace
  $effect(() => {
    if (!inTauri || jobs.current?.state !== 'running') return;
    const t = setInterval(() => void load(ui.zoom), 3000);
    return () => clearInterval(t);
  });
</script>

<header class="top">
  <div class="ttl"><h1 class="h20">Library</h1><span class="dim t12">{n(total)} items</span></div>
  <div class="grow"></div>
  {#if inTauri}<button class="btn" onclick={() => jobs.importFolder()} disabled={jobs.current?.state === 'running'}>Import folder…</button>{/if}
  <div class="seg" role="group" aria-label="Zoom level">
    {#each zooms as z (z.id)}
      <button class:on={ui.zoom === z.id} aria-pressed={ui.zoom === z.id} onclick={() => (ui.zoom = z.id)}>{z.label}</button>
    {/each}
  </div>
  <button class="btn icon" class:on={!ui.showWhatsApp} aria-label="Filter" title="Filter" onclick={() => (ui.showWhatsApp = !ui.showWhatsApp)}><Icon name="filter" /></button>
  <label class="fx ai g8 dim" title="Tile size"><Icon name="grid" /><input class="rng" type="range" min="1" max="5" bind:value={ui.tileSize} style="width:84px" aria-label="Tile size" /></label>
  <button class="btn icon" aria-label="Select items" title="Select"><Icon name="select" /></button>
  <button class="btn icon" aria-label={ui.theme === 'dark' ? 'Switch to light theme' : 'Switch to dark theme'} onclick={() => ui.toggleTheme()}><Icon name={ui.theme === 'dark' ? 'sun' : 'moon'} /></button>
</header>

<div class="content">
  <div class="scroll" style="overflow-y:auto">
    {#if inTauri && !loading && sections.length === 0}
      <div class="page-in" style="max-width:480px;margin:12vh auto;text-align:center">
        <h2 class="h20">Your library is empty</h2>
        <p class="dim" style="margin:8px 0 16px">Import a folder of photos and videos. They are copied into your library; the originals are never changed.</p>
        <button class="btn pri lg" onclick={() => jobs.importFolder()}>Import folder…</button>
      </div>
    {/if}
    {#each sections as s (s.key)}
      <section>
        <div class="sec" class:y={ui.zoom === 'year'}><h2>{s.label}</h2><span class="cnt">{s.count}</span></div>
        <div class="grid" style="--cols:{cols}">
          {#each s.tiles as t (t.id)}<Tile tile={t} showWa={ui.showWhatsApp} />{/each}
        </div>
      </section>
    {/each}
  </div>
</div>
