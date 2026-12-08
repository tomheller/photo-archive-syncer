<script lang="ts">
  import { page } from '$app/state';
  import TimelineView from '#lib/components/TimelineView.svelte';

  const year = $derived(Number(page.params.year));
  const now = new Date();
  const month = now.getMonth() + 1, day = now.getDate();
  const label = $derived(`${now.toLocaleString('en', { month: 'long' })} ${day}, ${year}`);
</script>

<TimelineView mode="search" searchFilter={{ year, month, day }} searchChips={[{ kind: 'year', label }]} />
