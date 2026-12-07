<script lang="ts">
  import { onMount } from 'svelte';
  import { page } from '$app/state';
  import { goto } from '$app/navigation';
  import FaceCrop from '#lib/components/FaceCrop.svelte';
  import Icon from '#lib/components/Icon.svelte';
  import { people } from '#lib/people.svelte';
  import { toasts } from '#lib/toasts.svelte';
  import type { PersonDetail, PersonCard } from '#lib/api';

  const id = $derived(Number(page.params.id));
  const PAGE = 240;
  let limit = $state(PAGE);
  let d = $state<PersonDetail | null>(null);
  let name = $state('');
  let picked = $state(new Set<number>());
  let mergeOpen = $state(false);
  let others = $state<PersonCard[]>([]);
  let q = $state('');
  const n = (v: number) => v.toLocaleString('en');

  async function load() {
    try {
      d = await people.get(id, limit);
      name = d.name ?? '';
    } catch {
      void goto('/people');
    }
  }
  onMount(() => void load());

  async function saveName() {
    if (!d || name.trim() === (d.name ?? '')) return;
    await people.rename(d.id, name);
    await load();
  }
  function toggle(fid: number) {
    const s = new Set(picked);
    s.has(fid) ? s.delete(fid) : s.add(fid);
    picked = s;
  }
  async function setCover() {
    if (!d || picked.size !== 1) return;
    try {
      await people.setCover(d.id, [...picked][0]);
      picked = new Set();
      toasts.show('Cover changed');
      await load();
    } catch (e) { toasts.show(String(e)); }
  }
  async function more() {
    limit += PAGE;
    await load();
  }
  async function notThem() {
    if (!d || !picked.size) return;
    const count = picked.size;
    try {
      const to = await people.splitOff([...picked]);
      picked = new Set();
      toasts.show(`${n(count)} ${count === 1 ? 'face' : 'faces'} moved to a new person`, { actionLabel: 'Open', action: () => void goto(`/people/${to}/faces`) });
      await load();
      if (d && d.faces === 0) void goto(`/people/${to}/faces`);
    } catch (e) { toasts.show(String(e)); }
  }
  async function openMerge() {
    await people.load();
    others = (people.overview?.people ?? []).filter((p) => p.id !== id);
    q = '';
    mergeOpen = true;
  }
  async function mergeInto(target: PersonCard) {
    mergeOpen = false;
    try {
      await people.merge([id], target.id);
      toasts.show(`Merged into ${target.name ?? 'the other person'}`);
      void goto(`/people/${target.id}/faces`);
    } catch (e) { toasts.show(String(e)); }
  }
  async function hide() {
    if (!d) return;
    await people.hide(d.id, true);
    toasts.show('Hidden. They no longer appear in People.');
    void goto('/people');
  }
  const shown = $derived(others.filter((p) => (p.name ?? 'Unnamed').toLowerCase().includes(q.trim().toLowerCase())));
</script>

<svelte:window onkeydown={(e) => { if (e.key === 'Escape') { if (mergeOpen) mergeOpen = false; else picked = new Set(); } }} />

