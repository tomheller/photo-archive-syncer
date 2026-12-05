<script lang="ts">
  import { page } from '$app/state';
  import Icon, { type IconName } from './Icon.svelte';
  import { ui } from '#lib/ui.svelte';
  import { dups } from '#lib/dups.svelte';

  type Item = { href: string; label: string; icon: IconName; badge?: string };
  const top: Item[] = [
    { href: '/', label: 'Library', icon: 'grid' },
    { href: '/favorites', label: 'Favorites', icon: 'heart' },
    { href: '/trips', label: 'Trips', icon: 'map' },
    { href: '/chats', label: 'Chats', icon: 'chat' },
    { href: '/duplicates', label: 'Duplicates', icon: 'copy' }
  ];
  const badgeFor = (it: Item) => (it.href === '/duplicates' && dups.total > 0 ? dups.total.toLocaleString('en') : it.badge);
  const bottom: Item[] = [
    { href: '/trash', label: 'Trash', icon: 'trash' },
    { href: '/settings', label: 'Settings', icon: 'sliders' }
  ];
  // Placeholder until the device layer lands (M6).
  const phones = [
    { name: "Alex's Pixel 8", state: 'Connected' },
    { name: "Alex's Galaxy", state: 'Connected' }
  ];
  const active = (href: string) => (href === '/' ? page.url.pathname === '/' : page.url.pathname.startsWith(href));
  const c = $derived(ui.sidebarCollapsed);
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
  <div class="sep"></div>
  <a class="nav" class:on={active('/devices')} href="/devices" title="Devices" aria-label="Devices">
    <Icon name="phone" size="l" />
    {#if !c}<span>Devices</span>{:else}<i class="dot ok ov"></i>{/if}
  </a>
  {#if !c}
    {#each phones as p (p.name)}
      <a class="nav sub" href="/devices" title={p.name}><i class="dot ok"></i><span>{p.name}</span><span class="t11 dim" style="margin-left:auto">{p.state}</span></a>
    {/each}
  {/if}
  <div class="sep"></div>
  {#each bottom as it (it.href)}{@render nav(it)}{/each}
  {#if !c}
    <div class="foot"><div>48,213 items · 212 GB</div><div>Last synced 2 hours ago</div></div>
  {/if}
</nav>
