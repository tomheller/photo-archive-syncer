<script lang="ts">
  import { onMount } from 'svelte';
  import { page } from '$app/state';
  import { goto } from '$app/navigation';
  import FaceCrop from '#lib/components/FaceCrop.svelte';
  import MergeDialog from '#lib/components/MergeDialog.svelte';
  import Icon from '#lib/components/Icon.svelte';
  import { people } from '#lib/people.svelte';
  import { toasts } from '#lib/toasts.svelte';
  import { fmtDateTime } from '#lib/format';
  import { inTauri, thumbUrl, type PersonDetail, type FaceRef } from '#lib/api';

  const id = $derived(Number(page.params.id));
  const PAGE = 240;
  let d = $state<PersonDetail | null>(null);
  let faces = $state<FaceRef[]>([]);
  let start = $state(0); // index of faces[0] in the full, clearest-first order
  let picked = $state(new Set<number>());
  let anchor = $state(-1);
  let cur = $state(-1);
  let mergeOpen = $state(false);
  let peek = $state<{ f: FaceRef; x: number; y: number } | null>(null);
  const n = (v: number) => v.toLocaleString('en');
  const name = $derived(d?.name?.trim() || '');
  const who = $derived(name || 'this person');

  async function fresh(offset = 0) {
    try {
      const r = await people.get(id, offset, PAGE);
      d = r; faces = r.shown; start = offset; picked = new Set(); anchor = cur = -1;
    } catch { void goto('/people'); }
  }
  onMount(() => void fresh());

  async function more() {
    if (!d) return;
    const r = await people.get(id, start + faces.length, PAGE);
    d = r; faces = [...faces, ...r.shown];
  }
  const last = () => Math.max(0, (d?.faces ?? 0) - PAGE);
  const rest = $derived(d ? Math.max(0, d.faces - start - faces.length) : 0);
  const sureAt = $derived(d && d.faces ? d.sure / d.faces : 1);

  function pick(i: number, e: { shiftKey?: boolean }) {
    const s = new Set(picked);
    if (e.shiftKey && anchor >= 0) {
      const [a, b] = [Math.min(anchor, i), Math.max(anchor, i)];
      for (let k = a; k <= b; k++) s.add(faces[k].id);
    } else {
      const fid = faces[i].id;
      s.has(fid) ? s.delete(fid) : s.add(fid);
      anchor = i;
    }
    cur = i; picked = s;
  }

  async function notThem() {
    if (!d || !picked.size) return;
    const ids = [...picked], count = ids.length;
    try {
      const to = await people.splitOff(ids);
      toasts.show(`Moved ${n(count)} ${count === 1 ? 'face' : 'faces'} to a new person`, {
        actionLabel: 'Undo',
        action: () => void people.move(ids, id).then(() => fresh(start), (e) => toasts.show(String(e)))
      });
      await fresh(start);
      if (d && d.faces === 0) void goto(`/people/${to}/faces`);
    } catch (e) { toasts.show(String(e)); }
  }
  async function setCover() {
    if (!d || picked.size !== 1) return;
    try {
      await people.setCover(d.id, [...picked][0]);
      toasts.show('Cover changed');
      await fresh(start);
    } catch (e) { toasts.show(String(e)); }
  }
  async function hide() {
    if (!d) return;
    await people.hide(d.id, true);
    toasts.show('Hidden. They no longer appear in People.');
    void goto('/people');
  }

  function onkey(e: KeyboardEvent) {
    if (mergeOpen || (e.target as HTMLElement)?.closest('input,textarea')) return;
    if (e.key === 'Escape') { picked = new Set(); return; }
    const cols = Math.max(1, getComputedStyle(document.querySelector('.fgrid2')!).gridTemplateColumns.split(' ').length);
    const mv: Record<string, number> = { ArrowRight: 1, ArrowLeft: -1, ArrowDown: cols, ArrowUp: -cols };
    if (e.key in mv && faces.length) {
      e.preventDefault();
      cur = Math.min(faces.length - 1, Math.max(0, (cur < 0 ? 0 : cur + mv[e.key])));
      if (e.shiftKey) pick(cur, e);
      document.querySelectorAll<HTMLElement>('.fcell')[cur]?.scrollIntoView({ block: 'nearest' });
    } else if (e.key === ' ' && cur >= 0) { e.preventDefault(); pick(cur, {}); }
  }
  function enter(f: FaceRef, e: MouseEvent) {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const x = r.right + 270 > innerWidth ? r.left - 270 : r.right + 8;
    peek = { f, x, y: Math.min(innerHeight - 280, Math.max(8, r.top - 40)) };
  }
</script>

<svelte:window onkeydown={onkey} />

