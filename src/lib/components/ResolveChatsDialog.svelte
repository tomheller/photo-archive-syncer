<script lang="ts">
  import { onMount } from 'svelte';
  import { devices } from '#lib/devices.svelte';
  import { chats } from '#lib/chats';
  import { inTauri, pickDatabase, pickContacts, waBackupPath, deviceFetchWaDb, type KeyCheck, type ResolveSummary } from '#lib/api';

  let { oncancel, ondone }: { oncancel: () => void; ondone: () => void } = $props();
  // null = not tied to a phone (a backup file copied over by hand).
  let sourceId = $state<number | null>(null);
  let backup = $state<string | null>(inTauri ? null : '/mock/msgstore.db.crypt15');
  let contacts = $state<string | null>(null);
  let reference = $state('');
  let savedRef = '';
  let remember = $state(false);
  let savedRemember = false;
  let stored = $state(false);
  let test = $state<KeyCheck | null>(null);
  let testing = $state(false);
  let busy = $state(false);
  let err = $state('');
  let result = $state<ResolveSummary | null>(null);
  const phones = $derived((devices.view?.devices ?? []).filter((d) => d.sourceId !== null));
  const plainDb = $derived(!!backup && /\.db$/i.test(backup));
  const n = (v: number) => v.toLocaleString('en');
  const age = (t: number) => { const d = Math.max(0, Math.round((Date.now() / 1000 - t) / 86400)); return d === 0 ? 'from today' : d === 1 ? '1 day old' : `${n(d)} days old`; };
  const base = (p: string) => p.split('/').pop() ?? p;

  onMount(() => { void devices.load().then(() => { if (sourceId === null && phones.length) sourceId = phones[0].sourceId; }); });
  // A phone that has been synced already has its WhatsApp database here: nothing to pick.
  let pulledFrom = $state<number | null>(null);
  $effect(() => {
    const id = sourceId;
    if (!inTauri || id === null) return;
    void waBackupPath(id).then((r) => { if (id !== sourceId || (backup !== null && pulledFrom === null)) return; if (r) { backup = r.localPath; pulledFrom = id; } else if (pulledFrom !== null) { backup = null; pulledFrom = null; } });
  });
  // Each phone remembers its own reference.
  $effect(() => { const id = sourceId; void chats.keyGet(id).then((k) => { if (id === sourceId) { reference = savedRef = k.reference ?? ''; remember = savedRemember = k.remember; stored = k.stored; test = null; } }); });

  const chosen = $derived(phones.find((d) => d.sourceId === sourceId));
  const plugged = $derived(chosen?.state === 'ready');
  let fetching = $state(false);
  async function fetchFromPhone() {
    if (sourceId === null) return;
    fetching = true; err = '';
    try {
      const r = await deviceFetchWaDb(sourceId);
      if (r) { backup = r.localPath; pulledFrom = sourceId; }
      else err = 'No WhatsApp backup was found on the phone. In WhatsApp: Settings → Chats → Chat backup → Back up.';
    } catch (e) { err = String(e instanceof Error ? e.message : e); }
    fetching = false;
  }
  // Opening the dialog (or picking another phone) with the phone plugged in fetches the newest backup by itself. When the copy
  // from an earlier sync is already current, nothing is transferred. A file the user chose by hand is left alone.
  const tried = new Set<number>();
  $effect(() => {
    const id = sourceId;
    if (!inTauri || id === null || !plugged || fetching || tried.has(id)) return;
    if (backup !== null && pulledFrom === null) return;
    tried.add(id);
    void fetchFromPhone();
  });
  const why = $derived(!backup ? 'Choose a backup file, or copy it from the phone.' : !plainDb && !reference.trim() ? 'Enter where the key is in 1Password.' : '');
  async function chooseBackup() { const p = await pickDatabase(); if (p) { backup = p; pulledFrom = null; } }
  async function chooseContacts() { const p = await pickContacts(); if (p) contacts = p; }
  async function runTest() {
    testing = true; test = null;
    try { await save(); test = await chats.keyTest(sourceId, reference); stored = (await chats.keyGet(sourceId)).stored; } catch (e) { test = { ok: false, problem: 'other', message: String(e instanceof Error ? e.message : e) }; }
    testing = false;
  }
  async function save() {
    if (reference.trim() === savedRef && remember === savedRemember) return;
    const dropsKey = !remember || reference.trim() !== savedRef; // the server forgets a stored key in these cases
    await chats.keySet(sourceId, reference, remember);
    savedRef = reference.trim(); savedRemember = remember;
    if (dropsKey) stored = false;
  }
  async function forget() { await chats.keyForget(sourceId); stored = false; }
  async function run() {
    busy = true; err = '';
    try { await save(); result = await chats.resolve(sourceId, backup ?? '', contacts); stored = (await chats.keyGet(sourceId)).stored; } catch (e) { err = String(e instanceof Error ? e.message : e); }
    busy = false;
  }
</script>

<svelte:window onkeydown={(e) => { if (e.key === 'Escape' && !busy) { e.stopPropagation(); (result ? ondone : oncancel)(); } }} />

