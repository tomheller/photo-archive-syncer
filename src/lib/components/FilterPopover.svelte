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
  <div class="row"><span>Has location</span><button class="sw" class:on={ui.filter.hasLocation} role="switch" aria-checked={ui.filter.hasLocation} aria-label="Has location" onclick={() => (ui.filter.hasLocation = !ui.filter.hasLocation)}></button></div>
  {/if}
  {#if named.length && !chatView}
    <h4>Person</h4>
    <div class="fx wrap g4" style="padding:4px 0 6px">
      <button class="chip" class:on={ui.filter.personId === undefined} onclick={() => (ui.filter.personId = undefined)}>Anyone</button>
      {#each named as p (p.id)}
        <button class="chip" class:on={ui.filter.personId === p.id} aria-pressed={ui.filter.personId === p.id} onclick={() => (ui.filter.personId = p.id)}><span class="pface"><FaceCrop face={p.cover} size={256} round /></span>{p.name}</button>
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

<style>
  .pface { display: inline-block; width: 16px; height: 16px; margin-right: 6px; vertical-align: -3px; flex: none; }
</style>
