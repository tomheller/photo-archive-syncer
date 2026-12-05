<script lang="ts">
  import { SvelteSet } from 'svelte/reactivity';
  import Icon from '#lib/components/Icon.svelte';
  import VirtualGrid from '#lib/components/VirtualGrid.svelte';
  import Viewer from '#lib/components/Viewer.svelte';
  import { ui, type Zoom } from '#lib/ui.svelte';
  import { jobs } from '#lib/jobs.svelte';
  import { library } from '#lib/library.svelte';
  import { inTauri } from '#lib/api';

  const zooms: { id: Zoom; label: string }[] = [
    { id: 'year', label: 'Year' },
    { id: 'month', label: 'Month' },
    { id: 'day', label: 'Day' }
  ];
  // Tile size slider (1 large .. 5 small) → columns; denser for Year, larger for Day.
  const base: Record<Zoom, number> = { year: 14, month: 10, day: 6 };
  const cols = $derived(Math.max(3, base[ui.zoom] + (ui.tileSize - 3) * 2));
  const n = (v: number) => v.toLocaleString('en');

  const selected = new SvelteSet<number>();
  let focusIndex = $state(0);
  let viewerIndex = $state<number | null>(null);

  $effect(() => { void library.loadSections(ui.zoom); });
  // An import finished: everything may have changed. While one runs, refresh calmly.
  $effect(() => { void jobs.revision; if (jobs.revision) { library.invalidate(); void library.loadSections(ui.zoom); } });
  $effect(() => {
    if (!inTauri || jobs.current?.state !== 'running') return;
    const t = setInterval(() => void library.loadSections(ui.zoom), 3000);
    return () => clearInterval(t);
  });

  const toggle = (id: number) => (selected.has(id) ? selected.delete(id) : selected.add(id));
  const favorite = (id: number, value: boolean) => library.favorite(selected.has(id) ? [...selected] : [id], value);
  function favoriteSelection() {
    const ids = [...selected];
    // If everything selected is already a favorite, this un-favorites; otherwise it favorites all.
    void library.favorite(ids, !ids.every((id) => library.isFavorite(id)));
  }
</script>

<svelte:window onkeydown={(e) => { if (e.key === 'Escape' && viewerIndex === null && selected.size) selected.clear(); }} />

{#if selected.size > 0}
  <header class="top sel">
    <button class="btn ghost icon" onclick={() => selected.clear()} aria-label="Clear selection"><svg class="i" viewBox="0 0 24 24"><path d="M6 6l12 12M18 6L6 18" /></svg></button>
    <div class="ttl"><h1 class="h20">{n(selected.size)} selected</h1></div>
    <div class="grow"></div>
    <button class="btn" onclick={favoriteSelection}><Icon name="heart" />Favorite</button>
    <button class="btn ghost" onclick={() => selected.clear()}>Clear</button>
  </header>
{:else}
  <header class="top">
    <div class="ttl"><h1 class="h20">Library</h1><span class="dim t12">{n(library.total)} items</span></div>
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
{/if}

<div class="content">
  {#if inTauri && library.loaded && library.total === 0}
    <div class="page-in" style="max-width:480px;margin:12vh auto;text-align:center">
      <h2 class="h20">Your library is empty</h2>
      <p class="dim" style="margin:8px 0 16px">Import a folder of photos and videos. They are copied into your library; the originals are never changed.</p>
      <button class="btn pri lg" onclick={() => jobs.importFolder()}>Import folder…</button>
    </div>
  {:else}
    <VirtualGrid
      zoom={ui.zoom}
      {cols}
      {selected}
      bind:focusIndex
      showWa={ui.showWhatsApp}
      onopen={(i) => { focusIndex = i; viewerIndex = i; }}
      ontoggle={toggle}
      onfavorite={favorite}
      onescape={() => selected.clear()}
    />
  {/if}
</div>

{#if viewerIndex !== null}
  <Viewer index={viewerIndex} onclose={() => { focusIndex = viewerIndex ?? focusIndex; viewerIndex = null; }} onindex={(i) => { viewerIndex = i; focusIndex = i; }} onfavorite={favorite} />
{/if}
