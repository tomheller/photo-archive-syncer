<script lang="ts">
  // Shipped with the app, so nothing is fetched from a font service.
  import '@fontsource-variable/inter/wght.css';
  import '@fontsource-variable/newsreader/opsz.css';
  import '#lib/tokens.css';
  import '#lib/pas.css';
  import '#lib/pas-additions.css';
  import '#lib/phone.css';
  import Sidebar from '#lib/components/Sidebar.svelte';
  import JobTray from '#lib/components/JobTray.svelte';
  import Toasts from '#lib/components/Toasts.svelte';
  import BusyBar from '#lib/components/BusyBar.svelte';
  import UpdateBanner from '#lib/components/UpdateBanner.svelte';
  import { updates } from '#lib/updates.svelte';
  import { ui } from '#lib/ui.svelte';
  import { jobs } from '#lib/jobs.svelte';
  import { features } from '#lib/features.svelte';
  import { cleanup } from '#lib/cleanup.svelte';
  import { dups } from '#lib/dups.svelte';
  import { dateReview } from '#lib/datereview.svelte';
  import { devices } from '#lib/devices.svelte';
  import { takeout } from '#lib/takeout.svelte';
  import { inTauri, isWeb, onboardingGet } from '#lib/api';
  import { onMount } from 'svelte';
  import { goto, preloadCode } from '$app/navigation';
  // A new, empty library starts with the setup guide, once.
  async function maybeWelcome() { if (inTauri && !isWeb && location.pathname === '/') { try { if ((await onboardingGet()).suggest && location.pathname === '/') await goto('/welcome'); } catch { /* it is in Settings too */ } } }
  // Fetch the code of the other pages once the first one is up, so the first visit to each opens at once.
  const PAGES = ['/search', '/map', '/favorites', '/albums', '/trips', '/chats', '/people', '/duplicates', '/cleanup', '/trash', '/settings', '/devices'] as const;
  onMount(() => { const t = setTimeout(async () => { for (const p of PAGES) await preloadCode(p).catch(() => {}); }, 1500); return () => clearTimeout(t); });
  onMount(() => { updates.start(); void maybeWelcome(); void features.load(); void jobs.init(); void dups.load(); void dateReview.load(); void devices.init(); void cleanup.load(); void takeout.init(); });
  // a finished import or scan can change what is waiting for review
  $effect(() => { if (jobs.revision) { void cleanup.load(); void dups.load(); void dateReview.load(); } });
  $effect(() => { if (jobs.restored) void features.load(); }); // a restore brings back that library's choice
  let { children } = $props();
</script>

<svelte:window onkeydown={(e) => { if ((e.key === '/' || ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k')) && !(e.target as HTMLElement)?.closest('input,textarea,[contenteditable]')) { e.preventDefault(); void goto('/search'); } }} onresize={() => { ui.sidebarCollapsed = innerWidth < 1200; ui.phone = innerWidth <= 760; }} onload={() => { ui.sidebarCollapsed = innerWidth < 1200; ui.phone = innerWidth <= 760; }} />

<div class="app" data-theme={ui.theme}>
  <Sidebar />
  <div class="main"><BusyBar /><UpdateBanner />{@render children()}</div>
  <JobTray />
  <Toasts />
</div>