<header class="top">
  <a class="btn icon ghost" href="/people/{id}" aria-label="Back to photos"><svg class="i" viewBox="0 0 24 24"><path d="M15 5l-7 7 7 7" /></svg></a>
  <div class="ttl">
    <a class="dim crumb" href="/people">People</a><span class="faint">/</span>
    <input class="rn h15" bind:value={name} placeholder="Add a name" aria-label="Name" onblur={saveName} onkeydown={(e) => { if (e.key === 'Enter') e.currentTarget.blur(); }} />
    {#if d}<span class="dim t12">{n(d.photos)} {d.photos === 1 ? 'photo' : 'photos'}</span>{/if}
  </div>
  <div class="grow"></div>
  {#if picked.size}
    <span class="t12 dim">{n(picked.size)} selected</span>
    {#if picked.size === 1}<button class="btn" onclick={setCover}>Use as cover</button>{/if}
    <button class="btn pri" onclick={notThem}>Not {name.trim() || 'this person'}</button>
    <button class="btn ghost" onclick={() => (picked = new Set())}>Clear</button>
  {:else}
    <a class="btn" href="/people/{id}"><Icon name="grid" />Photos</a>
    <button class="btn" onclick={openMerge}>Same person as…</button>
    <button class="btn" onclick={hide} title="Leave this face group out of People">Hide</button>
  {/if}
</header>

<div class="content">
  <div class="pscroll">
    {#if d}
      <p class="dim lead">{#if picked.size === 0}Click faces that belong to someone else, then choose “Not {name.trim() || 'this person'}”. The most clearly recognised faces come first, so mistakes tend to collect at the end.{:else}Choose “Not {name.trim() || 'this person'}” to move the selected faces into a person of their own.{/if}{#if d.shown.length < d.faces}<span>&nbsp;Showing the first {n(d.shown.length)} of {n(d.faces)}.</span>{/if}</p>
      <div class="fgrid">
        {#each d.shown as f (f.id)}
          <button class="fb" class:on={picked.has(f.id)} aria-pressed={picked.has(f.id)} aria-label="Face {f.id}" onclick={() => toggle(f.id)}>
            <FaceCrop face={f} size={256} />
            {#if picked.has(f.id)}<span class="chk"><Icon name="check" /></span>{/if}
          </button>
        {/each}
      </div>
      {#if d.shown.length < d.faces}<div style="text-align:center;margin-top:20px"><button class="btn" onclick={more}>Show more faces</button></div>{/if}
    {/if}
  </div>
</div>

{#if mergeOpen}
  <div class="veil" style="position:fixed" role="presentation" onclick={(e) => e.target === e.currentTarget && (mergeOpen = false)}>
    <div class="dlg" role="dialog" aria-modal="true" aria-labelledby="mg-title" style="width:480px">
      <h3 id="mg-title">Same person as…</h3>
      <p class="dim t12" style="margin-top:6px">All faces here move to the person you choose. A name you gave is kept.</p>
      <label class="search" style="margin-top:14px"><!-- svelte-ignore a11y_autofocus --><input bind:value={q} placeholder="Search people" aria-label="Search people" autofocus /></label>
      <ul class="plist" aria-label="People">
        {#each shown as p (p.id)}
          <li><button onclick={() => mergeInto(p)}>
            <span class="th"><FaceCrop face={p.cover} size={256} round /></span>
            <span class="tx"><span class="nm" class:faint={!p.name}>{p.name ?? 'Unnamed'}</span><span class="dim t12">{n(p.photos)} {p.photos === 1 ? 'photo' : 'photos'}</span></span>
          </button></li>
        {:else}
          <li class="dim" style="padding:16px 4px">No one matches.</li>
        {/each}
      </ul>
      <div class="acts"><button class="btn" onclick={() => (mergeOpen = false)}>Cancel</button></div>
    </div>
  </div>
{/if}

<style>
  .pscroll { position: absolute; inset: 0; overflow-y: auto; padding: 20px 28px 48px; }
  .lead { margin: 0 0 20px; max-width: 70ch; }
  .fgrid { display: grid; grid-template-columns: repeat(auto-fill, minmax(104px, 1fr)); gap: 10px; }
  .fb { position: relative; padding: 0; border: 2px solid transparent; border-radius: calc(var(--r-tile) + 2px); background: none; cursor: pointer; }
  .fb:hover { border-color: var(--border-strong, var(--border)); }
  .fb.on { border-color: var(--accent); }
  .fb.on :global(.fc) { filter: brightness(.75); }
  .chk { position: absolute; left: 6px; top: 6px; width: 20px; height: 20px; border-radius: 50%; background: var(--accent); color: var(--accent-contrast); display: grid; place-items: center; }
  .chk :global(.i) { width: 12px; height: 12px; }
  .rn { background: none; border: 1px solid transparent; border-radius: var(--r-ctl); padding: 2px 6px; color: inherit; min-width: 160px; }
  .rn:hover, .rn:focus { border-color: var(--border); outline: none; background: var(--surface-1); }
  .plist { list-style: none; margin: 12px 0 0; padding: 0; max-height: 320px; overflow-y: auto; display: flex; flex-direction: column; gap: 2px; }
  .plist button { display: flex; align-items: center; gap: 12px; width: 100%; padding: 6px; border-radius: var(--r-ctl); text-align: left; background: none; border: 1px solid transparent; color: inherit; cursor: pointer; }
  .plist button:hover { background: var(--surface-2); }
  .th { width: 44px; flex: none; }
  .tx { display: flex; flex-direction: column; min-width: 0; flex: 1; }
  .nm { font-size: 13px; font-weight: 500; }
</style>
