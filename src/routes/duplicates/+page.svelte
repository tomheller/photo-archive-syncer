<script lang="ts">
  import { onMount } from 'svelte';
  import MediaThumb from '#lib/components/MediaThumb.svelte';
  import { dups } from '#lib/dups.svelte';
  import { jobs } from '#lib/jobs.svelte';
  import { toasts } from '#lib/toasts.svelte';
  import { fmtBytes } from '#lib/format';
  import { inTauri, type Tier, type Sensitivity } from '#lib/api';

  const n = (v: number) => v.toLocaleString('en');
  const plural = (c: number, one: string, many = one + 's') => `${n(c)} ${c === 1 ? one : many}`;
  const tiers: { id: Tier | undefined; label: string; hint: string }[] = [
    { id: undefined, label: 'All', hint: 'Every group waiting for review' },
    { id: 'exact', label: 'Exact match', hint: 'Same picture, same size, saved as a different file' },
    { id: 'very', label: 'Very similar', hint: 'Resized or recompressed copies' },
    { id: 'similar', label: 'Similar', hint: 'Looks alike, but check before merging' }
  ];
  const levels: { id: Sensitivity; label: string; text: string }[] = [
    { id: 'strict', label: 'Strict', text: 'Only near-identical pictures. Fewest false matches.' },
    { id: 'normal', label: 'Normal', text: 'Resized, recompressed and re-saved copies.' },
    { id: 'loose', label: 'Loose', text: 'Also similar shots and light edits. Review carefully.' }
  ];

  // The app loads the list at the start for the sidebar, so there is usually something to show at once.
  let loaded = $state(dups.overview !== null);
  onMount(() => void Promise.all([dups.load(), dups.loadSensitivity()]).then(() => (loaded = true)));
  let asked = `${dups.tier}|${dups.sort}`;
  $effect(() => {
    const want = `${dups.tier}|${dups.sort}`;
    if (want === asked) return;
    asked = want;
    shown = STEP;
    void dups.load();
  });

  // A big library has thousands of groups. Drawing them all froze the window for seconds, so more are added on the way down.
  const STEP = 60;
  let shown = $state(STEP);
  function more(el: HTMLElement) {
    const io = new IntersectionObserver((es) => { if (es.some((e) => e.isIntersecting)) shown += STEP; }, { rootMargin: '1200px' });
    io.observe(el);
    return { destroy: () => io.disconnect() };
  }
  $effect(() => { if (jobs.revision && loaded) void dups.load(); });

  const o = $derived(dups.overview);
  const scanning = $derived(jobs.current?.state === 'running');
  const count = (t: Tier | undefined) => (!o ? 0 : t ? o.counts[t] : dups.total);

  function ago(ts: number | null) {
    if (!ts) return 'never';
    const m = Math.round((Date.now() / 1000 - ts) / 60);
    if (m < 1) return 'just now';
    if (m < 60) return `${plural(m, 'minute')} ago`;
    if (m < 60 * 24) return `${plural(Math.round(m / 60), 'hour')} ago`;
    return `${plural(Math.round(m / 1440), 'day')} ago`;
  }

  async function mergeAll() {
    const failed = (e: unknown) => toasts.show(String(e instanceof Error ? e.message : e));
    let ids: number[];
    try { ids = await dups.mergeAllExact(); } catch (e) { failed(e); return; }
    if (!ids.length) return;
    toasts.show(`Merged ${plural(ids.length, 'exact match', 'exact matches')}. Chat tags, favorites and locations kept.`, {
      actionLabel: 'Undo',
      action: () => void dups.undo(ids).then(() => toasts.show(`Restored ${plural(ids.length, 'group')}`), failed)
    });
  }
</script>

