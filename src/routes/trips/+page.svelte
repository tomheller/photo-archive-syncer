<script lang="ts">
  import Loading from '#lib/components/Loading.svelte';
  import { onMount } from 'svelte';
  import Icon from '#lib/components/Icon.svelte';
  import TripCover from '#lib/components/TripCover.svelte';
  import TripSettingsDialog from '#lib/components/TripSettingsDialog.svelte';
  import { trips } from '#lib/trips';
  import { jobs } from '#lib/jobs.svelte';
  import { dateRange } from '#lib/format';
  import type { TripsOverview } from '#lib/api';

  const n = (v: number) => v.toLocaleString('en');
  const plural = (c: number, one: string) => `${n(c)} ${one}${c === 1 ? '' : 's'}`;

  let o = $state<TripsOverview | null>(null);
  let onlyNew = $state(false);
  let settingsOpen = $state(false);
  const load = async () => { o = await trips.list(); if (o.unreviewed === 0) onlyNew = false; };
  onMount(() => void load());
  $effect(() => { if (jobs.revision) void load(); });

  const list = $derived((o?.trips ?? []).filter((t) => !onlyNew || (t.auto && !t.reviewed)));
  const year = (t: { startUtc: number; utcOffsetMin: number }) => new Date((t.startUtc + t.utcOffsetMin * 60) * 1000).getUTCFullYear();
  const byYear = $derived.by(() => {
    const m = new Map<number, typeof list>();
    for (const t of list) (m.get(year(t)) ?? m.set(year(t), []).get(year(t))!).push(t);
    return [...m].map(([y, ts]) => ({ y, ts, items: ts.reduce((a, t) => a + t.items, 0) }));
  });
  const autoCount = $derived((o?.trips ?? []).filter((t) => t.auto).length);

  async function dismiss() { await trips.markReviewed(); onlyNew = false; await load(); }
</script>

<header class="top">
  <div class="ttl">
    <h1 class="h20">Trips</h1>
    {#if o && o.trips.length}<span class="dim t12">{plural(o.trips.length, 'trip')} · {autoCount} found automatically</span>{/if}
  </div>
  <div class="grow"></div>
  <button class="btn" onclick={() => (settingsOpen = true)}><Icon name="sliders" />How trips are found</button>
</header>

<div class="content">
  <div class="tscroll">
    {#if o && o.unreviewed > 0}
      <div class="banner" role="status">
        <Icon name="map" size="l" />
        <span class="m">{plural(o.unreviewed, 'new trip')} detected</span><span class="dim">from places far from home</span>
        <div class="grow"></div>
        {#if onlyNew}
          <button class="btn sm" onclick={() => (onlyNew = false)}>Show all trips</button>
          <button class="btn sm pri" onclick={dismiss}>Looks good</button>
        {:else}
          <button class="btn sm ghost" onclick={dismiss}>Dismiss</button>
          <button class="btn sm pri" onclick={() => (onlyNew = true)}>Review</button>
        {/if}
      </div>
    {/if}

    {#if !o}<Loading kind="cards" />{/if}
    {#if o && o.trips.length === 0}
      <div class="page-in" style="max-width:480px;margin:12vh auto;text-align:center">
        <h2 class="h20">No trips yet</h2>
        <p class="dim" style="margin:8px 0 16px">Trips appear on their own once photos with locations are imported: runs of photos taken far from home become a trip.</p>
        <button class="btn" onclick={() => (settingsOpen = true)}>How trips are found</button>
      </div>
    {/if}

    {#each byYear as g (g.y)}
      <section>
        <div class="yr"><h2 class="h32">{g.y}</h2><div class="rule"></div><span class="dim t12">{plural(g.ts.length, 'trip')} · {plural(g.items, 'item')}</span></div>
        <div class="tgrid">
          {#each g.ts as t (t.id)}
            <a class="tcard" href="/trips/{t.id}" aria-label="{t.name}, {dateRange(t.startUtc, t.endUtc, t.utcOffsetMin)}">
              <div class="cv">
                <TripCover id={t.coverId} />
                {#if t.auto}<span class="tag" class:new={!t.reviewed} style="position:absolute;left:10px;top:10px">{t.reviewed ? 'Auto' : 'New · Auto'}</span>{/if}
                {#if t.locked}<span class="tag" style="position:absolute;right:10px;top:10px;border-style:solid">Locked</span>{/if}
              </div>
              <div class="fx col g4">
                <h3 class="nm">{t.name}</h3>
                <span class="dim">{dateRange(t.startUtc, t.endUtc, t.utcOffsetMin)}</span>
                <span class="t12 dim">{plural(t.items, 'item')} · {plural(t.dayCount, 'day')}</span>
              </div>
              {#if t.places.length}
                <div class="fx wrap g4">
                  {#each t.places as p (p)}<span class="chip"><svg class="i" viewBox="0 0 24 24" style="width:12px;height:12px"><path d="M12 21s-6-5.5-6-10a6 6 0 0 1 12 0c0 4.5-6 10-6 10z" /></svg>{p}</span>{/each}
                </div>
              {/if}
            </a>
          {/each}
        </div>
      </section>
    {/each}
  </div>
</div>

{#if settingsOpen}<TripSettingsDialog oncancel={() => (settingsOpen = false)} ondone={() => { settingsOpen = false; void load(); }} />{/if}

<style>
  .tscroll { position: absolute; inset: 0; overflow-y: auto; padding: 20px 28px 48px; }
  .yr { display: flex; align-items: center; gap: 16px; padding: 28px 0 14px; }
  .rule { flex: 1; height: 1px; background: var(--border); }
  .tgrid { display: grid; grid-template-columns: repeat(auto-fill, minmax(260px, 1fr)); gap: 28px 20px; }
  .tcard { text-decoration: none; color: inherit; border-radius: var(--r-card); outline-offset: 4px; }
  .tcard:hover .nm { color: var(--accent-text); }
  .tag.new { border-style: solid; background: var(--accent); color: var(--accent-contrast); border-color: transparent; }
</style>
