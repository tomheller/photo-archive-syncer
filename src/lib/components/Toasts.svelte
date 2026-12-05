<script lang="ts">
  import { toasts } from '#lib/toasts.svelte';
</script>

<div class="toasts" role="status" aria-live="polite">
  {#each toasts.list as t (t.id)}
    <div class="toast">
      <span>{t.message}</span>
      {#if t.actionLabel}<button class="undo" onclick={() => toasts.act(t)}>{t.actionLabel}</button>{/if}
      <button class="btn ghost icon sm" onclick={() => toasts.dismiss(t.id)} aria-label="Dismiss"><svg class="i" viewBox="0 0 24 24"><path d="M6 6l12 12M18 6L6 18" /></svg></button>
    </div>
  {/each}
</div>

<style>
  .toasts { position: fixed; left: 50%; bottom: 24px; transform: translateX(-50%); z-index: 80; display: flex; flex-direction: column; gap: 8px; align-items: center; pointer-events: none; }
  .toasts :global(.toast) { pointer-events: auto; }
</style>
