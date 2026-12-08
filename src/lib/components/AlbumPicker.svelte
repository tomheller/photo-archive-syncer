<script lang="ts">
  import { onMount } from 'svelte';
  import TripCover from './TripCover.svelte';
  import { albumsList, albumCreate, type Album } from '#lib/api';

  type Props = { title: string; onpick: (albumId: number, name: string) => void; oncancel: () => void; /** Items to put in a new album, if the user makes one here. */ ids?: number[] };
  let { title, onpick, oncancel, ids }: Props = $props();
  let all = $state<Album[]>([]);
  let q = $state('');
  let input: HTMLInputElement;
  let err = $state('');
  const shown = $derived(all.filter((a) => a.name.toLowerCase().includes(q.trim().toLowerCase())));
  const exact = $derived(all.some((a) => a.name.toLowerCase() === q.trim().toLowerCase()));

  onMount(() => { input.focus(); void albumsList().then((o) => (all = o)); });
  async function create() {
    err = '';
    try { const name = q.trim(); const id = await albumCreate(name); onpick(id, name); } catch (e) { err = String(e instanceof Error ? e.message : e); }
  }
</script>

<svelte:window onkeydown={(e) => { if (e.key === 'Escape') { e.stopPropagation(); oncancel(); } }} />

<div class="veil" style="position:fixed" role="presentation" onclick={(e) => e.target === e.currentTarget && oncancel()}>
  <div class="dlg" role="dialog" aria-modal="true" aria-labelledby="ap-title" style="width:440px">
    <h3 id="ap-title">{title}</h3>
    <label class="search" style="margin-top:14px"><input bind:this={input} bind:value={q} placeholder="Find an album, or name a new one" aria-label="Album name"
      onkeydown={(e) => { if (e.key === 'Enter' && q.trim() && !exact && !shown.length) void create(); }} /></label>
    <ul class="aplist" aria-label="Albums">
      {#each shown as a (a.id)}
        <li><button onclick={() => onpick(a.id, a.name)}>
          <span class="th"><TripCover id={a.coverId} size={256} /></span>
          <span class="tx"><span class="nm">{a.name}</span><span class="dim t12">{a.items.toLocaleString('en')} {a.items === 1 ? 'item' : 'items'}</span></span>
        </button></li>
      {/each}
      {#if q.trim() && !exact}
        <li><button class="mk" onclick={create}><span class="plus">+</span><span class="nm">New album “{q.trim()}”</span></button></li>
      {:else if !shown.length}
        <li class="dim" style="padding:16px 4px">No albums yet. Type a name to make the first one.</li>
      {/if}
    </ul>
    {#if err}<p class="err-t t12" style="margin-top:8px">{err}</p>{/if}
    <div class="acts"><button class="btn" onclick={oncancel}>Cancel</button></div>
  </div>
</div>

<style>
  .aplist { list-style: none; margin: 12px 0 0; padding: 0; max-height: 320px; overflow-y: auto; display: flex; flex-direction: column; gap: 2px; }
  .aplist button { display: flex; align-items: center; gap: 12px; width: 100%; padding: 6px; border-radius: var(--r-ctl); text-align: left; background: none; border: 1px solid transparent; color: inherit; cursor: pointer; }
  .aplist button:hover { background: var(--surface-2); }
  .th { position: relative; width: 56px; height: 42px; border-radius: 4px; overflow: hidden; flex: none; background: var(--surface-2); }
  .tx { display: flex; flex-direction: column; min-width: 0; flex: 1; }
  .nm { font-size: 13px; font-weight: 500; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .plus { width: 56px; text-align: center; font-size: 20px; color: var(--accent-text); }
</style>
