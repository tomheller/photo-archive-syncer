<script lang="ts">
  import { onMount } from 'svelte';
  import { devices } from '#lib/devices.svelte';
  import { chats } from '#lib/chats';
  import { inTauri, pickDatabase, type ResolveSummary } from '#lib/api';

  let { oncancel, ondone }: { oncancel: () => void; ondone: () => void } = $props();
  let sourceId = $state<number | null>(null);
  let dbPath = $state<string | null>(inTauri ? null : '/mock/msgstore.db');
  let busy = $state(false);
  let err = $state('');
  let result = $state<ResolveSummary | null>(null);
  const phones = $derived((devices.view?.devices ?? []).filter((d) => d.sourceId !== null));
  const n = (v: number) => v.toLocaleString('en');
  const age = (t: number) => { const d = Math.max(0, Math.round((Date.now() / 1000 - t) / 86400)); return d === 0 ? 'today' : d === 1 ? '1 day old' : `${d} days old`; };

  onMount(() => { void devices.load(); });
  $effect(() => { if (sourceId === null && phones.length) sourceId = phones[0].sourceId; });
  async function choose() { const p = await pickDatabase(); if (p) dbPath = p; }
  async function run() {
    if (sourceId === null && inTauri) return;
    busy = true; err = '';
    try { result = await chats.resolve(sourceId ?? 0, dbPath ?? ''); } catch (e) { err = String(e instanceof Error ? e.message : e); }
    busy = false;
  }
</script>

<svelte:window onkeydown={(e) => { if (e.key === 'Escape') { e.stopPropagation(); (result ? ondone : oncancel)(); } }} />

<div class="veil" style="position:fixed" role="presentation" onclick={(e) => e.target === e.currentTarget && oncancel()}>
  <div class="dlg" role="dialog" aria-modal="true" aria-labelledby="rc-title" style="width:520px">
    <h3 id="rc-title">Match chats from a WhatsApp backup</h3>
    {#if result}
      <p style="margin-top:10px"><b>{n(result.matched + result.matchedByName)}</b> items matched to a chat{#if result.chatsCreated}, {n(result.chatsCreated)} new {result.chatsCreated === 1 ? 'chat' : 'chats'} created{/if}.</p>
      <p class="dim t12" style="margin-top:6px">{n(result.stillUnsorted)} still unsorted{#if result.ambiguous} · {n(result.ambiguous)} matched by name were ambiguous and went to the earliest message's chat{/if}.{#if result.backupModified} The backup is {age(result.backupModified)}; newer media won't match until you use a fresher one.{/if}</p>
      <div class="acts"><button class="btn pri" onclick={ondone}>Done</button></div>
    {:else}
      <p class="dim t12" style="margin-top:6px">Reads a <b>decrypted</b> <code>msgstore.db</code> to learn which chat each WhatsApp file belongs to. The database is only read and never copied. Decrypting the encrypted backup isn't built in yet — see the follow-up plan.</p>
      <label class="t12 dim" for="rc-phone" style="display:block;margin-top:14px">Phone</label>
      {#if inTauri}
        <select id="rc-phone" class="inp" bind:value={sourceId}>{#each phones as d (d.sourceId)}<option value={d.sourceId}>{d.name}</option>{:else}<option value={null}>No synced phones yet</option>{/each}</select>
      {:else}<div class="dim">Mock phone</div>{/if}
      <label class="t12 dim" for="rc-db" style="display:block;margin-top:12px">Database</label>
      <div class="fx ai g8"><span id="rc-db" class="grow" style="word-break:break-all">{dbPath ?? 'None chosen'}</span><button class="btn sm" onclick={choose}>Choose…</button></div>
      {#if err}<p style="color:var(--danger);margin-top:10px" role="alert">{err}</p>{/if}
      <div class="acts"><button class="btn" onclick={oncancel}>Cancel</button><button class="btn pri" disabled={busy || !dbPath || (inTauri && sourceId === null)} onclick={run}>{busy ? 'Matching…' : 'Match chats'}</button></div>
    {/if}
  </div>
</div>
