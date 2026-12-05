<script lang="ts">
  import { untrack } from 'svelte';
  import { SvelteSet } from 'svelte/reactivity';
  import Icon from './Icon.svelte';
  import VirtualGrid from './VirtualGrid.svelte';
  import Viewer from './Viewer.svelte';
  import FilterPopover from './FilterPopover.svelte';
  import ConfirmDialog from './ConfirmDialog.svelte';
  import { goto } from '$app/navigation';
  import { ui, type Zoom } from '#lib/ui.svelte';
  import { jobs } from '#lib/jobs.svelte';
  import { library } from '#lib/library.svelte';
  import { toasts } from '#lib/toasts.svelte';
  import { fmtBytes } from '#lib/format';
  import { inTauri, type Filter } from '#lib/api';

  // One component serves Library, Favorites and Trash: they are the same grid under different filters (plan 6.2).
  let { mode }: { mode: 'library' | 'favorites' | 'trash' } = $props();
  const trashView = $derived(mode === 'trash');

  const zooms: { id: Zoom; label: string }[] = [
    { id: 'year', label: 'Year' },
    { id: 'month', label: 'Month' },
    { id: 'day', label: 'Day' }
  ];
  // Tile size slider (1 large .. 5 small) → columns; denser for Year, larger for Day.
  const base: Record<Zoom, number> = { year: 14, month: 10, day: 6 };
  const cols = $derived(Math.max(3, base[ui.zoom] + (ui.tileSize - 3) * 2));
  const n = (v: number) => v.toLocaleString('en');
  const plural = (c: number, one: string) => `${n(c)} ${one}${c === 1 ? '' : 's'}`;

  const selected = new SvelteSet<number>();
  let focusIndex = $state(0);
  let viewerIndex = $state<number | null>(null);
  let filterOpen = $state(false);
  let confirm = $state<{ ids: number[] | null; count: number; bytes: number } | null>(null);

  const filter = $derived<Filter>(
    trashView
      ? { trashed: true, kind: ui.filter.kind }
      : {
          // Possible duplicates fold into one stack, but only in the plain library: with a filter on,
          // a hidden copy might be the one that matched.
          stackDuplicates: (mode === 'library' && ui.activeFilters === 0) || undefined,
          kind: ui.filter.kind,
          favoritesOnly: mode === 'favorites' || ui.filter.favoritesOnly || undefined,
          hasLocation: ui.filter.hasLocation || undefined,
          hideWhatsapp: ui.filter.hideWhatsapp || undefined,
          sourceId: ui.filter.sourceId
        }
  );

  // Selection never carries across views or filters: ids from another list would be surprising targets.
  $effect(() => { void mode; untrack(() => { selected.clear(); ui.selectMode = false; viewerIndex = null; filterOpen = false; }); });
  $effect(() => {
    const f = filter, z = ui.zoom;
    untrack(() => {
      library.setFilter(f);
      void library.loadSections(z);
    });
  });
  // An import finished: everything may have changed. While one runs, refresh calmly.
  $effect(() => { if (jobs.revision) untrack(() => void library.reload()); });
  $effect(() => {
    if (!inTauri || jobs.current?.state !== 'running') return;
    const t = setInterval(() => void library.loadSections(ui.zoom), 3000);
    return () => clearInterval(t);
  });

  const toggle = (id: number) => (selected.has(id) ? selected.delete(id) : selected.add(id));
  const targetsFor = (id: number) => (selected.has(id) ? [...selected] : [id]);
  const favorite = (id: number, value: boolean) => library.favorite(targetsFor(id), value);
  function favoriteSelection() {
    const ids = [...selected];
    // If everything selected is already a favorite, this un-favorites; otherwise it favorites all.
    void library.favorite(ids, !ids.every((id) => library.isFavorite(id)));
  }

  async function trash(ids: number[]) {
    if (!ids.length) return;
    await library.trash(ids, true);
    selected.clear();
    toasts.show(`Moved ${plural(ids.length, 'item')} to Trash`, {
      actionLabel: 'Undo',
      action: () => void library.trash(ids, false).then(() => toasts.show(`Restored ${plural(ids.length, 'item')}`))
    });
  }
  async function restore(ids: number[]) {
    if (!ids.length) return;
    await library.trash(ids, false);
    selected.clear();
    toasts.show(`Restored ${plural(ids.length, 'item')}. Chat tags, favorites and locations are as you left them.`);
  }
  async function askDelete(ids: number[] | null) {
    const s = await library.stats(ids ?? undefined);
    if (s.count) confirm = { ids, ...s };
  }
  async function reallyDelete() {
    const c = confirm;
    confirm = null;
    if (!c) return;
    const ids = c.ids ?? (await collectAllTrashedIds());
    const r = await library.deleteForever(ids);
    selected.clear();
    toasts.show(`Deleted ${plural(r.count, 'item')} permanently (${fmtBytes(r.bytes)})`);
  }
  // "Empty trash" targets everything in the trash, not just what's been scrolled into the cache.
  async function collectAllTrashedIds(): Promise<number[]> {
    const { getItems } = await import('#lib/api');
    const out: number[] = [];
    const { mockItems } = await import('#lib/mock/library');
    for (let off = 0; off < library.total; off += 2000) {
      const page = inTauri ? await getItems(off, 2000, { trashed: true }) : mockItems(off, 2000, { trashed: true });
      out.push(...page.map((i) => i.id));
    }
    return out;
  }

  // From the keyboard: Delete acts on the selection, or on the focused item.
  function onDeleteKey() {
    const focused = library.item(focusIndex);
    const ids = selected.size ? [...selected] : focused ? [focused.id] : [];
    if (trashView) void askDelete(ids.length ? ids : null);
    else void trash(ids);
  }

  function closeViewer() {
    focusIndex = Math.min(viewerIndex ?? focusIndex, Math.max(0, library.total - 1));
    viewerIndex = null;
  }
  async function viewerTrash(id: number) {
    await (trashView ? restore([id]) : trash([id]));
    // the next item slides into this position; close when there is nothing left to show
    if (viewerIndex !== null && viewerIndex >= library.total) viewerIndex = library.total ? library.total - 1 : null;
  }

  const title = $derived(mode === 'favorites' ? 'Favorites' : mode === 'trash' ? 'Trash' : 'Library');
  const emptyCopy = $derived(
    mode === 'trash' ? { h: 'Trash is empty', p: 'Items you move to Trash wait here for 30 days before they are removed.' }
    : mode === 'favorites' ? { h: 'No favorites yet', p: 'Press F on a photo, or click the heart on a tile, to keep it here.' }
    : ui.activeFilters ? { h: 'Nothing matches these filters', p: 'Try removing a filter to see more.' }
    : { h: 'Your library is empty', p: 'Import a folder of photos and videos. They are copied into your library; the originals are never changed.' }
  );
