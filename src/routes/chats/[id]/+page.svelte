<script lang="ts">
  import { page } from '$app/state';
  import TimelineView from '#lib/components/TimelineView.svelte';
  const raw = $derived(page.params.id ?? '');
</script>

{#key raw}<TimelineView mode="chat" chatId={raw === 'unsorted' ? undefined : Number(raw)} />{/key}
