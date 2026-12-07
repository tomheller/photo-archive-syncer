<script lang="ts">
  import { onMount } from 'svelte';
  import FaceCrop from '#lib/components/FaceCrop.svelte';
  import Icon from '#lib/components/Icon.svelte';
  import { people } from '#lib/people.svelte';
  import { jobs } from '#lib/jobs.svelte';
  import { toasts } from '#lib/toasts.svelte';
  import type { PersonCard } from '#lib/api';

  let loaded = $state(false);
  let q = $state('');
  let search = $state<HTMLInputElement>();
  let naming = $state<number | null>(null);
  let draft = $state('');
  let allToName = $state(false);
  let hideRow = $state(typeof localStorage !== 'undefined' && localStorage.getItem('pas.hideToName') === '1');
  let deferred = $state(typeof localStorage !== 'undefined' && localStorage.getItem('pas.peopleDeferred') === '1');
  let explain = $state(false);
  const o = $derived(people.overview);
  const n = (v: number) => v.toLocaleString('en');
  const job = $derived(jobs.current);
  const scanning = $derived(job?.state === 'running' && job.kind === 'face_scan');
  const busy = $derived(job?.state === 'running');

  const match = (p: PersonCard) => !q.trim() || (p.name ?? '').toLowerCase().includes(q.trim().toLowerCase());
  const named = $derived((o?.people ?? []).filter((p) => p.name && match(p)));
  const toName = $derived(q.trim() ? [] : (o?.people ?? []).filter((p) => !p.name));
  const shownToName = $derived(allToName ? toName : toName.slice(0, 20));

  onMount(() => void people.load().then(() => (loaded = true)));
  $effect(() => { if (jobs.revision) void people.load(); });
  // the list grows while a scan runs
  $effect(() => {
    if (!scanning) return;
    const t = setInterval(() => void people.load(), 4000);
    return () => clearInterval(t);
  });
  // time left, from how fast the scan has gone so far
  let began = 0, doneAtStart = 0;
  $effect(() => { if (scanning && !began) { began = Date.now(); doneAtStart = job?.done ?? 0; } if (!scanning) began = 0; });
  const eta = $derived.by(() => {
    if (!scanning || !job || !began) return '';
    const done = job.done - doneAtStart, secs = (Date.now() - began) / 1000;
    if (done < 20 || secs < 5) return '';
    const left = ((job.total - job.done) / (done / secs)) / 60;
    return left < 1 ? 'less than a minute left' : `about ${Math.round(left)} ${Math.round(left) === 1 ? 'minute' : 'minutes'} left`;
  });

  async function scan() {
    try { await people.scan(); } catch (e) { toasts.show(String(e)); }
  }
  function later() {
    deferred = true;
    localStorage.setItem('pas.peopleDeferred', '1');
  }
  async function saveName(p: PersonCard) {
    const name = draft.trim();
    naming = null;
    if (!name) return;
    try { await people.rename(p.id, name); await people.load(); toasts.show(`Named ${name}`); } catch (e) { toasts.show(String(e)); }
  }
  function startNaming(e: Event, p: PersonCard) {
    e.preventDefault(); e.stopPropagation();
    naming = p.id; draft = '';
  }
</script>

<svelte:window onkeydown={(e) => { if (e.key === '/' && !(e.target as HTMLElement).closest('input, textarea')) { e.preventDefault(); search?.focus(); } }} />

