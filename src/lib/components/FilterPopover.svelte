<script lang="ts">
  import { onMount } from 'svelte';
  import { ui } from '#lib/ui.svelte';
  import { inTauri, listSources, type SourceInfo } from '#lib/api';
  import { devices } from '#lib/devices.svelte';
  import { people } from '#lib/people.svelte';
  import FaceCrop from './FaceCrop.svelte';

  type Props = { onclose: () => void; showFavoritesToggle?: boolean; chatView?: boolean };
  let { onclose, showFavoritesToggle = true, chatView = false }: Props = $props();
  let sources = $state<SourceInfo[]>([]);
  let root: HTMLDivElement;
  let pq = $state('');

  onMount(() => {
    if (inTauri) listSources().then((s) => (sources = s), () => {});
    void devices.load();
    void people.load();
    root.focus();
  });
  const kinds = [
    { id: undefined, label: 'All' },
    { id: 'photo', label: 'Photos' },
    { id: 'video', label: 'Videos' }
  ] as const;
  const directions = [
    { id: undefined, label: 'All' },
    { id: 'sent', label: 'Sent' },
    { id: 'received', label: 'Received' }
  ] as const;
  // Whose phone: the owner if set, with the phone's name so two people on one account stay distinguishable.
  // Only people you have named: the filter is for "photos of Nora", not for anonymous groups.
  const named = $derived((people.overview?.people ?? []).filter((p) => p.name));
  const recentPeople = $derived(people.recent.map((id) => named.find((p) => p.id === id)).filter((p) => !!p));
  const matches = $derived(named.filter((p) => (p.name ?? '').toLowerCase().includes(pq.trim().toLowerCase())));
  function choose(id: number) { ui.filter.personId = id; people.remember(id); }
  const phones = $derived((devices.view?.devices ?? []).filter((d) => d.sourceId !== null).map((d) => ({ id: d.sourceId as number, label: d.owner ? `${d.owner} · ${d.model ?? d.name}` : d.name })));
</script>

<svelte:window onkeydown={(e) => e.key === 'Escape' && onclose()} onpointerdown={(e) => { if (!root.contains(e.target as Node) && !(e.target as HTMLElement).closest('[data-filter-btn]')) onclose(); }} />

