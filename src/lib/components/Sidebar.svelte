<script lang="ts">
  import { page } from '$app/state';
  import Icon, { type IconName } from './Icon.svelte';
  import { ui } from '#lib/ui.svelte';
  import { dups } from '#lib/dups.svelte';
  import { dateReview } from '#lib/datereview.svelte';
  import { devices } from '#lib/devices.svelte';
  import { jobs } from '#lib/jobs.svelte';
  import { features } from '#lib/features.svelte';
  import { cleanup } from '#lib/cleanup.svelte';
  import { inTauri, getSections } from '#lib/api';
  import { mockSections } from '#lib/mock/library';

  type Item = { href: string; label: string; icon: IconName; badge?: string };
  const all: Item[] = [
    { href: '/search', label: 'Search', icon: 'search' },
    { href: '/', label: 'Library', icon: 'grid' },
    { href: '/map', label: 'Map', icon: 'pin' },
    { href: '/favorites', label: 'Favorites', icon: 'heart' },
    { href: '/albums', label: 'Albums', icon: 'photo' },
    { href: '/calendar', label: 'Calendar', icon: 'calendar' },
    { href: '/trips', label: 'Trips', icon: 'map' },
    { href: '/chats', label: 'Chats', icon: 'chat' },
    { href: '/people', label: 'People', icon: 'person' },
    { href: '/duplicates', label: 'Duplicates', icon: 'copy' },
    { href: '/cleanup', label: 'Clean-up', icon: 'sweep' },
  ];
  const top = $derived(all.filter((it) => it.href !== '/calendar' || features.calendar));
  // People sits after Chats. Review dates is a transient inbox: it only shows while something needs a look.
  const dates: Item = { href: '/dates', label: 'Review dates', icon: 'calendar' };
  const badgeFor = (it: Item) => (it.href === '/duplicates' && dups.total > 0 ? dups.total.toLocaleString('en') : it.href === '/cleanup' && cleanup.total > 0 ? cleanup.total.toLocaleString('en') : it.href === '/dates' && dateReview.total > 0 ? dateReview.total.toLocaleString('en') : it.badge);
  const bottom: Item[] = [
    { href: '/trash', label: 'Trash', icon: 'trash' },
    { href: '/settings', label: 'Settings', icon: 'sliders' }
  ];
  const phones = $derived(devices.view.devices.filter((d) => d.registered || d.state !== 'disconnected'));
  const stateText = (s: string, t?: string | null) => (s === 'ready' ? (t === 'mtp' ? 'File transfer' : 'Connected') : s === 'unauthorized' ? 'Allow on phone' : s === 'disconnected' ? 'Not connected' : 'Not responding');
  const dotClass = (s: string) => (s === 'ready' ? 'ok' : s === 'disconnected' ? '' : 'warn');
  const active = (href: string) => (href === '/' ? page.url.pathname === '/' : page.url.pathname.startsWith(href));
  // Whole-library count for the footer. Not library.total: that follows whatever filter the current view applies, and is 0 off the Library page.
  let itemCount = $state(0);
  async function loadCount() {
    const secs = inTauri ? await getSections('year', {}) : mockSections('year', {});
    itemCount = secs.reduce((n, s) => n + s.photos + s.videos, 0);
  }
  $effect(() => { void jobs.revision; void loadCount(); });
  const c = $derived(ui.sidebarCollapsed);
  const lastSync = $derived(Math.max(0, ...devices.view.devices.map((d) => d.lastSyncAt ?? 0)) || null);
  function ago(t: number) {
    const m = Math.round((Date.now() / 1000 - t) / 60);
    return m < 1 ? 'just now' : m < 60 ? `${m} min ago` : m < 1440 ? `${Math.round(m / 60)} h ago` : `${Math.round(m / 1440)} d ago`;
  }
</script>

{#snippet nav(it: Item)}
  <a class="nav" class:on={active(it.href)} href={it.href} title={it.label} aria-label={it.label}>
    <Icon name={it.icon} size="l" />
    {#if !c}<span>{it.label}</span>{/if}
    {#if !c && badgeFor(it)}<span class="npill">{badgeFor(it)}</span>{/if}
  </a>
{/snippet}

<nav class="side" class:c aria-label="Library navigation">
  <div class="brand">
    <Icon name="brand" size="l" />
    {#if !c}<span>Photo Archive</span>{/if}
  </div>
  {#each top as it (it.href)}{@render nav(it)}{/each}
  {#if dateReview.total > 0 || active('/dates')}{@render nav(dates)}{/if}
  <div class="sep"></div>
  <a class="nav" class:on={active('/devices')} href="/devices" title="Devices" aria-label="Devices">
    <Icon name="phone" size="l" />
    {#if !c}<span>Devices</span>{:else if devices.ready.length}<i class="dot ok ov"></i>{/if}
  </a>
  {#if !c}
    {#each phones as p (p.serial)}
      <a class="nav sub" href="/devices" title={p.name}><i class="dot {dotClass(p.state)}"></i><span>{p.name}</span><span class="t11 dim" style="margin-left:auto">{stateText(p.state, p.transport)}</span></a>
    {/each}
  {/if}
  <div class="sep"></div>
  {#each bottom as it (it.href)}{@render nav(it)}{/each}
  {#if !c}
    <div class="foot"><div>{itemCount.toLocaleString('en')} {itemCount === 1 ? 'item' : 'items'}</div>{#if lastSync}<div>Last synced {ago(lastSync)}</div>{/if}</div>
  {/if}
</nav>
