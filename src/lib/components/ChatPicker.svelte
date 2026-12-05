<script lang="ts">
  import { onMount } from 'svelte';
  import { chats } from '#lib/chats';
  import { dateRange } from '#lib/format';
  import type { ChatCard } from '#lib/api';

  type Props = { title: string; hint?: string; exclude?: number; allowNew?: boolean; onpick: (id: number) => void; oncancel: () => void };
  let { title, hint, exclude, allowNew = true, onpick, oncancel }: Props = $props();
  let all = $state<ChatCard[]>([]);
  let q = $state('');
  let input: HTMLInputElement;
  const needle = $derived(q.trim().toLowerCase());
  const shown = $derived(all.filter((c) => c.id !== exclude && c.name.toLowerCase().includes(needle)));
  const exact = $derived(all.some((c) => c.name.toLowerCase() === needle));

  onMount(() => { input.focus(); void chats.overview().then((o) => (all = o.chats)); });
  async function createAndPick() { onpick(await chats.create(q.trim())); }
</script>

<svelte:window onkeydown={(e) => { if (e.key === 'Escape') { e.stopPropagation(); oncancel(); } }} />

<div class="veil" style="position:fixed" role="presentation" onclick={(e) => e.target === e.currentTarget && oncancel()}>
  <div class="dlg" role="dialog" aria-modal="true" aria-labelledby="cp-title" style="width:440px">
    <h3 id="cp-title">{title}</h3>
    {#if hint}<p class="dim t12" style="margin-top:6px">{hint}</p>{/if}
    <label class="search" style="margin-top:14px"><input bind:this={input} bind:value={q} placeholder="Search chats" aria-label="Search chats" /></label>
    <ul class="cplist" aria-label="Chats">
      {#each shown as c (c.id)}
        <li>
          <button onclick={() => onpick(c.id)}>
            <span class="av" aria-hidden="true">{c.isGroup ? '👥' : c.name.replace(/[^\p{L}\p{N}]/gu, '').slice(0, 1).toUpperCase() || '#'}</span>
            <span class="tx"><span class="nm">{c.name}</span><span class="dim t12">{c.items.toLocaleString('en')} items{c.latestUtc ? ` · ${dateRange(c.latestUtc, c.latestUtc, 0)}` : ''}</span></span>
          </button>
        </li>
      {:else}
        <li class="dim" style="padding:16px 4px">No chats match.</li>
      {/each}
    </ul>
    <div class="acts">
      {#if allowNew && needle && !exact}<button class="btn" onclick={createAndPick}>New chat “{q.trim()}”</button>{/if}
      <button class="btn" onclick={oncancel}>Cancel</button>
    </div>
  </div>
</div>

<style>
  .cplist { list-style: none; margin: 12px 0 0; padding: 0; max-height: 300px; overflow-y: auto; display: flex; flex-direction: column; gap: 2px; }
  .cplist button { display: flex; align-items: center; gap: 12px; width: 100%; padding: 6px; border-radius: var(--r-ctl); text-align: left; background: none; border: 1px solid transparent; color: inherit; cursor: pointer; }
  .cplist button:hover { background: var(--surface-2); }
  .av { width: 34px; height: 34px; border-radius: 50%; background: var(--surface-3); display: grid; place-items: center; font-weight: 600; flex: none; }
  .tx { display: flex; flex-direction: column; min-width: 0; }
  .nm { font-size: 13px; font-weight: 500; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
</style>
