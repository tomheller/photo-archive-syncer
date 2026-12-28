<script lang="ts">
  import { untrack } from 'svelte';
  import { SvelteSet } from 'svelte/reactivity';
  import MediaThumb from '#lib/components/MediaThumb.svelte';
  import Icon from './Icon.svelte';
  import Loading from './Loading.svelte';
  import VirtualGrid from './VirtualGrid.svelte';
  import Viewer from './Viewer.svelte';
  import FilterPopover from './FilterPopover.svelte';
  import ConfirmDialog from './ConfirmDialog.svelte';
  import AlbumPicker from './AlbumPicker.svelte';
  import TripCover from './TripCover.svelte';
  import TripPicker from './TripPicker.svelte';
  import ChatPicker from './ChatPicker.svelte';
  import FaceCrop from './FaceCrop.svelte';
  import MergeDialog from './MergeDialog.svelte';
  import { goto } from '$app/navigation';
  import { ui, type Zoom } from '#lib/ui.svelte';
  import { jobs } from '#lib/jobs.svelte';
  import { library } from '#lib/library.svelte';
  import { toasts } from '#lib/toasts.svelte';
  import { fmtBytes, dateRange, tripDayLabel } from '#lib/format';
  import { trips } from '#lib/trips';
  import { chats } from '#lib/chats';
  import { people } from '#lib/people.svelte';
  import { cleanup } from '#lib/cleanup.svelte';
  import { inTauri, isWeb, mediaClassSet, exportItems, albumGet, albumRename, albumDelete, albumAdd, albumRemove, albumSetCover, type Album, onThisDay, type Memory, type SearchChip, type Filter, type TripDetail, type ChatCard, type PersonDetail, restoreOptions } from '#lib/api';

  // One component serves Library, Favorites, Trash and a single Trip: they are the same grid under different filters (plan 6.2).
  let { mode, albumId, tripId, chatId, personId, cleanupKind, searchQuery = '', searchFilter, searchChips = [], onsearch, backHref = '/', backLabel = 'On this day' }: { mode: 'library' | 'favorites' | 'trash' | 'trip' | 'chat' | 'person' | 'cleanup' | 'search' | 'album'; albumId?: number; tripId?: number; chatId?: number; personId?: number; cleanupKind?: string; searchQuery?: string; searchFilter?: Filter; searchChips?: SearchChip[]; onsearch?: (q: string) => void; backHref?: string; backLabel?: string } = $props();
  const searchView = $derived(mode === 'search');
  let memories = $state<Memory[]>([]);
  $effect(() => {
    if (mode !== 'library') return;
    if (!inTauri) { const y = new Date().getFullYear(); memories = [{ year: y - 1, count: 14, sample: [1, 2, 3, 4] }, { year: y - 3, count: 5, sample: [5, 6, 7, 8] }]; return; }
    void onThisDay().then((m) => (memories = m)).catch(() => {});
  });
  // An empty library in a folder that has backups or photos is most likely a lost one, not a new one.
  let lost = $state(false);
  $effect(() => {
    if (mode !== 'library' || isWeb || !library.loaded || library.total > 0) { lost = false; return; }
    void jobs.revision;
    if (!inTauri) { lost = new URLSearchParams(location.search).has('restore'); return; }
    void restoreOptions().then((r) => (lost = r.items === 0 && (r.backups.length > 0 || r.canRebuild) || !!r.unfinished)).catch(() => {});
  });
  const ago = (y: number) => { const d = new Date().getFullYear() - y; return d === 1 ? 'A year ago' : `${d} years ago`; };
  const cleanupView = $derived(mode === 'cleanup');
  const CLEANUP_TITLES: Record<string, string> = { screenshots: 'Screenshots', memes: 'Memes and graphics', animated: 'GIFs and stickers', black: 'Black frames', small: 'Very small images' };
  const trashView = $derived(mode === 'trash');
  const tripView = $derived(mode === 'trip');
  const chatView = $derived(mode === 'chat');
  const albumView = $derived(mode === 'album');
  const personView = $derived(mode === 'person');
  const unsortedView = $derived(chatView && chatId === undefined);
  // A trip is read by day, whatever the Library zoom is.
  const zoomLevel = $derived<Zoom>(tripView ? 'day' : ui.zoom);

  const zooms: { id: Zoom; label: string }[] = [
    { id: 'year', label: 'Year' },
    { id: 'month', label: 'Month' },
    { id: 'day', label: 'Day' }
  ];
  // Tile size slider (1 large .. 5 small) → columns; denser for Year, larger for Day.
  const base: Record<Zoom, number> = { year: 14, month: 10, day: 6 };
  const phoneBase: Record<Zoom, number> = { year: 6, month: 3, day: 2 };
  const cols = $derived(ui.phone ? phoneBase[zoomLevel] : Math.max(3, base[zoomLevel] + (ui.tileSize - 3) * 2));
  const n = (v: number) => v.toLocaleString('en');
  const plural = (c: number, one: string) => `${n(c)} ${one}${c === 1 ? '' : 's'}`;

  const selected = new SvelteSet<number>();
  let focusIndex = $state(0);
  let viewerIndex = $state<number | null>(null);
  let filterOpen = $state(false);
  let confirm = $state<{ ids: number[] | null; count: number; bytes: number } | null>(null);

  // ---- person state ----
  let person = $state<PersonDetail | null>(null);
  $effect(() => {
    if (!personView || personId === undefined) return;
    const id = personId;
    untrack(() => void people.get(id).then((p) => (person = p), () => void goto('/people')));
  });

  let personMerge = $state(false);
  async function hidePerson() {
    if (!person) return;
    await guard(async () => {
      await people.hide(person!.id, true);
      toasts.show('Hidden. They no longer appear in People.');
      void goto('/people');
    });
  }
  let personRenaming = $state(false);
  let personDraft = $state('');
  async function savePersonName() {
    if (!personRenaming) return;
    personRenaming = false;
    if (!person || personDraft.trim() === (person.name ?? '')) return;
    try { await people.rename(person.id, personDraft); person = await people.get(person.id); await people.load(); } catch (e) { toasts.show(String(e)); }
  }

  // ---- chat state ----
  let chat = $state<ChatCard | null>(null);
  let chatPicker = $state<null | { kind: 'assign'; ids: number[] } | { kind: 'merge' }>(null);
  let chatRenaming = $state(false);
  let chatDraft = $state('');
  let confirmChat = $state(false);
  let album = $state<Album | null>(null);
  let albumRenaming = $state(false);
  let albumDraft = $state('');
  let confirmAlbum = $state(false);
  let albumPicker = $state<number[] | null>(null);
  async function loadAlbum() {
    if (!albumView || albumId === undefined) return;
    try { album = await albumGet(albumId); } catch { album = null; void goto('/albums'); }
  }
  $effect(() => { if (albumView) untrack(() => void loadAlbum()); });
  async function saveAlbumName() {
    if (!albumRenaming) return;
    const name = albumDraft.trim();
    albumRenaming = false;
    if (!album || !name || name === album.name) return;
    await guard(async () => { await albumRename(album!.id, name); await loadAlbum(); });
  }
  async function removeFromAlbum(ids: number[]) {
    if (!album) return;
    await guard(async () => { await albumRemove(album!.id, ids); selected.clear(); await library.reload(); await loadAlbum(); toasts.show(`Removed ${plural(ids.length, 'item')} from the album. They are still in your library.`); });
  }
  async function pickAlbum(id: number, name: string) {
    const ids = albumPicker ?? [];
    albumPicker = null;
    await guard(async () => { await albumAdd(id, ids); selected.clear(); ui.selectMode = false; toasts.show(`Added ${plural(ids.length, 'item')} to “${name}”.`); });
  }
  async function deleteAlbum() {
    confirmAlbum = false;
    if (!album) return;
    await guard(async () => { await albumDelete(album!.id); toasts.show('Album deleted. Its photos and videos are still in your library.'); void goto('/albums'); });
  }
  async function loadChat() {
    if (!chatView || chatId === undefined) return;
    try { chat = await chats.get(chatId); } catch { chat = null; void goto('/chats'); }
  }
  $effect(() => { if (chatView) untrack(() => void loadChat()); });
  async function toggleHidden() {
    if (!chat) return;
    const on = !chat.hidden;
    await guard(async () => {
      await chats.setHidden(chat!.id, on);
      toasts.show(on ? 'Hidden. Its photos no longer show in the library, search or map, only in this chat.' : 'Its photos show in the library again.');
      await loadChat(); await library.reload();
    });
  }
  async function saveChatName() {
    if (!chatRenaming) return;
    const name = chatDraft.trim();
    chatRenaming = false;
    if (!chat || !name || name === chat.name) return;
    await guard(async () => { await chats.setAlias(chat!.id, name); await loadChat(); });
  }
  async function pickChat(target: number) {
    const p = chatPicker;
    chatPicker = null;
    if (!p) return;
    if (p.kind === 'assign') {
      await guard(async () => {
        const moved = await chats.assign(p.ids, target);
        selected.clear(); ui.selectMode = false;
        toasts.show(moved ? `Filed ${plural(moved, 'item')} in the chat` : 'Only WhatsApp items can be filed in a chat.', moved ? { actionLabel: 'View', action: () => void goto(`/chats/${target}`) } : undefined);
        if (chatView) { await loadChat(); await library.reload(); }
      });
    } else if (chat) {
      await guard(async () => {
        const keep = await chats.merge([chat!.id, target]);
        toasts.show('Chats merged');
        if (keep !== chat!.id) void goto(`/chats/${keep}`); else { await loadChat(); await library.reload(); }
      });
    }
  }
  async function unfile(ids: number[]) {
    await guard(async () => {
      await chats.unassign(ids);
      selected.clear(); ui.selectMode = false;
      toasts.show(`Moved ${plural(ids.length, 'item')} to Unsorted`);
      await loadChat(); await library.reload();
    });
  }
  async function deleteChat() {
    confirmChat = false;
    if (!chat) return;
    await guard(async () => { await chats.remove(chat!.id); toasts.show('Chat deleted. Its items are in Unsorted and still in your library.'); void goto('/chats'); });
  }

  // ---- trip state ----
  let trip = $state<TripDetail | null>(null);
  let hideInferred = $state(false);
  let heroOpen = $state(true);
  let picker = $state<null | { kind: 'merge' } | { kind: 'add'; ids: number[] }>(null);
  let splitOpen = $state(false);
  let splitDay = $state('');
  let renaming = $state(false);
  let nameDraft = $state('');
  let confirmTrip = $state(false);

  async function loadTrip() {
    if (!tripView || tripId === undefined) return;
    try { trip = await trips.get(tripId); } catch { trip = null; void goto('/trips'); }
  }
  async function refreshTrip() { await loadTrip(); await library.reload(); }
  $effect(() => { if (tripView) untrack(() => void loadTrip()); });

  const firstDay = $derived(trip?.days[0]?.date ?? '');
  const placeByDay = $derived(new Map((trip?.days ?? []).map((d) => [d.date, d.place])));
  const labelFor = $derived(tripView ? (key: string) => tripDayLabel(key, firstDay || key, placeByDay.get(key)) : undefined);
  // Days with no location of their own take the place of the day before, so the route has no gaps.
  const stops = $derived.by(() => {
    let last: string | null = null;
    return (trip?.days ?? []).map((d) => { last = d.place ?? last; return { day: tripDayLabel(d.date, firstDay).split(' · ')[0], place: last ?? 'No location', items: d.items }; });
  });

  const exportName = $derived(albumView ? (album?.name ?? 'Album') : tripView ? (trip?.name ?? 'Trip') : personView ? (person?.name ?? 'Person') : chatView ? (chat?.name ?? 'Chat') : searchView ? 'Search results' : 'Photos');
  function exportSome(ids?: number[]) {
    void guard(async () => {
      const started = await exportItems(ids ? { ids, name: exportName } : { filter, name: exportName });
      if (started && !isWeb) toasts.show('Making the zip. Progress is in the corner.');
    });
  }
  async function guard(fn: () => Promise<unknown>) {
    try { await fn(); } catch (e) { toasts.show(String(e instanceof Error ? e.message : e)); }
  }
  async function saveName() {
    if (!renaming) return; // Enter and the blur it causes both land here
    const name = nameDraft.trim();
    renaming = false;
    if (!trip || !name || name === trip.name) return;
    await guard(async () => { await trips.rename(trip!.id, name); await loadTrip(); });
  }
  const toggleLock = () => trip && guard(async () => { await trips.setLocked(trip!.id, !trip!.locked); await loadTrip(); toasts.show(trip!.locked ? 'Locked. This trip is never changed automatically.' : 'Unlocked'); });
  const setCover = (id: number) => trip && guard(async () => { await trips.setCover(trip!.id, id); selected.clear(); ui.selectMode = false; await loadTrip(); toasts.show('Cover changed'); });
  async function removeFromTrip(ids: number[]) {
    if (!trip || !ids.length) return;
    const t = trip.id;
    await guard(async () => {
      await trips.removeItems(t, ids);
      selected.clear();
      toasts.show(`Removed ${plural(ids.length, 'item')} from this trip. They stay in your library.`, {
        actionLabel: 'Undo', action: () => void guard(async () => { await trips.addItems(t, ids); await refreshTrip(); })
      });
      await refreshTrip();
    });
  }
  async function pickTrip(target: number) {
    const p = picker;
    picker = null;
    if (!p) return;
    if (p.kind === 'add') {
      await guard(async () => {
        await trips.addItems(target, p.ids);
        selected.clear();
        ui.selectMode = false;
        toasts.show(`Added ${plural(p.ids.length, 'item')} to the trip`, { actionLabel: 'View', action: () => void goto(`/trips/${target}`) });
      });
    } else if (trip) {
      await guard(async () => {
        const keep = await trips.merge([trip!.id, target]);
        toasts.show('Trips merged');
        if (keep !== trip!.id) void goto(`/trips/${keep}`); else await refreshTrip();
      });
    }
  }
  async function doSplit() {
    const day = splitDay;
    splitOpen = false;
    if (!trip || !day) return;
    await guard(async () => { await trips.split(trip!.id, day); toasts.show('Split into two trips'); await refreshTrip(); });
  }
  async function deleteTrip() {
    confirmTrip = false;
    if (!trip) return;
    await guard(async () => { await trips.remove(trip!.id); toasts.show('Trip deleted. Its photos and videos are still in your library.'); void goto('/trips'); });
  }

  const filter = $derived<Filter>(
    searchView
      ? (searchChips.length ? { ...searchFilter, kind: searchFilter?.kind ?? ui.filter.kind } : { personId: -1 })
      : cleanupView
      ? { cleanup: cleanupKind ?? 'none', kind: ui.filter.kind }
      : personView
      ? { personId: personId ?? -1, kind: ui.filter.kind }
      : albumView
      ? { albumId: albumId ?? -1, kind: ui.filter.kind }
      : chatView
      ? { chatId, unsorted: unsortedView || undefined, kind: ui.filter.kind, direction: ui.filter.direction, phoneId: ui.filter.phoneId }
      : tripView
      ? { tripId: trip?.id ?? -1, hideInferred: hideInferred || undefined, kind: ui.filter.kind }
      : trashView
      ? { trashed: true, kind: ui.filter.kind }
      : {
          // Possible duplicates fold into one stack, but only in the plain library: with a filter on,
          // a hidden copy might be the one that matched.
          stackDuplicates: (mode === 'library' && ui.activeFilters === 0) || undefined,
          kind: ui.filter.kind,
          favoritesOnly: mode === 'favorites' || ui.filter.favoritesOnly || undefined,
          hasLocation: ui.filter.hasLocation || undefined,
          hideWhatsapp: ui.filter.hideWhatsapp || undefined,
          hideGraphics: ui.filter.hideGraphics || undefined,
          direction: ui.filter.direction,
          phoneId: ui.filter.phoneId,
          sourceId: ui.filter.sourceId,
          personId: ui.filter.personId
        }
  );

  // Selection never carries across views or filters: ids from another list would be surprising targets.
  $effect(() => { void mode; untrack(() => { selected.clear(); ui.selectMode = false; viewerIndex = null; filterOpen = false; }); });
  $effect(() => {
    const f = filter, z = zoomLevel;
    untrack(() => {
      library.setFilter(f);
      void library.loadSections(z);
    });
  });
  // An import finished: everything may have changed. While one runs, refresh calmly.
  $effect(() => { if (jobs.revision) untrack(() => { void library.reload(); void loadTrip(); }); });
  $effect(() => {
    if (!inTauri || jobs.current?.state !== 'running') return;
    const t = setInterval(() => void library.loadSections(zoomLevel), 3000);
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
    await guard(async () => {
      await library.trash(ids, true);
      selected.clear();
      if (cleanupView) void cleanup.load();
      toasts.show(`Moved ${plural(ids.length, 'item')} to Trash`, {
        actionLabel: 'Undo',
        action: () => void guard(async () => { await library.trash(ids, false); toasts.show(`Restored ${plural(ids.length, 'item')}`); })
      });
    });
  }
  /** "These are fine": they stop being offered for clean-up. */
  async function keep(ids: number[]) {
    if (!ids.length) return;
    try { if (inTauri) await mediaClassSet(ids, null); } catch (e) { toasts.show(String(e)); return; }
    selected.clear();
    ui.selectMode = false;
    await library.reload();
    void cleanup.load();
    toasts.show(`Kept ${plural(ids.length, 'item')}. They will not be suggested again.`);
  }
  async function restore(ids: number[]) {
    if (!ids.length) return;
    await guard(async () => {
      await library.trash(ids, false);
      selected.clear();
      toasts.show(`Restored ${plural(ids.length, 'item')}. Chat tags, favorites and locations are as you left them.`);
    });
  }
  async function askDelete(ids: number[] | null) {
    await guard(async () => {
      const s = await library.stats(ids ?? undefined);
      if (s.count) confirm = { ids, ...s };
    });
  }
  async function reallyDelete() {
    const c = confirm;
    confirm = null;
    if (!c) return;
    await guard(async () => {
      const ids = c.ids ?? (await collectAllTrashedIds());
      const r = await library.deleteForever(ids);
      selected.clear();
      toasts.show(`Deleted ${plural(r.count, 'item')} permanently (${fmtBytes(r.bytes)})`);
    });
  }
  // "Empty trash" targets everything in the trash, not just what's been scrolled into the cache.
  async function collectAllTrashedIds(): Promise<number[]> {
    const { getItems } = await import('#lib/api');
    const out: number[] = [];
    const { mockItems } = await import('#lib/mock/library');
    // Until a page comes back empty: `library.total` only counts what the photo/video filter shows.
    for (let off = 0; ; off += 2000) {
      const page = inTauri ? await getItems(off, 2000, { trashed: true }) : mockItems(off, 2000, { trashed: true });
      if (!page.length) return out;
      out.push(...page.map((i) => i.id));
    }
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

  const title = $derived(searchView ? 'Search' : cleanupView ? (CLEANUP_TITLES[cleanupKind ?? ''] ?? 'Clean-up') : mode === 'favorites' ? 'Favorites' : mode === 'trash' ? 'Trash' : mode === 'trip' ? (trip?.name ?? 'Trip') : albumView ? (album?.name ?? 'Album') : personView ? (person ? (person.name ?? 'Unnamed person') : 'Person') : chatView ? (unsortedView ? 'Unsorted' : (chat?.name ?? 'Chat')) : 'Library');
  const oneSelectedId = $derived(selected.size === 1 ? [...selected][0] : null);
  const emptyCopy = $derived(
    searchView ? (searchChips.length ? { h: 'Nothing matches', p: 'Try fewer words. Every word has to match.' } : { h: 'Search your library', p: 'Try a name, a place, a year or a month: “Nora 2019”, “Salzburg July”, “videos Alex”.' })
    : cleanupView ? { h: 'All clear', p: 'Nothing left to review here.' }
    : personView ? { h: 'No photos of this person', p: 'Their faces were found only in items that are now in the Trash.' }
    : chatView ? { h: unsortedView ? 'Nothing unsorted' : 'This chat is empty', p: unsortedView ? 'Every WhatsApp item is in a chat.' : 'Select WhatsApp items in the library and use Assign to chat.' }
    : albumView ? { h: 'This album is empty', p: 'Select photos in the library and choose “Add to album…”.' }
    : tripView ? { h: hideInferred ? 'Nothing left once inferred items are hidden' : 'This trip is empty', p: hideInferred ? 'Turn off “Hide inferred” to see them.' : 'Items you remove from a trip stay in your library.' }
    : mode === 'trash' ? { h: 'Trash is empty', p: 'Items you move to Trash wait here for 30 days before they are removed.' }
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
      <button class="btn" onclick={() => exportSome([...selected])}><Icon name="arrow" />Export…</button>
      {#if chatView}
        <button class="btn" onclick={() => (chatPicker = { kind: 'assign', ids: [...selected] })}>Move to chat…</button>
        {#if !unsortedView}<button class="btn" onclick={() => unfile([...selected])}>Remove from chat</button>{/if}
      {:else if cleanupView}
        <button class="btn" onclick={() => keep([...selected])}><Icon name="check" />Keep</button>
      {:else if albumView}
        {#if oneSelectedId !== null && album}<button class="btn" onclick={() => guard(async () => { await albumSetCover(album!.id, oneSelectedId!); await loadAlbum(); toasts.show('Cover changed'); })}>Set as cover</button>{/if}
        <button class="btn" onclick={() => removeFromAlbum([...selected])}>Remove from album</button>
      {:else if tripView}
        {#if oneSelectedId !== null}<button class="btn" onclick={() => setCover(oneSelectedId!)}>Set as cover</button>{/if}
        <button class="btn" onclick={() => removeFromTrip([...selected])}>Remove from trip</button>
      {:else}
        <button class="btn" onclick={() => (albumPicker = [...selected])}><Icon name="photo" />Add to album…</button>
        <button class="btn" onclick={() => (picker = { kind: 'add', ids: [...selected] })}><Icon name="map" />Add to trip…</button>
        <button class="btn" onclick={() => (chatPicker = { kind: 'assign', ids: [...selected] })}><Icon name="chat" />Assign chat…</button>
      {/if}
      <button class="btn" onclick={() => trash([...selected])}><Icon name="trash" />Move to Trash</button>
    {/if}
    <button class="btn ghost" onclick={() => selected.clear()}>Clear</button>
  </header>
{:else}
  <header class="top">
    {#if chatView}
      <a class="btn icon ghost" href="/chats" aria-label="Back to chats"><svg class="i" viewBox="0 0 24 24"><path d="M15 5l-7 7 7 7" /></svg></a>
      <div class="ttl">
        <a class="dim crumb" href="/chats">Chats</a><span class="faint">/</span>
        {#if chatRenaming}
          <!-- svelte-ignore a11y_autofocus -->
          <input class="rn h15" bind:value={chatDraft} aria-label="Chat name" autofocus onblur={saveChatName}
            onkeydown={(e) => { if (e.key === 'Enter') void saveChatName(); else if (e.key === 'Escape') { chatRenaming = false; } }} />
        {:else}<h1 class="h15">{title}</h1>{/if}
        <span class="dim t12">{n(library.total)} {library.total === 1 ? 'item' : 'items'}</span>
      </div>
    {:else if albumView}
      <a class="btn icon ghost" href="/albums" aria-label="Back to albums"><svg class="i" viewBox="0 0 24 24"><path d="M15 5l-7 7 7 7" /></svg></a>
      <div class="ttl">
        <a class="dim crumb" href="/albums">Albums</a><span class="faint">/</span>
        {#if albumRenaming}
          <!-- svelte-ignore a11y_autofocus -->
          <input class="rn h15" bind:value={albumDraft} aria-label="Album name" autofocus onblur={saveAlbumName}
            onkeydown={(e) => { if (e.key === 'Enter') void saveAlbumName(); else if (e.key === 'Escape') { albumRenaming = false; } }} />
        {:else}<h1 class="h15">{title}</h1>{/if}
        <span class="dim t12">{n(library.total)} {library.total === 1 ? 'item' : 'items'}</span>
      </div>
    {:else if searchView}
      {#if onsearch}<div class="sbox"><Icon name="search" />
        <!-- svelte-ignore a11y_autofocus -->
        <input class="sinp" value={searchQuery} oninput={(e) => onsearch?.(e.currentTarget.value)} placeholder="Search names, places, years… or tag:beach in chat:Family" aria-label="Search" autofocus />
        {#if searchQuery}<button class="btn icon ghost sm" aria-label="Clear search" onclick={() => onsearch?.('')}><Icon name="x" /></button>{/if}
      </div>{:else}<a class="btn icon ghost" href={backHref} aria-label="Back"><svg class="i" viewBox="0 0 24 24"><path d="M15 5l-7 7 7 7" /></svg></a><h1 class="h20">{backLabel}</h1>{/if}
      <div class="fx ai g4 chips">{#each searchChips as c, i (i)}<span class="chip" class:faint={c.kind === 'text'} title={c.kind === 'text' ? 'Matched in the file name' : c.kind}>{c.label}</span>{/each}</div>
    {:else if cleanupView}
      <a class="btn icon ghost" href="/cleanup" aria-label="Back to clean-up"><svg class="i" viewBox="0 0 24 24"><path d="M15 5l-7 7 7 7" /></svg></a>
      <div class="ttl"><a class="dim crumb" href="/cleanup">Clean-up</a><span class="faint">/</span><h1 class="h15">{title}</h1><span class="dim t12">{n(library.total)} {library.total === 1 ? 'item' : 'items'}</span></div>
    {:else if personView}
      <a class="btn icon ghost" href="/people" aria-label="Back to people"><svg class="i" viewBox="0 0 24 24"><path d="M15 5l-7 7 7 7" /></svg></a>
      <div class="ttl"><a class="dim crumb" href="/people">People</a><span class="faint">/</span>
        {#if personRenaming}
          <!-- svelte-ignore a11y_autofocus -->
          <input class="rn h15" bind:value={personDraft} aria-label="Name" autofocus onblur={savePersonName}
            onkeydown={(e) => { if (e.key === 'Enter') void savePersonName(); else if (e.key === 'Escape') { personRenaming = false; } }} />
        {:else}<h1 class="h15">{title}</h1>{/if}
        <span class="dim t12">{n(library.total)} {library.total === 1 ? 'item' : 'items'}</span></div>
    {:else if tripView}
      <a class="btn icon ghost" href="/trips" aria-label="Back to trips"><svg class="i" viewBox="0 0 24 24"><path d="M15 5l-7 7 7 7" /></svg></a>
      <div class="ttl"><a class="dim crumb" href="/trips">Trips</a><span class="faint">/</span><h1 class="h15">{title}</h1><span class="dim t12">{n(library.total)} {library.total === 1 ? 'item' : 'items'}</span></div>
    {:else}
    <div class="ttl">
      {#if mode === 'favorites'}<span style="color:var(--favorite);display:inline-flex"><Icon name="heart" filled size="l" /></span>{/if}
      <h1 class="h20">{title}</h1><span class="dim t12">{n(library.total)} {library.total === 1 ? 'item' : 'items'}</span>
    </div>
    {/if}
    <div class="grow"></div>
    {#if trashView}
      <span class="dim t12">Items are removed after 30 days.</span>
      <button class="btn out-d" disabled={library.total === 0} onclick={() => askDelete(null)}>Empty Trash…</button>
    {:else if inTauri && !isWeb && mode === 'library'}
      <button class="btn" onclick={() => jobs.importFolder()} disabled={jobs.current?.state === 'running'}>Import folder…</button>
    {/if}
    {#if chatView}
      {#if chat}
        {#if chat.hidden}<span class="chip" style="flex-shrink:0" title="Its photos are left out of the library, search and map"><Icon name="eyeoff" />Hidden</span>{/if}
        <button class="btn" onclick={() => { chatDraft = chat!.name; chatRenaming = true; }}>Rename</button>
        <button class="btn" onclick={() => (chatPicker = { kind: 'merge' })}>Merge with…</button>
        <button class="btn" onclick={toggleHidden}><Icon name="eyeoff" />{chat.hidden ? 'Show chat content again' : 'Hide chat content'}</button>
        <button class="btn out-d" onclick={() => (confirmChat = true)}>Delete chat…</button>
      {/if}
      <button class="btn icon" class:on={filterOpen || !!ui.filter.direction || ui.filter.phoneId !== undefined || !!ui.filter.kind} data-filter-btn aria-label="Filter" aria-expanded={filterOpen} title="Filter" onclick={() => (filterOpen = !filterOpen)}><Icon name="filter" /></button>
    {:else if albumView}
      {#if album}
        <button class="btn" onclick={() => { albumDraft = album!.name; albumRenaming = true; }}>Rename</button>
        <button class="btn" onclick={() => exportSome()} disabled={library.total === 0}>Export…</button>
        <button class="btn out-d" onclick={() => (confirmAlbum = true)}>Delete album…</button>
      {/if}
    {:else if tripView}
      {#if trip && trip.inferred > 0}
        <button class="btn" class:on={hideInferred} aria-pressed={hideInferred} title="Items placed in this trip by their date, without a location of their own" onclick={() => (hideInferred = !hideInferred)}>
          <Icon name="filter" />Hide inferred<span class="chip" style="height:18px;padding:0 6px;font-size:11px">{n(trip.inferred)}</span>
        </button>
      {/if}
      <button class="btn" onclick={() => exportSome()} disabled={!trip}>Export…</button>
      <button class="btn" class:on={heroOpen} aria-pressed={heroOpen} onclick={() => (heroOpen = !heroOpen)}>Overview</button>
    {:else}
    <div class="seg" role="group" aria-label="Zoom level">
      {#each zooms as z (z.id)}
        <button class:on={ui.zoom === z.id} aria-pressed={ui.zoom === z.id} onclick={() => (ui.zoom = z.id)}>{z.label}</button>
      {/each}
    </div>
    <button class="btn icon" class:on={filterOpen || ui.activeFilters > 0} data-filter-btn aria-label={ui.activeFilters ? `Filter, ${ui.activeFilters} active` : 'Filter'} aria-expanded={filterOpen} title="Filter" onclick={() => (filterOpen = !filterOpen)}><Icon name="filter" /></button>
    {/if}
    <label class="fx ai g8 dim" title="Tile size"><Icon name="grid" /><input class="rng" type="range" min="1" max="5" bind:value={ui.tileSize} style="width:84px" aria-label="Tile size" /></label>
    <button class="btn icon" class:on={ui.selectMode} aria-pressed={ui.selectMode} aria-label="Select items" title="Select" onclick={() => (ui.selectMode = !ui.selectMode)}><Icon name="select" /></button>
    <button class="btn icon" aria-label={ui.theme === 'dark' ? 'Switch to light theme' : 'Switch to dark theme'} onclick={() => ui.toggleTheme()}><Icon name={ui.theme === 'dark' ? 'sun' : 'moon'} /></button>
  </header>
{/if}

<div class="content">
 <div class="col">
  {#if mode === 'library' && memories.length && !ui.activeFilters}
    <div class="mem" aria-label="On this day">
      <span class="t11 dim mlab">On this day</span>
      {#each memories as m (m.year)}
        <a class="mcard" href="/memories/{m.year}">
          <span class="mth"><MediaThumb id={m.sample[0]} hasThumb={true} bg="#3a3a3a" /></span>
          <span class="mtx"><b class="t13">{ago(m.year)}</b><span class="t11 dim">{m.year} · {n(m.count)} {m.count === 1 ? 'item' : 'items'}</span></span>
        </a>
      {/each}
    </div>
  {/if}
  {#if personView && person}
    <div class="phero">
      <FaceCrop face={person.cover} size={256} px={112} ring />
      <div class="pi">
        {#if personRenaming || !person.name}
          <div class="fx ai g8">
            <!-- svelte-ignore a11y_autofocus -->
            <input class="rn h32 nm-in" bind:value={personDraft} placeholder={person.name ? 'Name' : 'Who is this?'} aria-label="Name" autofocus={personRenaming}
              onkeydown={(e) => { if (e.key === 'Enter') { personRenaming = true; void savePersonName(); } else if (e.key === 'Escape') { personRenaming = false; } }} />
            <button class="btn pri" disabled={!personDraft.trim()} onclick={() => { personRenaming = true; void savePersonName(); }}>Save name</button>
          </div>
        {:else}
          <div class="fx ai g8"><h2 class="h32 serif">{person.name}</h2>
            <button class="btn icon ghost" aria-label="Rename" title="Rename" onclick={() => { personDraft = person!.name ?? ''; personRenaming = true; }}><Icon name="pencil" /></button></div>
        {/if}
        <div class="dim t13">{n(person.photos)} {person.photos === 1 ? 'photo' : 'photos'}{#if person.firstUtc}{@const a = new Date(person.firstUtc * 1000).getUTCFullYear()}{@const b = new Date((person.lastUtc ?? person.firstUtc) * 1000).getUTCFullYear()} · {a === b ? a : `${a}–${b}`}{/if}</div>
        <div class="fx ai g8 wrap" style="margin-top:6px">
          <button class="btn" onclick={() => exportSome()}>Export…</button>
          <a class="btn" href="/people/{personId}/faces"><Icon name="person" />Review faces{#if person.toCheck > 0}<span class="chip warn" style="height:18px;padding:0 6px;font-size:11px">{n(person.toCheck)} to check</span>{/if}</a>
          <button class="btn" onclick={() => (personMerge = true)}><Icon name="merge" />Same person as…</button>
          <button class="btn" onclick={hidePerson}><Icon name="eyeoff" />Hide</button>
        </div>
      </div>
      {#if person.years.length > 1}
        {@const peak = Math.max(...person.years.map((y) => y.photos))}
        <div class="spark" aria-label="Photos per year">
          {#each person.years as y (y.year)}
            <div class="yc" title="{y.year}: {n(y.photos)}"><i class="yb" class:pk={y.photos === peak} style="height:{Math.max(4, (y.photos / peak) * 48)}px"></i><span class="t11 faint">{String(y.year).slice(2)}</span></div>
          {/each}
        </div>
      {/if}
    </div>
  {/if}
  {#if ui.filter.personId !== undefined && !personView}
    {@const fp = people.overview?.people.find((p) => p.id === ui.filter.personId)}
    <div class="fbar"><span class="pchip on">{#if fp}<FaceCrop face={fp.cover} size={256} px={24} />{/if}<span class="t12">{fp?.name ?? 'Person'}</span>
      <button class="btn icon ghost sm" aria-label="Clear person filter" onclick={() => (ui.filter.personId = undefined)}><Icon name="x" /></button></span>
      <span class="dim t12">{n(library.total)} {library.total === 1 ? 'photo' : 'photos'}</span></div>
  {/if}
  {#if tripView && trip && heroOpen}
    <div class="thero">
      <div class="hero">
        <TripCover id={trip.coverId} />
        <div class="scr"></div>
        <div class="act">
          <button class="hbtn" onclick={() => { ui.selectMode = true; toasts.show('Pick a photo, then choose Set as cover.'); }}>Change cover</button>
          <button class="hbtn" onclick={() => (picker = { kind: 'merge' })}>Merge with…</button>
          <button class="hbtn" disabled={trip.days.length < 2} onclick={() => { splitDay = trip!.days[1]?.date ?? ''; splitOpen = true; }}>Split at day</button>
          <button class="hbtn" aria-pressed={trip.locked} onclick={toggleLock}>{trip.locked ? 'Unlock' : 'Lock'}</button>
          <button class="hbtn" onclick={() => (confirmTrip = true)}>Delete trip</button>
        </div>
        <div class="tt">
          <div class="fx ai g12">
            {#if renaming}
              <!-- svelte-ignore a11y_autofocus -->
              <input class="rn h32" bind:value={nameDraft} aria-label="Trip name" autofocus onblur={saveName}
                onkeydown={(e) => { if (e.key === 'Enter') void saveName(); else if (e.key === 'Escape') { renaming = false; } }} />
            {:else}
              <h2 class="h32">{trip.name}</h2>
              <button class="hbtn sq" aria-label="Rename trip" title="Rename" onclick={() => { nameDraft = trip!.name; renaming = true; }}><svg class="i" viewBox="0 0 24 24"><path d="M4 20l4-1 11-11-3-3L5 16zM14 7l3 3" /></svg></button>
            {/if}
            {#if trip.auto}<span class="tag">Auto</span>{/if}
            {#if trip.locked}<span class="tag" style="border-style:solid">Locked</span>{/if}
          </div>
          <div style="margin-top:6px;opacity:.85">{dateRange(trip.startUtc, trip.endUtc, trip.utcOffsetMin)} · {n(trip.items)} items · {n(trip.dayCount)} {trip.dayCount === 1 ? 'day' : 'days'}{#if trip.places.length} · {trip.places.length} {trip.places.length === 1 ? 'place' : 'places'}{/if}</div>
        </div>
      </div>
      {#if stops.length}
        <ol class="route" aria-label="Route by day">
          {#each stops as st, i (i)}
            <li class="stop" class:cur={i === 0}><i></i><span class="t11 dim">{st.day}</span><span class="m">{st.place}</span></li>
          {/each}
        </ol>
      {/if}
    </div>
  {/if}
  <div class="gbox">
  {#if library.loaded && library.total === 0 && (!tripView || trip)}
    <div class="page-in" style="max-width:{mode === 'library' && !ui.activeFilters ? 760 : 480}px;margin:12vh auto;text-align:center">
      <h2 class="h20">{emptyCopy.h}</h2>
      <p class="dim" style="margin:8px 0 16px">{emptyCopy.p}</p>
      {#if mode === 'library' && !ui.activeFilters}
        {#if lost}<div class="banner" style="margin-bottom:16px;text-align:left"><b>Had a library here before?</b><span class="m">This folder still holds photos or backups from it.</span><a class="btn sm pri" href="/settings#backups">Restore it…</a></div>{/if}
        <!-- First run: the three ways in. -->
        <div class="start">
          <button class="startcard" onclick={() => jobs.importFolder()} disabled={!inTauri || isWeb}><Icon name="grid" size="xl" /><b>Import a folder</b><span class="dim t12">Photos and videos already on this computer. They are copied; the originals stay untouched.</span></button>
          <a class="startcard" href="/devices"><Icon name="phone" size="xl" /><b>Sync a phone</b><span class="dim t12">Photos and WhatsApp media from an Android phone. Syncing is always manual.</span></a>
          <a class="startcard" href="/devices"><Icon name="map" size="xl" /><b>Google Photos</b><span class="dim t12">Bring in a Google Takeout export, with dates, places and favorites.</span></a>
        </div>
        <p class="t12" style="margin-top:16px"><a href="/welcome" style="color:var(--accent-text)">Open the setup guide</a> <span class="dim">for USB debugging and the WhatsApp backup key.</span></p>
      {:else if mode === 'library' && ui.activeFilters}
        <button class="btn" onclick={() => ui.resetFilters()}>Reset filters</button>
      {/if}
    </div>
  {:else if !library.loaded && !library.sections.length}
    <Loading kind="tiles" label="Loading photos" />
  {:else}
    <VirtualGrid
      zoom={zoomLevel}
      {cols}
      {labelFor}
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
  </div>
 </div>
  {#if filterOpen && !tripView}<FilterPopover onclose={() => (filterOpen = false)} showFavoritesToggle={mode === 'library'} chatView={chatView} />{/if}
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

{#if chatPicker}
  <ChatPicker
    title={chatPicker.kind === 'assign' ? `Move ${plural(chatPicker.ids.length, 'item')} to a chat` : 'Merge with another chat'}
    hint={chatPicker.kind === 'assign' ? 'Only WhatsApp items can be filed in a chat.' : 'Everything goes into the chat you pick, which keeps its name.'}
    exclude={chatPicker.kind === 'merge' ? chat?.id : undefined}
    allowNew={chatPicker.kind === 'assign'}
    onpick={pickChat}
    oncancel={() => (chatPicker = null)}
  />
{/if}

{#if albumPicker}
  <AlbumPicker title={`Add ${plural(albumPicker.length, 'item')} to an album`} onpick={pickAlbum} oncancel={() => (albumPicker = null)} />
{/if}
{#if confirmAlbum}
  <ConfirmDialog title="Delete this album?" body="Its photos and videos stay in your library. Only the collection is removed." confirmLabel="Delete album" danger onconfirm={deleteAlbum} oncancel={() => (confirmAlbum = false)} />
{/if}
{#if confirmChat}
  <ConfirmDialog title="Delete this chat?" body="Its items move to Unsorted. Nothing is removed from your library." confirmLabel="Delete chat" danger onconfirm={deleteChat} oncancel={() => (confirmChat = false)} />
{/if}

{#if picker}
  <TripPicker
    title={picker.kind === 'add' ? `Add ${plural(picker.ids.length, 'item')} to a trip` : 'Merge with another trip'}
    hint={picker.kind === 'add' ? 'They are moved out of any trip they are in now.' : 'Everything goes into the earlier trip, which keeps its name.'}
    exclude={picker.kind === 'merge' ? trip?.id : undefined}
    onpick={(ids) => void pickTrip(ids[0])}
    oncancel={() => (picker = null)}
  />
{/if}

{#if splitOpen && trip}
  <div class="veil" style="position:fixed" role="presentation" onclick={(e) => e.target === e.currentTarget && (splitOpen = false)}>
    <div class="dlg" role="dialog" aria-modal="true" aria-labelledby="sp-title">
      <h3 id="sp-title">Split this trip</h3>
      <p class="dim" style="margin-top:8px">The chosen day and everything after it moves to a new trip.</p>
      <label class="fx col g8" style="margin-top:14px"><span class="t12 dim">Start the new trip on</span>
        <select class="sel" bind:value={splitDay}>
          {#each trip.days.slice(1) as d, i (d.date)}<option value={d.date}>{tripDayLabel(d.date, firstDay, d.place)}</option>{/each}
        </select>
      </label>
      <div class="acts"><button class="btn" onclick={() => (splitOpen = false)}>Cancel</button><button class="btn pri" onclick={doSplit}>Split trip</button></div>
    </div>
  </div>
{/if}

{#if confirmTrip && trip}
  <ConfirmDialog title="Delete this trip?" body="Its photos and videos stay in your library. They will not be grouped into a trip again automatically." confirmLabel="Delete trip" danger onconfirm={deleteTrip} oncancel={() => (confirmTrip = false)} />
{/if}

{#if personMerge && person}
  <MergeDialog {person} onclose={() => (personMerge = false)} onmerged={() => { personMerge = false; void people.get(person!.id).then((p) => (person = p)); void library.reload(); }} />
{/if}

<style>
  .start { display: grid; grid-template-columns: repeat(3, 1fr); gap: 12px; margin-top: 8px; text-align: left; }
  .startcard { display: flex; flex-direction: column; gap: 6px; padding: 16px; border-radius: var(--r-card); background: var(--surface-1); border: 1px solid var(--border); color: inherit; text-decoration: none; cursor: pointer; font: inherit; }
  .startcard:hover:not(:disabled) { border-color: var(--accent); }
  .startcard:disabled { opacity: .6; cursor: default; }
  .col { position: absolute; inset: 0; display: flex; flex-direction: column; }
  .gbox { position: relative; flex: 1; min-height: 0; }
  .crumb { text-decoration: none; } .crumb:hover { color: var(--text); }
  .thero { flex: none; padding: 14px 28px 0; }
  .hero { position: relative; height: 190px; border-radius: var(--r-card); overflow: hidden; background: var(--surface-2); }
  .hero .scr { position: absolute; left: 0; right: 0; bottom: 0; height: 130px; background: linear-gradient(180deg, transparent, rgba(8,8,9,.78)); }
  .hero .tt { position: absolute; left: 22px; right: 22px; bottom: 16px; color: #fff; }
  .hero .act { position: absolute; right: 14px; top: 14px; display: flex; gap: 6px; flex-wrap: wrap; justify-content: flex-end; }
  .hbtn { display: inline-flex; align-items: center; gap: 6px; height: 30px; padding: 0 11px; border-radius: var(--r-ctl); background: rgba(10,10,10,.6); color: #fff; font-size: 12px; font-weight: 500; border: 1px solid rgba(255,255,255,.14); cursor: pointer; }
  .hbtn:hover:not(:disabled) { background: rgba(10,10,10,.82); }
  .hbtn:disabled { opacity: .5; cursor: default; }
  .hbtn.sq { width: 30px; padding: 0; justify-content: center; }
  .hero :global(.tag) { height: 22px; }
  .rn { background: rgba(10,10,10,.5); border: 1px solid rgba(255,255,255,.4); border-radius: var(--r-ctl); color: #fff; padding: 0 8px; min-width: 320px; outline: none; }
  .route { list-style: none; margin: 0; padding: 18px 4px 6px; display: flex; overflow-x: auto; }
  .stop { position: relative; flex: 1 0 110px; display: flex; flex-direction: column; gap: 2px; padding-top: 20px; }
  .stop::before { content: ""; position: absolute; left: 0; right: 0; top: 5px; height: 2px; background: var(--border); }
  .stop:first-child::before { left: 6px; } .stop:last-child::before { right: calc(100% - 6px); }
  .stop i { position: absolute; left: 0; top: 0; width: 12px; height: 12px; border-radius: 50%; background: var(--bg); border: 2px solid var(--accent); }
  .stop.cur i { background: var(--accent); }
  .sel { height: 32px; padding: 0 8px; border-radius: var(--r-ctl); background: var(--surface-2); border: 1px solid var(--border); color: var(--text); font: inherit; }
.sbox { display: flex; align-items: center; gap: 8px; flex: 1; min-width: 160px; max-width: 520px; height: 36px; padding: 0 6px 0 12px; border-radius: var(--r-ctl); background: var(--surface-2); border: 1px solid var(--border); color: var(--text-dim); }
  .sbox:focus-within { border-color: var(--accent); }
  .sinp { flex: 1; min-width: 0; background: none; border: 0; outline: none; color: var(--text); font: inherit; font-size: 14px; }
  .chips { flex-wrap: nowrap; }
  .mem { display: flex; align-items: center; gap: 10px; padding: 8px 16px 0; overflow-x: auto; flex: none; }
  .mlab { flex: none; text-transform: uppercase; letter-spacing: .06em; }
  .mcard { display: flex; align-items: center; gap: 10px; flex: none; padding: 4px 12px 4px 4px; border-radius: var(--r-ctl); background: var(--surface-2); border: 1px solid var(--border); color: inherit; text-decoration: none; }
  .mcard:hover { border-color: var(--accent); }
  .mth { width: 44px; height: 44px; border-radius: 6px; overflow: hidden; display: block; position: relative; }
  .mtx { display: flex; flex-direction: column; }
  .phero { display: flex; align-items: center; gap: 24px; padding: 20px 28px 8px; }
  .pi { display: flex; flex-direction: column; gap: 4px; min-width: 0; }
  .nm-in { min-width: 280px; }
  .spark { margin-left: auto; display: flex; align-items: flex-end; gap: 4px; height: 72px; }
  .yc { display: flex; flex-direction: column; align-items: center; gap: 3px; justify-content: flex-end; }
  .yb { display: block; width: 14px; border-radius: 3px 3px 0 0; background: var(--surface-3); }
  .yb.pk { background: var(--accent); }
  .fbar { display: flex; align-items: center; gap: 12px; padding: 8px 28px 0; }
</style>
