<script lang="ts">
  import { onMount } from 'svelte';
  import FaceCrop from '#lib/components/FaceCrop.svelte';
  import Icon from '#lib/components/Icon.svelte';
  import { people } from '#lib/people.svelte';
  import { jobs } from '#lib/jobs.svelte';
  import { toasts } from '#lib/toasts.svelte';

  let loaded = $state(false);
  const o = $derived(people.overview);
  const n = (v: number) => v.toLocaleString('en');
  const scanning = $derived(jobs.current?.state === 'running' && jobs.current.kind === 'face_scan');
  const busy = $derived(jobs.current?.state === 'running');

  onMount(() => void people.load().then(() => (loaded = true)));
  $effect(() => { if (jobs.revision) void people.load(); });
  // the list grows while a scan runs
  $effect(() => {
    if (!scanning) return;
    const t = setInterval(() => void people.load(), 4000);
    return () => clearInterval(t);
  });

  async function scan() {
    try { await people.scan(); } catch (e) { toasts.show(String(e)); }
  }
  async function singles(v: boolean) {
    people.showSingles = v;
    await people.load();
  }
</script>

<header class="top">
  <div class="ttl"><h1 class="h20">People</h1>{#if o && o.people.length}<span class="dim t12">{n(o.people.length)} {o.people.length === 1 ? 'person' : 'people'}</span>{/if}</div>
  <div class="grow"></div>
  {#if o && o.singles > 0}
    <label class="fx ai g8 t12 dim"><input type="checkbox" checked={people.showSingles} onchange={(e) => singles(e.currentTarget.checked)} /> Show {n(o.singles)} seen only once</label>
  {/if}
  {#if scanning}
    <span class="t12 dim fx ai g8"><span class="spin"></span>Scanning {n(jobs.current?.done ?? 0)} of {n(jobs.current?.total ?? 0)}</span>
    <button class="btn" onclick={() => jobs.cancel()}>Stop</button>
  {:else}
    <button class="btn" disabled={busy || !o || o.pending === 0} onclick={scan} title={o && o.pending === 0 ? 'Every photo has been scanned' : 'Find faces in photos not scanned yet'}><Icon name="person" />Scan for faces{#if o && o.pending > 0} · {n(o.pending)}{/if}</button>
  {/if}
</header>

<div class="content">
  <div class="pscroll">
    {#if !loaded}
      <div class="pgrid">{#each [0, 1, 2, 3, 4, 5] as i (i)}<div class="card" style="aspect-ratio:1"></div>{/each}</div>
    {:else if o && o.people.length === 0}
      <div class="page-in" style="max-width:480px;margin:12vh auto;text-align:center">
        <h2 class="h20">{o.scanned === 0 ? 'Find the people in your photos' : 'No faces found yet'}</h2>
        <p class="dim" style="margin:8px 0 16px">Faces are found and compared on this computer only: nothing leaves it. You name the people once, and everything is grouped around your answers.</p>
        <button class="btn pri" disabled={busy || o.pending === 0} onclick={scan}>Scan {n(o.pending)} {o.pending === 1 ? 'item' : 'items'} for faces</button>
      </div>
    {:else if o}
      <p class="dim lead">Open a person to see their photos; “Review faces” there is where you name them. If two entries are the same person, merge them; if a face is in the wrong place, take it out. Your corrections are kept when new photos are scanned.{#if o.pending > 0}<span>&nbsp;{n(o.pending)} {o.pending === 1 ? 'item has' : 'items have'} not been scanned yet.</span>{/if}</p>
      <div class="pgrid">
        {#each o.people as p (p.id)}
          <a class="pcard" href="/people/{p.id}" aria-label="{p.name ?? 'Unnamed person'}, {n(p.photos)} photos">
            <FaceCrop face={p.cover} />
            <span class="nm" class:faint={!p.name}>{p.name ?? 'Unnamed'}</span>
            <span class="t12 dim">{n(p.photos)} {p.photos === 1 ? 'photo' : 'photos'}</span>
          </a>
        {/each}
      </div>
    {/if}
  </div>
</div>

<style>
  .pscroll { position: absolute; inset: 0; overflow-y: auto; padding: 20px 28px 48px; }
  .lead { margin: 0 0 20px; max-width: 70ch; }
  .pgrid { display: grid; grid-template-columns: repeat(auto-fill, minmax(150px, 1fr)); gap: 20px 16px; }
  .pcard { display: flex; flex-direction: column; gap: 4px; text-decoration: none; color: inherit; border-radius: var(--r-card); }
  .pcard:hover :global(.fc) { box-shadow: 0 0 0 2px var(--accent); }
  .pcard :global(.fc) { border-radius: var(--r-card); }
  .nm { font-weight: 500; margin-top: 4px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  input[type='checkbox'] { accent-color: var(--accent); }
</style>
