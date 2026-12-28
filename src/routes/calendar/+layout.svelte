<script lang="ts">
  import { features } from '#lib/features.svelte';
  let { children } = $props();
</script>

<!-- The page loads its candidates as soon as it appears, so it only appears while the feature is on. -->
{#if features.calendar}
  {@render children()}
{:else if features.loaded}
  <header class="top"><div class="ttl"><h1 class="h20">Calendar</h1></div></header>
  <div class="content">
    <div class="page-in" style="max-width:480px;margin:12vh auto;text-align:center">
      <h2 class="h20">The calendar is switched off</h2>
      <p class="dim" style="margin:8px 0 16px">Switch it on in Settings to choose a photo for each month and export them for printing.</p>
      <a class="btn pri" href="/settings#features">Open Settings</a>
    </div>
  </div>
{/if}
