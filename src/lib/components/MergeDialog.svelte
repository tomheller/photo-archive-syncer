<script lang="ts">
  import { onMount } from 'svelte';
  import FaceCrop from '#lib/components/FaceCrop.svelte';
  import { people } from '#lib/people.svelte';
  import { toasts } from '#lib/toasts.svelte';
  import type { PersonCard, SimilarPerson } from '#lib/api';

  /** "Same person as…": the chosen person's photos join `person`, and a toast offers to take it back. */
  let { person, onclose, onmerged }: { person: PersonCard; onclose: () => void; onmerged: () => void } = $props();
  let others = $state<PersonCard[]>([]);
  let similar = $state<SimilarPerson[]>([]);
  let q = $state('');
  let chosen = $state<PersonCard | null>(null);
  const n = (v: number) => v.toLocaleString('en');
  const label = $derived(person.name ?? 'this person');

  onMount(async () => {
    await people.load();
    others = (people.overview?.people ?? []).filter((p) => p.id !== person.id);
    similar = (await people.similar(person.id).catch(() => [])).filter((s) => s.id !== person.id);
  });
  const shown = $derived(others.filter((p) => (p.name ?? 'Unnamed').toLowerCase().includes(q.trim().toLowerCase())));

  async function go() {
    if (!chosen) return;
    const c = chosen;
    try {
      const undo = await people.merge([c.id], person.id);
      toasts.show(`Merged ${n(c.photos)} ${c.photos === 1 ? 'photo' : 'photos'} into ${label}`, {
        actionLabel: 'Undo',
        action: () => void people.unmerge(undo).then(onmerged, (e) => toasts.show(String(e)))
      });
      onmerged();
      onclose();
    } catch (e) { toasts.show(String(e)); }
  }
</script>

<svelte:window onkeydown={(e) => e.key === 'Escape' && onclose()} />

<div class="veil" style="position:fixed" role="presentation" onclick={(e) => e.target === e.currentTarget && onclose()}>
  <div class="dlg" role="dialog" aria-modal="true" aria-labelledby="mg-title" style="width:500px">
    <h3 id="mg-title">Same person as…</h3>
    <p class="dim t12" style="margin-top:6px">Choose who else is {label}. Their photos join {label}, and you can undo it right after.</p>
    <label class="search" style="margin-top:14px"><!-- svelte-ignore a11y_autofocus --><input bind:value={q} placeholder="Search people" aria-label="Search people" autofocus /></label>
    <div class="lst">
      {#if !q.trim() && similar.length}
        <div class="t11 faint sec">Looks similar</div>
        {#each similar as s (s.id)}
          <button class="row" class:on={chosen?.id === s.id} onclick={() => (chosen = s)}>
            <FaceCrop face={s.cover} size={256} px={40} />
            <span class="tx"><span class="nm" class:faint={!s.name}>{s.name ?? 'Unnamed'}</span><span class="dim t12">{n(s.photos)} {s.photos === 1 ? 'photo' : 'photos'}</span></span>
            <span class="chip" style="height:20px;font-size:11px">{s.sim >= 0.45 ? 'Very likely the same' : 'Possibly'}</span>
          </button>
        {/each}
        <div class="t11 faint sec">All people</div>
      {/if}
      {#each shown as p (p.id)}
        <button class="row" class:on={chosen?.id === p.id} onclick={() => (chosen = p)}>
          <FaceCrop face={p.cover} size={256} px={40} />
          <span class="tx"><span class="nm" class:faint={!p.name}>{p.name ?? 'Unnamed'}</span><span class="dim t12">{n(p.photos)} {p.photos === 1 ? 'photo' : 'photos'}</span></span>
        </button>
      {:else}
        <p class="dim" style="padding:16px 4px">No one matches.</p>
      {/each}
    </div>
    <div class="acts">
      <span class="dim t12 grow">{chosen ? `${n(chosen.photos)} ${chosen.photos === 1 ? 'photo' : 'photos'} from ${chosen.name ?? 'an unnamed person'} will join ${label}` : ''}</span>
      <button class="btn" onclick={onclose}>Cancel</button>
      <button class="btn pri" disabled={!chosen} onclick={go}>{chosen ? `Merge ${n(chosen.photos)} ${chosen.photos === 1 ? 'photo' : 'photos'}` : 'Merge'}</button>
    </div>
  </div>
</div>

<style>
  .lst { margin-top: 12px; max-height: 340px; overflow-y: auto; display: flex; flex-direction: column; gap: 2px; }
  .sec { padding: 8px 6px 2px; text-transform: uppercase; letter-spacing: .06em; }
  .row { display: flex; align-items: center; gap: 12px; width: 100%; padding: 6px; border-radius: var(--r-ctl); text-align: left; background: none; border: 1px solid transparent; color: inherit; cursor: pointer; }
  .row:hover { background: var(--surface-2); }
  .row.on { border-color: var(--accent); background: var(--accent-soft); }
  .tx { display: flex; flex-direction: column; min-width: 0; flex: 1; }
  .nm { font-size: 13px; font-weight: 500; }
  .acts { align-items: center; }
</style>