<header class="top">
  <div class="ttl"><h1 class="h20">Duplicates</h1>{#if o}<span class="dim t12">{plural(dups.total, 'group')} · {fmtBytes(o.reclaimableBytes)} reclaimable</span>{/if}</div>
  <div class="grow"></div>
  <div class="seg" role="group" aria-label="Sort groups">
    <button class:on={dups.sort === 'size'} aria-pressed={dups.sort === 'size'} onclick={() => (dups.sort = 'size')}>Size</button>
    <button class:on={dups.sort === 'date'} aria-pressed={dups.sort === 'date'} onclick={() => (dups.sort = 'date')}>Date</button>
  </div>
  <button class="btn" onclick={() => dups.scan()} disabled={scanning}>Scan again</button>
</header>

<div class="content">
  <div class="scroller">
    <div class="page-in" style="max-width:980px;margin:0 auto">
      <div class="fx jb ai wrap g12" style="margin-bottom:12px">
        <div class="fx wrap g8" role="group" aria-label="Match confidence">
          {#each tiers as t (t.label)}
            <button class="chip" class:on={dups.tier === t.id} aria-pressed={dups.tier === t.id} title={t.hint} onclick={() => (dups.tier = t.id)}>{t.label} · {n(count(t.id))}</button>
          {/each}
        </div>
        {#if inTauri}
          <div class="fx ai g8">
            <span class="t12 dim">Sensitivity</span>
            <div class="seg sm" role="group" aria-label="Sensitivity">
              {#each levels as l (l.id)}<button class:on={dups.sensitivity === l.id} aria-pressed={dups.sensitivity === l.id} onclick={() => dups.setSensitivity(l.id)} disabled={scanning}>{l.label}</button>{/each}
            </div>
          </div>
        {/if}
      </div>
      {#if inTauri}<p class="t12 dim" style="margin:0 0 16px">{levels.find((l) => l.id === dups.sensitivity)?.text}</p>{/if}

      {#if dups.tier === 'exact' && o && o.counts.exact > 0}
        <div class="banner" style="margin-bottom:16px">
          <div class="grow"><span class="b">{plural(o.counts.exact, 'group')} {o.counts.exact === 1 ? 'is' : 'are'} the same picture saved twice.</span> <span class="dim">The best copy is kept; the rest go to Trash for 30 days.</span></div>
          <button class="btn pri" onclick={mergeAll}>Merge all {n(o.counts.exact)} exact {o.counts.exact === 1 ? 'match' : 'matches'}</button>
        </div>
      {/if}

      {#if !loaded}
        <div class="col g8">{#each [0, 1, 2] as i (i)}<div class="dstrip" style="height:108px"><div class="dthumbs"><div class="tile sk" style="width:84px"></div><div class="tile sk" style="width:84px"></div></div></div>{/each}</div>
      {:else if o && o.groups.length === 0}
        <div style="text-align:center;margin:10vh auto;max-width:420px">
          <h2 class="h20">{dups.tier ? 'Nothing in this group' : 'No duplicates found'}</h2>
          <p class="dim" style="margin:8px 0 16px">Last scan {ago(o.lastScan)}.{#if dups.tier} Try another confidence level.{/if}</p>
          <button class="btn" onclick={() => dups.scan()} disabled={scanning}>Scan again</button>
        </div>
      {:else if o}
        <ul class="col g8" style="list-style:none;padding:0;margin:0">
          {#each o.groups.slice(0, shown) as g (g.id)}
            <li><a class="dstrip" href="/duplicates/{g.id}" aria-label="{g.members.length} copies, {fmtBytes(g.reclaimableBytes)} reclaimable">
              <div class="dthumbs">
                {#each g.members.slice(0, 5) as m (m.assetId)}
                  <div class="tile" style="position:relative"><MediaThumb id={m.assetId} hasThumb={m.hasThumb} bg={m.bg} />{#if m.isPrimary}<span class="chip ok" style="position:absolute;left:4px;bottom:4px;height:18px;font-size:10px;padding:0 6px">Keep</span>{/if}</div>
                {/each}
              </div>
              <div class="grow col g4">
                <div class="fx ai g8"><span class="chip" class:ok={g.tier === 'exact'} class:warn={g.tier === 'similar'}>{tiers.find((t) => t.id === g.tier)?.label}</span><span class="b">{plural(g.members.length, 'copy', 'copies')}</span></div>
                <div class="t12 dim">{fmtBytes(g.reclaimableBytes)} reclaimable · {g.reason}</div>
              </div>
              <svg class="i l dim" viewBox="0 0 24 24"><path d="M9 5l7 7-7 7" /></svg>
            </a></li>
          {/each}
        </ul>
        {#if o.groups.length > shown}{#key shown}<div use:more style="height:1px"></div>{/key}{/if}
      {/if}
    </div>
  </div>
</div>

<style>
  .scroller { position: absolute; inset: 0; overflow-y: auto; }
  a.dstrip { color: inherit; text-decoration: none; }
  a.dstrip:hover { background: var(--surface-2); }
  /* text first, thumbnails packed against the arrow: the text column lines up from row to row whatever the copy count */
  a.dstrip .dthumbs { order: 2; flex: none; justify-content: flex-end; }
  a.dstrip > svg { order: 3; }
</style>
