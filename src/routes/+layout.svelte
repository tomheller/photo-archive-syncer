<script lang="ts">
  import '#lib/tokens.css';
  import '#lib/pas.css';
  import '#lib/pas-additions.css';
  import '#lib/phone.css';
  import Sidebar from '#lib/components/Sidebar.svelte';
  import JobTray from '#lib/components/JobTray.svelte';
  import Toasts from '#lib/components/Toasts.svelte';
  import { ui } from '#lib/ui.svelte';
  import { jobs } from '#lib/jobs.svelte';
  import { dups } from '#lib/dups.svelte';
  import { dateReview } from '#lib/datereview.svelte';
  import { devices } from '#lib/devices.svelte';
  import { takeout } from '#lib/takeout.svelte';
  import { onMount } from 'svelte';
  onMount(() => { void jobs.init(); void dups.load(); void dateReview.load(); void devices.init(); void takeout.init(); });
  // a finished import or scan can change what is waiting for review
  $effect(() => { if (jobs.revision) { void dups.load(); void dateReview.load(); } });
  let { children } = $props();
</script>

<svelte:window onresize={() => { ui.sidebarCollapsed = innerWidth < 1200; ui.phone = innerWidth <= 760; }} onload={() => { ui.sidebarCollapsed = innerWidth < 1200; ui.phone = innerWidth <= 760; }} />

<div class="app" data-theme={ui.theme}>
  <Sidebar />
  <div class="main">{@render children()}</div>
  <JobTray />
  <Toasts />
</div>
