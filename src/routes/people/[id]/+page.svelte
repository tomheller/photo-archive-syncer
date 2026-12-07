<script lang="ts">
  import { page } from '$app/state';
  import TimelineView from '#lib/components/TimelineView.svelte';
  const id = $derived(Number(page.params.id));
</script>

{#key id}<TimelineView mode="person" personId={id} />{/key}
