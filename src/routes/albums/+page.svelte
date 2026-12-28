<script lang="ts">
  import Loading from '#lib/components/Loading.svelte';
  import { onMount } from 'svelte';
  import { goto } from '$app/navigation';
  import TripCover from '#lib/components/TripCover.svelte';
  import { albumsList, albumCreate, type Album } from '#lib/api';
  import { toasts } from '#lib/toasts.svelte';

  let albums = $state<Album[] | null>(null);
  let creating = $state(false);
  let name = $state('');
  onMount(() => void albumsList().then((a) => (albums = a)));
  async function create() {
    const n = name.trim();
    if (!n) return;
    try { const id = await albumCreate(n); await goto(`/albums/${id}`); } catch (e) { toasts.show(String(e instanceof Error ? e.message : e)); }
  }
</script>

<header class="top">
  <div class="ttl"><h1 class="h20">Albums</h1>{#if albums?.length}<span class="dim t12">{albums.length} {albums.length === 1 ? 'album' : 'albums'}</span>{/if}</div>
  <div class="grow"></div>
  {#if creating}
    <!-- svelte-ignore a11y_autofocus -->
    <input class="rn" bind:value={name} placeholder="Album name" aria-label="Album name" autofocus onkeydown={(e) => { if (e.key === 'Enter') void create(); else if (e.key === 'Escape') creating = false; }} />
    <button class="btn pri" disabled={!name.trim()} onclick={create}>Create</button>
    <button class="btn ghost" onclick={() => (creating = false)}>Cancel</button>
  {:else}
    <button class="btn" onclick={() => { name = ''; creating = true; }}>New album</button>
  {/if}
</header>

<div class="content">
  <div class="page-in">
    {#if !albums}<Loading kind="cards" />{/if}
    {#if albums && !albums.length}
      <div style="text-align:center;margin:12vh auto;max-width:440px">
        <h2 class="h20">No albums yet</h2>
        <p class="dim" style="margin:8px 0 16px">Albums are collections you fill by hand: select photos anywhere in the app and choose “Add to album…”. An item can be in several albums, and deleting an album never deletes photos.</p>
      </div>
    {:else if albums}
      <div class="grid">
        {#each albums as a (a.id)}
          <a class="card al" href="/albums/{a.id}">
            <span class="cv"><TripCover id={a.coverId} size={256} /></span>
            <span class="nm">{a.name}</span>
            <span class="dim t12">{a.items.toLocaleString('en')} {a.items === 1 ? 'item' : 'items'}</span>
          </a>
        {/each}
      </div>
    {/if}
  </div>
</div>

<style>
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(200px, 1fr)); gap: 16px; padding: 16px 20px 24px; }
  .al { display: flex; flex-direction: column; gap: 2px; padding: 8px 8px 12px; color: inherit; text-decoration: none; }
  .al:hover { border-color: var(--accent); }
  .cv { position: relative; aspect-ratio: 4 / 3; border-radius: 6px; overflow: hidden; background: var(--surface-2); margin-bottom: 8px; }
  .nm { font-weight: 500; padding: 0 4px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .al .dim { padding: 0 4px; }
  .rn { height: 32px; padding: 0 10px; border-radius: var(--r-ctl); background: var(--surface-2); border: 1px solid var(--accent); color: var(--text); font: inherit; width: 220px; }
</style>
