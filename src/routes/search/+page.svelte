<script lang="ts">
  import { page } from '$app/state';
  import TimelineView from '#lib/components/TimelineView.svelte';
  import { inTauri, searchInterpret, type Interpretation } from '#lib/api';

  let q = $state(page.url.searchParams.get('q') ?? '');
  let result = $state<Interpretation>({ filter: {}, chips: [] });
  let timer: ReturnType<typeof setTimeout> | undefined;
  let seq = 0;

  // Without a backend (plain browser) there is nothing to match against: show the words as the chips.
  const mock = (s: string): Interpretation => ({ filter: {}, chips: s.split(/\s+/).filter(Boolean).map((label) => ({ kind: 'text' as const, label })) });

  async function run(s: string) {
    const mine = ++seq;
    const r = s.trim() ? (inTauri ? await searchInterpret(s) : mock(s)) : { filter: {}, chips: [] };
    if (mine === seq) result = r;
  }
  function onsearch(s: string) {
    q = s;
    clearTimeout(timer);
    timer = setTimeout(() => { void run(s); history.replaceState(history.state, '', s.trim() ? `?q=${encodeURIComponent(s)}` : location.pathname); }, 180);
  }
  $effect(() => { void run(q); });
</script>

<TimelineView mode="search" searchQuery={q} searchFilter={result.filter} searchChips={result.chips} {onsearch} />