<div class="pop" bind:this={root} tabindex="-1" role="dialog" aria-label="Filter" style="right:64px;top:8px;width:316px;outline:none">
  <div class="row"><span class="b">Filter</span><button class="btn ghost sm" onclick={() => ui.resetFilters()} disabled={ui.activeFilters === 0}>Reset</button></div>
  <h4>Kind</h4>
  <div class="row">
    <div class="seg sm" role="group" aria-label="Kind">
      {#each kinds as k (k.label)}
        <button class:on={ui.filter.kind === k.id} aria-pressed={ui.filter.kind === k.id} onclick={() => (ui.filter.kind = k.id)}>{k.label}</button>
      {/each}
    </div>
  </div>
  <h4>WhatsApp</h4>
  <div class="row">
    <div class="seg sm" role="group" aria-label="Sent or received">
      {#each directions as d (d.label)}
        <button class:on={ui.filter.direction === d.id} aria-pressed={ui.filter.direction === d.id} onclick={() => (ui.filter.direction = d.id)}>{d.label}</button>
      {/each}
    </div>
  </div>
  {#if phones.length > 1}
    <div class="fx wrap g4" style="padding:6px 0 4px" role="group" aria-label="Whose phone">
      <button class="chip" class:on={ui.filter.phoneId === undefined} onclick={() => (ui.filter.phoneId = undefined)}>Any phone</button>
      {#each phones as p (p.id)}
        <button class="chip" class:on={ui.filter.phoneId === p.id} aria-pressed={ui.filter.phoneId === p.id} onclick={() => (ui.filter.phoneId = p.id)}>{p.label}</button>
      {/each}
    </div>
  {/if}
  {#if !chatView}<h4>Show</h4>{/if}
  {#if showFavoritesToggle && !chatView}
    <div class="row"><span>Favorites only</span><button class="sw" class:on={ui.filter.favoritesOnly} role="switch" aria-checked={ui.filter.favoritesOnly} aria-label="Favorites only" onclick={() => (ui.filter.favoritesOnly = !ui.filter.favoritesOnly)}></button></div>
  {/if}
  {#if !chatView}
  <div class="row"><span class="fx ai g8"><i class="dot" style="background:var(--wa)"></i>WhatsApp media</span><button class="sw" class:on={!ui.filter.hideWhatsapp} role="switch" aria-checked={!ui.filter.hideWhatsapp} aria-label="Show WhatsApp media" onclick={() => (ui.filter.hideWhatsapp = !ui.filter.hideWhatsapp)}></button></div>
  <div class="row"><span>Memes, GIFs &amp; stickers</span><button class="sw" class:on={!ui.filter.hideGraphics} role="switch" aria-checked={!ui.filter.hideGraphics} aria-label="Show memes, GIFs and stickers" onclick={() => (ui.filter.hideGraphics = !ui.filter.hideGraphics)}></button></div>
  <div class="row"><span>Has location</span><button class="sw" class:on={ui.filter.hasLocation} role="switch" aria-checked={ui.filter.hasLocation} aria-label="Has location" onclick={() => (ui.filter.hasLocation = !ui.filter.hasLocation)}></button></div>
  {/if}
  {#if named.length && !chatView}
    <h4>Person</h4>
    <label class="search" style="margin:2px 0 6px"><input bind:value={pq} placeholder="Search people" aria-label="Search people" /></label>
    <div class="plist2" role="listbox" aria-label="People">
      {#if !pq.trim()}
        <button class="pr" class:on={ui.filter.personId === undefined} role="option" aria-selected={ui.filter.personId === undefined} onclick={() => (ui.filter.personId = undefined)}><span class="t12">Everyone</span></button>
        {#if recentPeople.length}<div class="t11 faint sh">Recent</div>
          {#each recentPeople as p (p.id)}{@render prow(p)}{/each}
          <div class="t11 faint sh">All</div>
        {/if}
      {/if}
      {#each matches as p (p.id)}{@render prow(p)}{:else}
        <div class="dim t12" style="padding:8px 4px">No one named “{pq.trim()}”. <a href="/people" onclick={onclose}>Open People</a></div>
      {/each}
    </div>
  {/if}
  {#if sources.length && !chatView}
    <h4>Source</h4>
    <div class="fx wrap g4" style="padding:4px 0 6px">
      <button class="chip" class:on={ui.filter.sourceId === undefined} onclick={() => (ui.filter.sourceId = undefined)}>All</button>
      {#each sources as s (s.id)}
        <button class="chip" class:on={ui.filter.sourceId === s.id} onclick={() => (ui.filter.sourceId = s.id)} title={s.name}>{s.name.split('/').filter(Boolean).pop() ?? s.name} · {s.items.toLocaleString('en')}</button>
      {/each}
    </div>
  {/if}
</div>

{#snippet prow(p: NonNullable<(typeof named)[number]>)}
  <button class="pr" class:on={ui.filter.personId === p.id} role="option" aria-selected={ui.filter.personId === p.id} onclick={() => choose(p.id)}>
    <FaceCrop face={p.cover} size={256} px={24} /><span class="t12 grow">{p.name}</span><span class="faint t11">{p.photos.toLocaleString('en')}</span>
  </button>
{/snippet}

<style>
  .plist2 { max-height: 220px; overflow-y: auto; display: flex; flex-direction: column; gap: 1px; }
  .pr { display: flex; align-items: center; gap: 8px; padding: 4px 6px; border-radius: var(--r-ctl); background: none; border: 1px solid transparent; color: inherit; cursor: pointer; text-align: left; }
  .pr:hover { background: var(--surface-2); }
  .pr.on { border-color: var(--accent); background: var(--accent-soft); }
  .sh { padding: 6px 6px 2px; text-transform: uppercase; letter-spacing: .06em; }
</style>
