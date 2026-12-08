<script lang="ts">
  import { page } from '$app/state';
  import TimelineView from '#lib/components/TimelineView.svelte';
  const kind = $derived(page.params.kind ?? '');
</script>

{#key kind}<TimelineView mode="cleanup" cleanupKind={kind} />{/key}
