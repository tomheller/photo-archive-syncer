<script lang="ts">
  import Icon from '#lib/components/Icon.svelte';
  import Tile from '#lib/components/Tile.svelte';
  import { ui, type Zoom } from '#lib/ui.svelte';
  import { mockSections } from '#lib/mock/media';

  const sections = mockSections();
  const zooms: { id: Zoom; label: string }[] = [
    { id: 'year', label: 'Year' },
    { id: 'month', label: 'Month' },
    { id: 'day', label: 'Day' }
  ];
  // Tile size slider (1 large .. 5 small) → columns; denser for Year, larger for Day.
  const base: Record<Zoom, number> = { year: 14, month: 10, day: 6 };
  const cols = $derived(Math.max(3, base[ui.zoom] + (ui.tileSize - 3) * 2));
</script>

<header class="top">
  <div class="ttl"><h1 class="h20">Library</h1><span class="dim t12">48,213 items</span></div>
  <div class="grow"></div>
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
