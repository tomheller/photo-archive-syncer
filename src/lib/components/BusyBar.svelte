<script lang="ts">
  // A thin moving line along the top while a page or a list is on its way. Only shows if that takes noticeable time.
  import { navigating } from '$app/state';
  import { library } from '#lib/library.svelte';
  const busy = $derived(!!navigating.to || library.loading);
</script>

{#if busy}<div class="bb" role="progressbar" aria-label="Loading"><i></i></div>{/if}

<style>
  .bb { position: absolute; inset: 0 0 auto; height: 2px; overflow: hidden; z-index: 20; pointer-events: none; animation: show .15s ease-out .2s both; }
  .bb i { position: absolute; inset: 0; width: 35%; background: var(--accent); animation: run 1.1s ease-in-out infinite; }
  @keyframes show { from { opacity: 0; } }
  @keyframes run { from { transform: translateX(-100%); } to { transform: translateX(300%); } }
  @media (prefers-reduced-motion: reduce) { .bb i { width: 100%; animation: none; } }
</style>