<div class="veil" style="position:fixed" role="presentation" onclick={(e) => e.target === e.currentTarget && !busy && oncancel()}>
  <div class="dlg" role="dialog" aria-modal="true" aria-labelledby="rc-title" style="width:540px">
    <h3 id="rc-title">Match chats from a WhatsApp backup</h3>
    {#if result}
      <p style="margin-top:10px"><b>{n(result.matched + result.matchedByName)}</b> items matched to a chat{#if result.chatsCreated}, {n(result.chatsCreated)} new {result.chatsCreated === 1 ? 'chat' : 'chats'} created{/if}.</p>
      <p class="dim t12" style="margin-top:6px">{n(result.stillUnsorted)} still unsorted{#if result.ambiguous} · {n(result.ambiguous)} were in more than one chat and went to the earliest message's chat{/if}.{#if result.backupModified} The backup is {age(result.backupModified)}; newer media won't match until you use a fresher one.{/if}</p>
      <div class="acts"><button class="btn pri" onclick={ondone}>Done</button></div>
    {:else}
      <p class="dim t12" style="margin-top:6px">Reads WhatsApp's backup to learn which chat each file belongs to. The backup is decrypted in a private temporary folder that is deleted straight after. The key is fetched from 1Password and never saved.</p>

      {#if inTauri}
        <label class="t12 dim lbl" for="rc-phone">Phone</label>
        <select id="rc-phone" class="inp" bind:value={sourceId}>
          {#each phones as d (d.sourceId)}<option value={d.sourceId}>{d.name}</option>{/each}
          <option value={null}>Not a synced phone</option>
        </select>
      {/if}

      <label class="t12 dim lbl" for="rc-db">Backup file</label>
      <div class="fx ai g8"><span id="rc-db" class="grow path">{fetching ? 'Copying from the phone…' : backup ? base(backup) : 'None chosen'}{#if pulledFrom !== null} <span class="faint">· copied from the phone</span>{/if}</span><button class="btn sm" onclick={chooseBackup}>Choose…</button></div>
      <div class="faint t12">msgstore.db.crypt15, or an already decrypted .db</div>
      {#if !backup && sourceId !== null}
        <div class="fx ai g8" style="margin-top:6px">
          <button class="btn sm" disabled={!plugged || fetching} onclick={fetchFromPhone}>{fetching ? 'Copying…' : 'Copy from the phone'}</button>
          <span class="faint t12">{plugged ? 'Takes the newest WhatsApp backup from the phone.' : 'Plug the phone in to copy it, or choose a file.'}</span>
        </div>
      {/if}

      {#if !plainDb}
        <label class="t12 dim lbl" for="rc-ref">Backup key in 1Password</label>
        <div class="fx ai g8">
          <input id="rc-ref" class="inp" bind:value={reference} placeholder="op://Personal/WhatsApp key/notesPlain" spellcheck="false" autocomplete="off" oninput={() => (test = null)} />
          <button class="btn sm" disabled={testing || !reference.trim()} onclick={runTest}>{testing ? 'Testing…' : 'Test'}</button>
        </div>
        <label class="fx ai g8 t12" style="margin-top:8px"><input type="checkbox" bind:checked={remember} />Remember the key on this computer</label>
        <div class="faint t12" style="margin:2px 0 0 22px">{#if remember}Kept unencrypted in the library database (readable by you only), so 1Password isn't asked again. Anyone who can read that file can open your WhatsApp backups.{:else}Without this, the key is kept in memory for 12 hours after it is fetched.{/if}{#if stored} <b>A key is stored.</b> <button class="lnk" onclick={forget}>Forget it</button>{/if}</div>
        <div class="t12" style="margin-top:8px" aria-live="polite">
          {#if test}<span style="color:{test.ok ? 'var(--success)' : 'var(--danger)'}">{test.ok ? '✓ ' : ''}{test.message}</span>
          {:else}<span class="faint">An op:// reference, or a 1Password item id whose notes hold the 64-digit key.</span>{/if}
        </div>
      {/if}

      <label class="t12 dim lbl" for="rc-vcf">Contacts <span class="faint">(optional)</span></label>
      <div class="fx ai g8"><span id="rc-vcf" class="grow path">{contacts ? base(contacts) : 'None — chats are named by phone number'}</span><button class="btn sm" onclick={chooseContacts}>Choose .vcf…</button></div>

      {#if err}<p style="color:var(--danger);margin-top:12px" role="alert">{err}</p>{/if}
      <div class="acts">{#if why}<span class="faint t12" style="margin-right:auto;align-self:center">{why}</span>{/if}<button class="btn" disabled={busy} onclick={oncancel}>Cancel</button><button class="btn pri" disabled={busy || !backup || (!plainDb && !reference.trim())} onclick={run}>{busy ? 'Matching…' : 'Match chats'}</button></div>
    {/if}
  </div>
</div>

<style>
  .lbl { display: block; margin: 14px 0 4px; }
  .path { word-break: break-all; }
  .lnk { background: none; border: 0; padding: 0; color: var(--accent-text); cursor: pointer; font: inherit; text-decoration: underline; }
</style>
