<script lang="ts">
  import { page } from '$app/state';
  import { goto } from '$app/navigation';
  import { onDestroy } from 'svelte';
  import TimelineView from '#lib/components/TimelineView.svelte';
  import PinPrompt from '#lib/components/PinPrompt.svelte';
  import { chats } from '#lib/chats';
  const raw = $derived(page.params.id ?? '');
  const id = $derived(raw === 'unsorted' ? undefined : Number(raw));
  // A PIN-protected chat opens only after the PIN; leaving the chat locks it again.
  let open = $state(false);
  let asking = $state(false);
  async function check(chatId: number | undefined) {
    open = false; asking = false;
    if (chatId === undefined) { open = true; return; }
    try {
      const [c, s] = await Promise.all([chats.get(chatId), chats.pinStatus()]);
      if (!c.protected || s.unlocked) open = true; else asking = true;
    } catch { open = true; /* the view reports a missing chat itself */ }
  }
  $effect(() => { void check(id); });
  onDestroy(() => { void chats.pinLock(); });
</script>

{#if open}{#key raw}<TimelineView mode="chat" chatId={id} />{/key}{/if}
{#if asking}
  <PinPrompt title="This chat is protected" hint="Enter the PIN to see its photos and videos." submit={async (p) => { await chats.pinUnlock(p); open = true; asking = false; }} oncancel={() => void goto('/chats')} />
{/if}
