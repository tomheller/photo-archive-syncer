<script lang="ts">
  import KeySetup from '#lib/components/KeySetup.svelte';
  import { chats } from '#lib/chats';
  import { isWeb, type WaKeyState } from '#lib/api';

  // The foldable key row on a phone's card.
  let { sourceId }: { sourceId: number } = $props();
  let open = $state(false);
  let place = $state<WaKeyState['place']>(null);
  $effect(() => { const id = sourceId; if (!isWeb && !open) void chats.keyGet(id).then((s) => { if (id === sourceId) place = s.place; }).catch(() => {}); });
  const summary = $derived(place === 'keychain' ? 'In this computer’s keychain' : place === 'onepassword' ? 'From 1Password' : place === 'memory' ? 'Until the app closes' : 'Not set');
</script>

<div class="wk">
  <button class="hd" aria-expanded={open} onclick={() => (open = !open)}>
    <svg class="i" viewBox="0 0 24 24" style="width:12px;height:12px;transform:rotate({open ? 90 : 0}deg)"><path d="M9 5l7 7-7 7" /></svg>
    <span>WhatsApp backup key</span>{#if !isWeb}<span class="faint">· {summary}</span>{/if}
  </button>
  {#if open}<div style="margin-top:8px"><KeySetup {sourceId} bind:place /></div>{/if}
</div>

<style>
  .wk { border-top: 1px solid var(--border); padding-top: 8px; }
  .hd { display: flex; align-items: center; gap: 6px; background: none; border: 0; padding: 2px 0; color: var(--text-dim); font: inherit; font-size: 12px; cursor: pointer; }
  .hd:hover { color: var(--text); }
</style>