</script>

<svelte:window onkeydown={(e) => { if (e.key === 'Escape' && viewerIndex === null && !confirm && !filterOpen && (selected.size || ui.selectMode)) { selected.clear(); ui.selectMode = false; } }} />

{#if selected.size > 0}
  <header class="top sel">
    <button class="btn ghost icon" onclick={() => selected.clear()} aria-label="Clear selection"><svg class="i" viewBox="0 0 24 24"><path d="M6 6l12 12M18 6L6 18" /></svg></button>
    <div class="ttl"><h1 class="h20">{n(selected.size)} selected</h1></div>
    <div class="grow"></div>
    {#if trashView}
      <button class="btn" onclick={() => restore([...selected])}>Restore</button>
      <button class="btn out-d" onclick={() => askDelete([...selected])}><Icon name="trash" />Delete permanently…</button>
    {:else}
      <button class="btn" onclick={favoriteSelection}><Icon name="heart" />Favorite</button>
      <button class="btn" onclick={() => trash([...selected])}><Icon name="trash" />Move to Trash</button>
    {/if}
    <button class="btn ghost" onclick={() => selected.clear()}>Clear</button>
  </header>
{:else}
  <header class="top">
    <div class="ttl">
      {#if mode === 'favorites'}<span style="color:var(--favorite);display:inline-flex"><Icon name="heart" filled size="l" /></span>{/if}
      <h1 class="h20">{title}</h1><span class="dim t12">{n(library.total)} {library.total === 1 ? 'item' : 'items'}</span>
    </div>
    <div class="grow"></div>
    {#if trashView}
      <span class="dim t12">Items are removed after 30 days.</span>
      <button class="btn out-d" disabled={library.total === 0} onclick={() => askDelete(null)}>Empty Trash…</button>
    {:else if inTauri && mode === 'library'}
      <button class="btn" onclick={() => jobs.importFolder()} disabled={jobs.current?.state === 'running'}>Import folder…</button>
    {/if}
    <div class="seg" role="group" aria-label="Zoom level">
      {#each zooms as z (z.id)}
        <button class:on={ui.zoom === z.id} aria-pressed={ui.zoom === z.id} onclick={() => (ui.zoom = z.id)}>{z.label}</button>
      {/each}
    </div>
    <button class="btn icon" class:on={filterOpen || ui.activeFilters > 0} data-filter-btn aria-label={ui.activeFilters ? `Filter, ${ui.activeFilters} active` : 'Filter'} aria-expanded={filterOpen} title="Filter" onclick={() => (filterOpen = !filterOpen)}><Icon name="filter" /></button>
    <label class="fx ai g8 dim" title="Tile size"><Icon name="grid" /><input class="rng" type="range" min="1" max="5" bind:value={ui.tileSize} style="width:84px" aria-label="Tile size" /></label>
    <button class="btn icon" class:on={ui.selectMode} aria-pressed={ui.selectMode} aria-label="Select items" title="Select" onclick={() => (ui.selectMode = !ui.selectMode)}><Icon name="select" /></button>
    <button class="btn icon" aria-label={ui.theme === 'dark' ? 'Switch to light theme' : 'Switch to dark theme'} onclick={() => ui.toggleTheme()}><Icon name={ui.theme === 'dark' ? 'sun' : 'moon'} /></button>
  </header>
{/if}

<div class="content">
  {#if library.loaded && library.total === 0}
    <div class="page-in" style="max-width:480px;margin:12vh auto;text-align:center">
      <h2 class="h20">{emptyCopy.h}</h2>
      <p class="dim" style="margin:8px 0 16px">{emptyCopy.p}</p>
      {#if mode === 'library' && inTauri && !ui.activeFilters}
        <button class="btn pri lg" onclick={() => jobs.importFolder()}>Import folder…</button>
      {:else if mode === 'library' && ui.activeFilters}
        <button class="btn" onclick={() => ui.resetFilters()}>Reset filters</button>
      {/if}
    </div>
  {:else}
    <VirtualGrid
      zoom={ui.zoom}
      {cols}
      {selected}
      bind:focusIndex
      showWa={!ui.filter.hideWhatsapp}
      selectMode={ui.selectMode}
      onopen={(i) => { focusIndex = i; viewerIndex = i; }}
      ontoggle={toggle}
      onfavorite={favorite}
      onstack={(gid) => goto(`/duplicates/${gid}`)}
      onescape={() => { selected.clear(); ui.selectMode = false; }}
      ondelete={onDeleteKey}
    />
  {/if}
  {#if filterOpen}<FilterPopover onclose={() => (filterOpen = false)} showFavoritesToggle={mode === 'library'} />{/if}
</div>

{#if viewerIndex !== null}
  <Viewer index={viewerIndex} {trashView} onclose={closeViewer} onindex={(i) => { viewerIndex = i; focusIndex = i; }} onfavorite={favorite} ontrash={viewerTrash} />
{/if}

{#if confirm}
  <ConfirmDialog
    title={`Delete ${plural(confirm.count, 'item')} permanently?`}
    body={`${fmtBytes(confirm.bytes)} will be removed from your library. This can't be undone.`}
    confirmLabel="Delete permanently"
    danger
    onconfirm={reallyDelete}
    oncancel={() => (confirm = null)}
  />
{/if}
