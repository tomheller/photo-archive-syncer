<script lang="ts">
  // Grey shapes where content is about to appear. They wait a moment before showing, so a quick page does not flicker.
  let { kind = 'cards', label = 'Loading' }: { kind?: 'cards' | 'rows' | 'tiles'; label?: string } = $props();
  const count = $derived(kind === 'tiles' ? 60 : kind === 'cards' ? 8 : 4);
</script>

<div class="ld {kind}" role="status" aria-label={label}>
  {#each { length: count } as _, i (i)}<div class="tile sk"></div>{/each}
</div>

<style>
  .ld { display: grid; gap: 16px; padding: 16px 20px; animation: show .2s ease-out .15s both; }
  .cards { grid-template-columns: repeat(auto-fill, minmax(200px, 1fr)); }
  .cards .tile { aspect-ratio: 4 / 3; border-radius: var(--r-card); }
  .rows { gap: 12px; }
  .rows .tile { aspect-ratio: auto; height: 96px; border-radius: var(--r-card); }
  .tiles { grid-template-columns: repeat(auto-fill, minmax(110px, 1fr)); gap: 2px; }
  .tile { cursor: default; }
  @keyframes show { from { opacity: 0; } }
</style>