<header class="top">
  <div class="ttl"><h1 class="h20">People</h1>{#if o && (named.length || toName.length)}<span class="dim t12">{n((o.people ?? []).filter((p) => p.name).length)} named · {n((o.people ?? []).filter((p) => !p.name).length)} to name</span>{/if}</div>
  <div class="grow"></div>
  {#if o && o.faces > 0}
    <div class="search" style="width:220px"><Icon name="search" /><input bind:this={search} bind:value={q} placeholder="Search people" aria-label="Search people" /><span class="kbd">/</span></div>
    {#if o.singles > 0}
      <label class="fx ai g8 dim t12"><button class="sw" class:on={people.showSingles} role="switch" aria-checked={people.showSingles} aria-label="Show groups seen only once" onclick={async () => { people.showSingles = !people.showSingles; await people.load(); }}></button>Show {n(o.singles)} seen only once</label>
    {/if}
  {/if}
  {#if o && o.consent}
    <button class="btn" disabled={busy || o.pending === 0} onclick={scan} title={o.pending === 0 ? 'Every photo has been scanned' : 'Find faces in photos not scanned yet'}><Icon name="refresh" />Scan for faces{#if o.pending > 0} · {n(o.pending)} new{/if}</button>
  {/if}
</header>

<div class="content">
  <div class="scroll wide y" style="padding-top:20px;padding-bottom:48px">
    {#if !loaded}
      <div class="pgrid">{#each [0, 1, 2, 3, 4, 5, 6, 7] as i (i)}<div class="pcard" style="height:150px"></div>{/each}</div>
    {:else if o && !o.consent && o.faces === 0 && !deferred}
      <!-- First use: say what happens, once, before anything starts. -->
      <div class="first">
        <div class="mark"><svg class="i" viewBox="0 0 24 24"><path d="M4 8V6a2 2 0 0 1 2-2h2M16 4h2a2 2 0 0 1 2 2v2M20 16v2a2 2 0 0 1-2 2h-2M8 20H6a2 2 0 0 1-2-2v-2M9 10h.01M15 10h.01M9.5 14.5c.7.7 1.5 1 2.5 1s1.8-.3 2.5-1" /></svg></div>
        <h2 class="h20">Find the people in your photos</h2>
        <p class="dim" style="max-width:340px;margin:0">The app looks for faces and groups the ones that look alike, so you can browse every photo of someone. It all happens on this computer. Nothing is uploaded.</p>
        <div class="fx col g8 t12 dim pts">
          <span class="fx ai g8"><Icon name="check" />About {Math.max(1, Math.round(o.pending / 1700))} {Math.max(1, Math.round(o.pending / 1700)) === 1 ? 'minute' : 'minutes'} for {n(o.pending)} photos</span>
          <span class="fx ai g8"><Icon name="check" />Runs in the background while you browse</span>
          <span class="fx ai g8"><Icon name="check" />Face data is a file in your library. Delete it any time in Settings</span>
        </div>
        <div class="fx col ai g8" style="margin-top:6px"><button class="btn pri lg" disabled={busy || o.pending === 0} onclick={scan}>Scan for faces</button><button class="btn ghost" onclick={later}>Not now</button></div>
      </div>
    {:else if o && !o.consent && o.faces === 0}
      <div class="first"><h2 class="h20">Faces are not scanned yet</h2><p class="dim" style="margin:0">Scanning happens on this computer only, and you start it yourself.</p><button class="btn" onclick={() => { deferred = false; localStorage.removeItem('pas.peopleDeferred'); }}>Find the people in your photos</button></div>
    {:else if o && o.faces === 0 && !scanning}
      <div class="first">
        <svg class="i xl dim" viewBox="0 0 24 24" style="width:40px;height:40px"><path d="M4 8V6a2 2 0 0 1 2-2h2M16 4h2a2 2 0 0 1 2 2v2M20 16v2a2 2 0 0 1-2 2h-2M8 20H6a2 2 0 0 1-2-2v-2M8 12h8" /></svg>
        <h2 class="h20">No faces found</h2>
        <p class="dim" style="max-width:320px;margin:0">Looked through {n(o.scanned)} photos. Faces that are very small, turned away or blurred are skipped, so a library of landscapes can come up empty.</p>
        {#if explain}<p class="t12 dim" style="max-width:360px;margin:0">A face has to be at least about 32 pixels wide in the thumbnail and clearly visible. Photos you add later are checked automatically unless you turn that off in Settings.</p>{/if}
        <div class="fx g8" style="margin-top:6px"><button class="btn" disabled={busy} onclick={scan}>Scan again</button><button class="btn ghost" onclick={() => (explain = !explain)}>How it works</button></div>
      </div>
    {:else if o}
      {#if scanning && job}
        <div class="banner scan" role="status">
          <div class="fx ai jb"><span class="fx ai g8 m"><span class="spin"></span>Looking for faces</span><button class="btn sm" onclick={() => jobs.cancel()}>Stop</button></div>
          <div class="prog" role="progressbar" aria-label="Face scan progress" aria-valuenow={job.done} aria-valuemax={job.total}><i style="width:{job.total ? (job.done / job.total) * 100 : 0}%"></i></div>
          <span class="t12 dim">{n(job.done)} of {n(job.total)} photos{#if eta} · {eta}{/if}. You can keep browsing.</span>
        </div>
      {/if}
      <p class="dim fx ai g8" style="max-width:720px;margin:0"><Icon name="lock" />Faces are found and grouped on this computer. Nothing is uploaded, and you can hide a person or remove all face data in Settings.</p>

      {#if named.length || !q.trim()}
        <div class="fx ai jb sh"><h2 class="h20">People</h2><span class="t12 dim">Most photos first</span></div>
        {#if named.length}
          <div class="pgrid">
            {#each named as p (p.id)}
              <a class="pcard" href="/people/{p.id}" aria-label="{p.name}, {n(p.photos)} photos">
                <FaceCrop face={p.cover} px={88} size={256} />
                <span class="nm">{p.name}</span><span class="ct">{n(p.photos)} {p.photos === 1 ? 'photo' : 'photos'}</span>
              </a>
            {/each}
          </div>
        {:else}
          <p class="t12 dim" style="margin:8px 0 0">Nobody is named yet. Name the groups below, or open one to see its photos.</p>
        {/if}
      {/if}
      {#if q.trim() && named.length === 0}
        <div class="nomatch"><span class="m">Nothing matches “{q}”</span><span class="t12 dim">Check the spelling, or clear the search to see the unnamed groups.</span><button class="btn sm" onclick={() => (q = '')}>Clear search</button></div>
      {/if}

      {#if toName.length && !hideRow}
        <div class="fx ai jb sh" style="padding-top:32px"><div class="fx ai g12"><h2 class="h20">To name</h2><span class="chip">{n(toName.length)} {toName.length === 1 ? 'group' : 'groups'}{people.showSingles ? '' : ' with 2 or more photos'}</span></div><button class="btn ghost sm" onclick={() => { hideRow = true; localStorage.setItem('pas.hideToName', '1'); }}>Hide this row</button></div>
        <p class="t12 dim" style="margin:0 0 12px">Click a face to open it, or type a name straight away. Skip any you don't recognise.</p>
        <div class="pgrid sm">
          {#each shownToName as p (p.id)}
            <a class="pcard sm" class:hv={naming === p.id} href="/people/{p.id}" aria-label="Unnamed, {n(p.photos)} photos">
              <FaceCrop face={p.cover} px={64} size={256} />
              {#if naming === p.id}
                <!-- svelte-ignore a11y_autofocus -->
                <input class="qn" bind:value={draft} placeholder="Name" aria-label="Name this person" autofocus
                  onclick={(e) => { e.preventDefault(); e.stopPropagation(); }}
                  onkeydown={(e) => { e.stopPropagation(); if (e.key === 'Enter') void saveName(p); else if (e.key === 'Escape') naming = null; }} onblur={() => void saveName(p)} />
              {:else}
                <span class="nm unn">Unnamed</span>
              {/if}
              <span class="ct">{n(p.photos)} {p.photos === 1 ? 'photo' : 'photos'}</span>
              {#if naming !== p.id}<button class="btn ghost sm icon nbtn" aria-label="Name this person" onclick={(e) => startNaming(e, p)}><Icon name="pencil" /></button>{/if}
            </a>
          {/each}
        </div>
        {#if toName.length > 20 && !allToName}<div class="fx jc" style="padding:16px 0 0"><button class="btn" onclick={() => (allToName = true)}>Show all {n(toName.length)}</button></div>{/if}
        {#if !people.showSingles && o.singles > 0}<p class="t12 faint" style="padding:20px 0 0">{n(o.singles)} groups seen once are hidden.</p>{/if}
      {/if}
    {/if}
  </div>
</div>

<style>
  .pgrid { display: grid; grid-template-columns: repeat(auto-fill, minmax(124px, 1fr)); gap: 12px; margin-top: 12px; }
  .pgrid.sm { grid-template-columns: repeat(auto-fill, minmax(96px, 1fr)); gap: 10px; margin-top: 0; }
  .pcard { text-decoration: none; color: inherit; }
  .pcard.sm { position: relative; }
  .sh { padding-top: 24px; }
  .first { display: flex; flex-direction: column; align-items: center; text-align: center; gap: 16px; margin: 9vh auto 0; max-width: 460px; }
  .mark { width: 84px; height: 84px; border-radius: 22px; background: var(--surface-2); display: grid; place-items: center; color: var(--accent-text); }
  .mark .i { width: 44px; height: 44px; stroke-width: 1.3; }
  .pts { text-align: left; }
  .pts :global(.i) { color: var(--success); }
  .scan { flex-direction: column; align-items: stretch; gap: 8px; margin-bottom: 16px; }
  .nomatch { display: flex; flex-direction: column; align-items: center; gap: 6px; padding: 28px 12px; text-align: center; }
</style>
