<script lang="ts">
  import { onMount } from 'svelte';
  import { ui } from '#lib/ui.svelte';
  import { inTauri, listSources, type SourceInfo } from '#lib/api';

  type Props = { onclose: () => void; showFavoritesToggle?: boolean; chatView?: boolean };
  let { onclose, showFavoritesToggle = true, chatView = false }: Props = $props();
  let sources = $state<SourceInfo[]>([]);
  let root: HTMLDivElement;

  onMount(() => {
    if (inTauri) listSources().then((s) => (sources = s), () => {});
    root.focus();
  });
  const kinds = [
    { id: undefined, label: 'All' },
    { id: 'photo', label: 'Photos' },
    { id: 'video', label: 'Videos' }
  ] as const;
  const directions = [
    { id: undefined, label: 'All' },
    { id: 'sent', label: 'Sent by me' },
    { id: 'received', label: 'Received' }
  ] as const;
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
  {#if !chatView}<h4>Show</h4>{/if}
  {#if showFavoritesToggle && !chatView}
    <div class="row"><span>Favorites only</span><button class="sw" class:on={ui.filter.favoritesOnly} role="switch" aria-checked={ui.filter.favoritesOnly} aria-label="Favorites only" onclick={() => (ui.filter.favoritesOnly = !ui.filter.favoritesOnly)}></button></div>
  {/if}
  {#if !chatView}
  <div class="row"><span class="fx ai g8"><i class="dot" style="background:var(--wa)"></i>WhatsApp media</span><button class="sw" class:on={!ui.filter.hideWhatsapp} role="switch" aria-checked={!ui.filter.hideWhatsapp} aria-label="Show WhatsApp media" onclick={() => (ui.filter.hideWhatsapp = !ui.filter.hideWhatsapp)}></button></div>
  <div class="row"><span>Has location</span><button class="sw" class:on={ui.filter.hasLocation} role="switch" aria-checked={ui.filter.hasLocation} aria-label="Has location" onclick={() => (ui.filter.hasLocation = !ui.filter.hasLocation)}></button></div>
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
