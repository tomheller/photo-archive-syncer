<script lang="ts">
  import Loading from '#lib/components/Loading.svelte';
  import { onMount } from 'svelte';
  import Icon from '#lib/components/Icon.svelte';
  import TripCover from '#lib/components/TripCover.svelte';
  import ResolveChatsDialog from '#lib/components/ResolveChatsDialog.svelte';
  import { chats } from '#lib/chats';
  import { jobs } from '#lib/jobs.svelte';
  import { dateRange } from '#lib/format';
  import type { ChatsOverview } from '#lib/api';

  const n = (v: number) => v.toLocaleString('en');
  const plural = (c: number, one: string) => `${n(c)} ${one}${c === 1 ? '' : 's'}`;
  let o = $state<ChatsOverview | null>(null);
  let resolveOpen = $state(false);
  let q = $state('');
  const load = async () => { o = await chats.overview(); };
  onMount(() => void load());
  $effect(() => { if (jobs.revision) void load(); });
  // Chats without any item are not worth a card (they stay available when assigning items to a chat).
  const withItems = $derived((o?.chats ?? []).filter((c) => c.items > 0));
  let showHidden = $state(false);
  const hiddenCount = $derived(withItems.filter((c) => c.hidden).length);
  const list0 = $derived(withItems.filter((c) => showHidden || !c.hidden));
  const shown = $derived(list0.length);
  const list = $derived(withItems.filter((c) => (showHidden || !c.hidden) && c.name.toLowerCase().includes(q.trim().toLowerCase())));
</script>

<header class="top">
  <div class="ttl">
    <h1 class="h20">Chats</h1>
    {#if o}<span class="dim t12">{plural(shown, 'chat')} · {plural(o.whatsappItems, 'WhatsApp item')}</span>{/if}
  </div>
  <div class="grow"></div>
  {#if hiddenCount}<button class="btn" class:on={showHidden} aria-pressed={showHidden} onclick={() => (showHidden = !showHidden)}><Icon name="eyeoff" />{showHidden ? 'Showing' : 'Show'} hidden chats ({hiddenCount})</button>{/if}
  <label class="search" style="width:200px"><input bind:value={q} placeholder="Search chats" aria-label="Search chats" /></label>
  <button class="btn" onclick={() => (resolveOpen = true)}><Icon name="chat" />Match from backup…</button>
</header>

<div class="content">
  <div class="cscroll">
    {#if !o}<Loading kind="rows" />{/if}
    {#if o && o.unsorted.items > 0}
      <a class="banner uns" href="/chats/unsorted" aria-label="Unsorted, {plural(o.unsorted.items, 'item')}">
        <div class="mini">{#each o.unsorted.covers.slice(0, 4) as c (c)}<span><TripCover id={c} size={256} /></span>{/each}</div>
        <span class="m">{plural(o.unsorted.items, 'item')} not in a chat yet</span>
        <span class="dim">WhatsApp files whose chat isn't known. Match them from a backup, or file them by hand.</span>
        <div class="grow"></div>
        <span class="btn sm pri">Review</span>
      </a>
    {/if}

    {#if o && withItems.length === 0 && o.unsorted.items === 0}
      <div class="page-in" style="max-width:480px;margin:12vh auto;text-align:center">
        <h2 class="h20">No WhatsApp media yet</h2>
        <p class="dim" style="margin:8px 0 16px">Photos and videos from WhatsApp folders are recognised when you sync a phone or import a folder. They are grouped by chat here.</p>
      </div>
    {/if}

    <div class="cgrid">
      {#each list as c (c.id)}
        <a class="ccard" class:hid={c.hidden} href="/chats/{c.id}" aria-label="{c.name}, {plural(c.items, 'item')}">
          <div class="cv"><TripCover id={c.coverId} size={256} />{#if c.hidden}<span class="lk" title="Hidden from the library, search and map"><Icon name="eyeoff" size="l" /></span>{/if}</div>
          <div class="fx col g4">
            <h3 class="nm">{c.name}{#if c.hidden} <span class="chip" style="height:18px;padding:0 6px;font-size:11px">Hidden</span>{/if}{#if c.isGroup} <span class="chip" style="height:18px;padding:0 6px;font-size:11px">Group</span>{/if}</h3>
            <span class="t12 dim">{plural(c.items, 'item')}{c.latestUtc ? ` · latest ${dateRange(c.latestUtc, c.latestUtc, 0)}` : ''}</span>
            {#if c.phones.length}<span class="t12 faint">{c.phones.join(' · ')}</span>{/if}
          </div>
        </a>
      {/each}
    </div>
  </div>
</div>

{#if resolveOpen}<ResolveChatsDialog oncancel={() => (resolveOpen = false)} ondone={() => { resolveOpen = false; void load(); }} />{/if}

<style>
  .cscroll { position: absolute; inset: 0; overflow-y: auto; padding: 20px 28px 48px; }
  .uns { text-decoration: none; color: inherit; margin-bottom: 24px; }
  .mini { display: flex; gap: 2px; }
  .mini span { position: relative; width: 36px; height: 36px; border-radius: 4px; overflow: hidden; }
  .cgrid { display: grid; grid-template-columns: repeat(auto-fill, minmax(220px, 1fr)); gap: 24px 18px; }
  .ccard { text-decoration: none; color: inherit; border-radius: var(--r-card); outline-offset: 4px; display: flex; flex-direction: column; gap: 10px; }
  .ccard:hover .nm { color: var(--accent-text); }
  .hid .cv { opacity: .55; }
  .lk { position: absolute; right: 8px; top: 8px; display: inline-flex; padding: 6px; border-radius: 999px; background: #000a; color: #fff; }
  .cv { position: relative; aspect-ratio: 4 / 3; border-radius: var(--r-card); overflow: hidden; background: var(--surface-2); }
</style>
