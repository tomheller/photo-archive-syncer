<script lang="ts">
  import { page } from '$app/state';
  import TimelineView from '#lib/components/TimelineView.svelte';

  const bbox = $derived((page.url.searchParams.get('b') ?? '').split(',').map(Number) as [number, number, number, number]);
  const name = $derived(page.url.searchParams.get('name') || 'This area');
</script>

<TimelineView mode="search" searchFilter={{ bbox }} searchChips={[{ kind: 'place', label: name }]} backHref="/map" backLabel="Map" />
