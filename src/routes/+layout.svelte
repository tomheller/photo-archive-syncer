<script lang="ts">
  import '#lib/tokens.css';
  import '#lib/pas.css';
  import Sidebar from '#lib/components/Sidebar.svelte';
  import JobTray from '#lib/components/JobTray.svelte';
  import Toasts from '#lib/components/Toasts.svelte';
  import { ui } from '#lib/ui.svelte';
  import { jobs } from '#lib/jobs.svelte';
  import { onMount } from 'svelte';
  onMount(() => void jobs.init());
  let { children } = $props();
</script>

<svelte:window onresize={() => (ui.sidebarCollapsed = innerWidth < 1200)} onload={() => (ui.sidebarCollapsed = innerWidth < 1200)} />

<div class="app" data-theme={ui.theme}>
  <Sidebar />
  <div class="main">{@render children()}</div>
  <JobTray />
  <Toasts />
</div>
