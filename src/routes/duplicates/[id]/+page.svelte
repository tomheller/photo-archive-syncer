<script lang="ts">
  import { page } from '$app/state';
  import { goto } from '$app/navigation';
  import ComparePane, { type View } from '#lib/components/ComparePane.svelte';
  import { dups } from '#lib/dups.svelte';
  import { toasts } from '#lib/toasts.svelte';
  import { fmtBytes } from '#lib/format';
  import type { DupGroup } from '#lib/api';

  const id = $derived(Number(page.params.id));
  let group = $state<DupGroup | null>(null);
  let keepId = $state(0);
  let view = $state<View>({ s: 1, x: 0, y: 0 });
  let busy = $state(false);
  let gone = $state(false);

  const plural = (c: number, one: string, many = one + 's') => `${c.toLocaleString('en')} ${c === 1 ? one : many}`;

  $effect(() => {
    const gid = id;
    gone = false;
    group = null;
    view = { s: 1, x: 0, y: 0 };
    (async () => {
      if (!dups.overview) await dups.load();
      try {
        const g = await dups.group(gid);
        if (gid !== id) return;
        if (g.status !== 'open' || g.members.length < 2) { gone = true; return; }
        group = g;
        keepId = g.members.find((m) => m.isPrimary)?.assetId ?? g.members[0].assetId;
      } catch { gone = true; }
    })();
  });

  const pos = $derived(dups.queue.findIndex((g) => g.id === id));
  // Where to go once this group is resolved or skipped: the next one in the list, else the previous, else the overview.
  const nextId = $derived(dups.queue[pos + 1]?.id ?? (pos > 0 ? dups.queue[pos - 1]?.id : undefined));
  const recommended = $derived(group?.members.find((m) => m.isPrimary)?.assetId);

  const toNext = (next: number | undefined) => goto(next ? `/duplicates/${next}` : '/duplicates');

  async function merge() {
    if (!group || busy) return;
    busy = true;
    const gid = group.id, next = nextId;
    try {
      const r = await dups.merge(gid, keepId);
      toasts.show(`Merged ${plural(r.copiesTrashed + 1, 'copy', 'copies')} into 1. Chat tags, favorites and locations kept.`, {
        actionLabel: 'Undo',
        action: () => void dups.undo([gid]).then(() => goto(`/duplicates/${gid}`))
      });
      await toNext(next);
    } catch (e) {
      toasts.show(String(e instanceof Error ? e.message : e));
    } finally {
      busy = false;
    }
  }
  async function keepAll() {
    if (!group || busy) return;
    busy = true;
    const gid = group.id, next = nextId;
    try {
      await dups.dismiss(gid);
      toasts.show('Kept all copies. These won\'t be suggested again.');
      await toNext(next);
    } finally {
      busy = false;
    }
  }
  const skip = () => toNext(nextId);

  function onkey(e: KeyboardEvent) {
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    const el = e.target instanceof HTMLElement ? e.target : null;
    // Enter on a focused button or link should press it, not merge.
    if (e.key === 'Enter' && el?.closest('button, a')) return;
    if (el?.closest('textarea, input[type=text]')) return;
    if (e.key === 'Escape') void goto('/duplicates');
    else if (e.key === 's' || e.key === 'S') void skip();
    else if (group && /^[1-4]$/.test(e.key) && group.members[+e.key - 1]) keepId = group.members[+e.key - 1].assetId;
    else if (e.key === 'Enter') void merge();
  }
  const trashed = $derived(group ? group.members.filter((m) => m.assetId !== keepId) : []);
</script>

<svelte:window onkeydown={onkey} />

<header class="top">
  <a class="btn ghost icon" href="/duplicates" aria-label="Back to duplicates" title="Back (Esc)"><svg class="i" viewBox="0 0 24 24"><path d="M15 5l-7 7 7 7" /></svg></a>
  <div class="ttl"><h1 class="h20">Review</h1>{#if pos >= 0}<span class="dim t12">Group {pos + 1} of {dups.queue.length}</span>{/if}</div>
  <div class="grow"></div>
  <span class="t11 dim fx ai g8">Zoom <span class="kbd">scroll</span> Pan <span class="kbd">drag</span> Keep <span class="kbd">1</span><span class="kbd">2</span> Skip <span class="kbd">S</span></span>
</header>

<div class="content">
  {#if gone}
    <div style="text-align:center;margin:14vh auto;max-width:420px">
      <h2 class="h20">This group is already resolved</h2>
      <p class="dim" style="margin:8px 0 16px">Someone merged or moved these copies since the list was made.</p>
      <a class="btn" href="/duplicates">Back to duplicates</a>
    </div>
  {:else if group}
    <div class="wrap">
      <div class="panes" style="grid-template-columns:repeat({group.members.length},minmax(min(100%,340px),1fr))">
        {#each group.members as m, i (m.assetId)}
          <ComparePane member={m} bind:view keep={keepId === m.assetId} recommended={recommended === m.assetId} reason={group.reason} index={i} onkeep={() => (keepId = m.assetId)} />
        {/each}
      </div>
      <div class="bar">
        <p class="t12 dim grow" style="margin:0">Chat tags, favorites and locations from all copies are kept. {plural(trashed.length, 'other copy', 'other copies')} ({fmtBytes(trashed.reduce((n, m) => n + m.sizeBytes, 0))}) go to Trash for 30 days.</p>
        <button class="btn ghost" onclick={skip} disabled={busy}>Skip</button>
        <button class="btn" onclick={keepAll} disabled={busy}>Keep all (not duplicates)</button>
        <button class="btn pri" onclick={merge} disabled={busy}>Merge &amp; keep selected</button>
      </div>
    </div>
  {:else}
    <div class="page-in dim">Loading…</div>
  {/if}
</div>

<style>
  .wrap { position: absolute; inset: 0; display: flex; flex-direction: column; padding: 16px 20px 0; gap: 12px; }
  .panes { flex: 1; min-height: 0; display: grid; gap: 12px; overflow-x: auto; padding-bottom: 4px; }
  .bar { display: flex; align-items: center; gap: 8px; padding: 12px 0 16px; border-top: 1px solid var(--border); }
</style>