<header class="top">
  <a class="btn icon ghost" href="/people/{id}" aria-label="Back to photos"><Icon name="chevl" /></a>
  <div class="ttl">
    <a class="dim crumb" href="/people">People</a><span class="faint">/</span>
    <a class="dim crumb" href="/people/{id}">{name || 'Unnamed'}</a><span class="faint">/</span>
    <h1 class="h15">Review faces</h1>
    {#if d}<span class="dim t12">{n(d.faces)} faces in {n(d.photos)} {d.photos === 1 ? 'photo' : 'photos'}</span>{/if}
  </div>
  <div class="grow"></div>
  <a class="btn" href="/people/{id}"><Icon name="grid" />Photos</a>
  <button class="btn" onclick={() => (mergeOpen = true)}><Icon name="merge" />Same person as…</button>
  <button class="btn" onclick={hide} title="Leave this face group out of People"><Icon name="eyeoff" />Hide</button>
</header>

<div class="content">
  <div class="pscroll">
    {#if d}
      <div class="qrail" aria-label="Faces run from clearest to least sure">
        <span>Clearest</span>
        <div class="bar"><i style="width:100%"></i>{#if d.toCheck > 0}<span class="mk" style="left:{sureAt * 100}%" title="From here on, faces are less sure"></span>{/if}</div>
        <span>Least sure</span>
        <span class="faint">{n(faces.length)} of {n(d.faces)} shown{start > 0 ? ` · from #${n(start + 1)}` : ''}</span>
        {#if d.toCheck > 0 && start === 0}<button class="btn ghost" style="height:24px" onclick={() => fresh(last())}>Jump to least sure</button>{/if}
        {#if start > 0}<button class="btn ghost" style="height:24px" onclick={() => fresh(0)}>Back to clearest</button>{/if}
      </div>
      <div class="fgrid2">
        {#each faces as f, i (f.id)}
          <div class="fcell" class:sel={picked.has(f.id)} class:cur={cur === i} role="button" tabindex="-1" aria-pressed={picked.has(f.id)} aria-label="Face {start + i + 1}"
            onclick={(e) => pick(i, e)} onkeydown={() => {}} onmouseenter={(e) => enter(f, e)} onmouseleave={() => (peek = null)}>
            <FaceCrop face={f} size={256} shape="flat" />
            {#if picked.has(f.id)}<span class="chk"><Icon name="check" /></span>{/if}
            {#if d.cover?.id === f.id}<span class="cv"><Icon name="star" />Cover</span>{/if}
          </div>
        {/each}
      </div>
      {#if rest > 0}<div style="text-align:center;margin-top:20px"><button class="btn" onclick={more}>Show {n(Math.min(PAGE, rest))} more faces</button></div>{/if}
      <p class="faint t12" style="margin-top:16px">Mistakes tend to collect toward the end. Click a face to select it, Shift-click to select a range.</p>
    {/if}
  </div>

  {#if picked.size}
    <div class="selbar" role="toolbar" aria-label="Selected faces">
      <span class="t13">{n(picked.size)} selected</span>
      <span class="faint t12">Shift-click selects a range</span>
      <button class="btn pri" onclick={notThem}><Icon name="personx" />Not {name || 'this person'}</button>
      <button class="btn" disabled={picked.size !== 1} onclick={setCover}>Use as cover</button>
      <button class="btn ghost" onclick={() => (picked = new Set())}>Clear</button>
    </div>
  {/if}
</div>

{#if peek}
  {@const f = peek.f}
  <div class="peek" style="position:fixed;left:{peek.x}px;top:{peek.y}px;pointer-events:none">
    <div class="ph2" style="background:var(--surface-3)">
      {#if inTauri}
        <div style="position:absolute;inset:0;display:grid;place-items:center">
          <div style="position:relative;height:100%;aspect-ratio:{f.imgW}/{f.imgH};max-width:100%">
            <img src={thumbUrl(f.assetId, 1024)} alt="" style="width:100%;height:100%;display:block" />
            <i style="position:absolute;left:{f.x * 100}%;top:{f.y * 100}%;width:{f.w * 100}%;height:{f.h * 100}%;border:2px solid var(--accent);border-radius:4px"></i>
          </div>
        </div>
      {:else}<FaceCrop face={f} size={1024} shape="flat" />{/if}
    </div>
    <div class="t12 dim" style="margin-top:6px">{fmtDateTime(f.takenAtUtc, f.utcOffsetMin).date}</div>
  </div>
{/if}

{#if mergeOpen && d}
  <MergeDialog person={d} onclose={() => (mergeOpen = false)} onmerged={() => fresh(start)} />
{/if}

<style>
  .pscroll { position: absolute; inset: 0; overflow-y: auto; padding: 16px 28px 96px; }
  .fgrid2 { display: grid; grid-template-columns: repeat(auto-fill, minmax(84px, 1fr)); gap: 6px; margin-top: 12px; }
  .qrail { flex-wrap: nowrap; }
</style>
