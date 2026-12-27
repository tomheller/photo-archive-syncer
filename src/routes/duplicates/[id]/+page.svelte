<script lang="ts">
  import { page } from '$app/state';
  import { goto } from '$app/navigation';
  import ComparePane, { type View } from '#lib/components/ComparePane.svelte';
  import { dups } from '#lib/dups.svelte';
  import { toasts } from '#lib/toasts.svelte';
  import MediaThumb from '#lib/components/MediaThumb.svelte';
  import Icon from '#lib/components/Icon.svelte';
  import { fmtBytes } from '#lib/format';
  import type { DupGroup } from '#lib/api';

  const id = $derived(Number(page.params.id));
  let group = $state<DupGroup | null>(null);
  let keepId = $state(0);
  let view = $state<View>({ s: 1, x: 0, y: 0 });
  let busy = $state(false);
  let gone = $state(false);

  // Many copies (bursts, repeated exports): a filmstrip and two large panes instead of one column per copy.
  const MANY = 4;
  let sort = $state<'best' | 'size' | 'added'>('best');
  let cmpId = $state(0);
  const many = $derived((group?.members.length ?? 0) > MANY);
  const ordered = $derived.by(() => {
    const m = [...(group?.members ?? [])];
    if (sort === 'size') m.sort((a, b) => b.sizeBytes - a.sizeBytes);
    else if (sort === 'added') m.sort((a, b) => b.takenAtUtc - a.takenAtUtc);
    else m.sort((a, b) => +b.isPrimary - +a.isPrimary || (b.width ?? 0) * (b.height ?? 0) - (a.width ?? 0) * (a.height ?? 0) || b.sizeBytes - a.sizeBytes);
    return m;
  });
  const cmp = $derived(ordered.find((m) => m.assetId === cmpId && m.assetId !== keepId) ?? ordered.find((m) => m.assetId !== keepId));
  const keeper = $derived(group?.members.find((m) => m.assetId === keepId));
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
        action: () => void dups.undo([gid]).then(() => goto(`/duplicates/${gid}`), (e) => toasts.show(String(e instanceof Error ? e.message : e)))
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
    } catch (e) {
      toasts.show(String(e instanceof Error ? e.message : e));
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
    else if (group && many && (e.key === 'ArrowRight' || e.key === 'ArrowLeft')) {
      e.preventDefault();
      const rest = ordered.filter((m) => m.assetId !== keepId), at = rest.findIndex((m) => m.assetId === cmp?.assetId);
      cmpId = rest[Math.min(rest.length - 1, Math.max(0, at + (e.key === 'ArrowRight' ? 1 : -1)))]?.assetId ?? cmpId;
    } else if (group && many && (e.key === 'k' || e.key === 'K') && cmp) { keepId = cmp.assetId; }
    else if (group && many && (e.key === 'd' || e.key === 'D')) { const rest = ordered.filter((m) => m.assetId !== keepId); const at = rest.findIndex((m) => m.assetId === cmp?.assetId); cmpId = rest[Math.min(rest.length - 1, at + 1)]?.assetId ?? cmpId; }
    else if (group && !many && /^[1-4]$/.test(e.key) && group.members[+e.key - 1]) keepId = group.members[+e.key - 1].assetId;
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
      {#if many && keeper}
        <div class="fx ai g12">
          <span class="t12 dim">{plural(group.members.length, 'copy', 'copies')}</span>
          <div class="seg" role="group" aria-label="Sort copies">
            {#each [['best', 'Best first'], ['size', 'Size'], ['added', 'Date added']] as [k, l] (k)}
              <button class:on={sort === k} aria-pressed={sort === k} onclick={() => (sort = k as typeof sort)}>{l}</button>
            {/each}
          </div>
          <div class="grow"></div>
          <span class="t11 dim fx ai g8">Next copy <span class="kbd">→</span> Keep this one <span class="kbd">K</span> Skip <span class="kbd">S</span></span>
        </div>
        <div class="fm strip" role="listbox" aria-label="All copies">
          {#each ordered as m (m.assetId)}
            <div class="fi" class:keep={m.assetId === keepId} class:cmp={m.assetId === cmp?.assetId} class:drop={m.assetId !== keepId} role="option" tabindex="-1" aria-selected={m.assetId === cmp?.assetId}
              onclick={() => { if (m.assetId !== keepId) cmpId = m.assetId; }} onkeydown={() => {}} title="{fmtBytes(m.sizeBytes)}">
              <MediaThumb id={m.assetId} hasThumb={m.hasThumb} bg={m.bg} />
              <span class="mk">{#if m.assetId === keepId}<Icon name="check" />{:else if m.assetId === cmp?.assetId}<Icon name="search" />{:else}<Icon name="x" />{/if}</span>
            </div>
          {/each}
        </div>
        <div class="panes" style="grid-template-columns:repeat(2,minmax(0,1fr))">
          <ComparePane member={keeper} bind:view keep={true} recommended={recommended === keeper.assetId} reason={group.reason} index={0} onkeep={() => {}} />
          {#if cmp}<ComparePane member={cmp} bind:view keep={false} recommended={recommended === cmp.assetId} reason={group.reason} index={1} onkeep={() => (keepId = cmp.assetId)} />{/if}
        </div>
      {:else}
      <div class="panes" style="grid-template-columns:repeat({group.members.length},minmax(min(100%,340px),1fr))">
        {#each group.members as m, i (m.assetId)}
          <ComparePane member={m} bind:view keep={keepId === m.assetId} recommended={recommended === m.assetId} reason={group.reason} index={i} onkeep={() => (keepId = m.assetId)} />
        {/each}
      </div>
      {/if}
      <div class="bar">
        <p class="t12 dim grow" style="margin:0">Chat tags, favorites and locations from all copies are kept. {plural(trashed.length, 'other copy', 'other copies')} ({fmtBytes(trashed.reduce((n, m) => n + m.sizeBytes, 0))}) go to Trash for 30 days.</p>
        <button class="btn ghost" onclick={skip} disabled={busy}>Skip</button>
        <button class="btn" onclick={keepAll} disabled={busy}>Keep all (not duplicates)</button>
        <button class="btn pri" onclick={merge} disabled={busy}>{many ? `Keep 1, move ${trashed.length.toLocaleString('en')} to Trash · ${fmtBytes(trashed.reduce((n, m) => n + m.sizeBytes, 0))}` : 'Merge & keep selected'}</button>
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
  .strip { padding: 6px 4px; flex: none; overflow-x: auto; }
  .fm { gap: 6px; }
</style>
