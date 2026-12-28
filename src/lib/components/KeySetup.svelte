<script lang="ts">
  import { chats } from '#lib/chats';
  import { devices } from '#lib/devices.svelte';
  import { readKey } from '#lib/wakey';
  import { inTauri, isWeb, deviceFetchWaDb, type KeyCheck, type WaKeyState } from '#lib/api';

  // Where a phone's WhatsApp backup key is kept: this computer's keychain, or 1Password. Used on Devices, in Match chats and in
  // the setup guide. The key belongs to the phone it was made on; sourceId null = a backup file without a phone.
  let { sourceId, place = $bindable(null), guide = true }: { sourceId: number | null; place?: WaKeyState['place']; guide?: boolean } = $props();
  const uid = $props.id();
  let where = $state<'keychain' | 'onepassword'>('keychain');
  let saved = $state<WaKeyState | null>(null);
  let typed = $state('');
  let show = $state(false);
  let keep = $state(true);
  let reference = $state('');
  let remember = $state(false);
  let changing = $state(false);
  let busy = $state('');
  let check = $state<KeyCheck | null>(null);
  let err = $state('');
  const k = $derived(readKey(typed));
  const phone = $derived(devices.view.devices.find((d) => d.sourceId === sourceId && sourceId !== null));
  const text = (e: unknown) => String(e instanceof Error ? e.message : e);

  function apply(id: number | null, s: WaKeyState) {
    if (id !== sourceId) return; // another phone was picked meanwhile
    saved = s; place = s.place;
    reference = s.reference ?? ''; remember = s.remember;
    if (s.place) where = s.place === 'onepassword' ? 'onepassword' : 'keychain';
  }
  $effect(() => {
    const id = sourceId;
    saved = null; place = null; typed = ''; show = false; check = null; err = ''; changing = false;
    if (!isWeb) void chats.keyGet(id).then((s) => apply(id, s)).catch((e) => { if (id === sourceId) err = text(e); });
  });

  /** The only real proof is opening a backup. Fetch the newest one when the phone is there. */
  async function fetchBackup(id: number | null) {
    if (id !== null && inTauri && phone?.state === 'ready') { busy = 'Copying the backup from the phone…'; try { await deviceFetchWaDb(id); } catch { /* an earlier copy will do */ } }
  }
  async function verify(id: number | null) {
    if (id === null) return;
    await fetchBackup(id);
    busy = 'Trying the key on the backup…';
    const r = await chats.keyVerify(id);
    if (id === sourceId) check = r;
  }
  async function run(what: string, f: (id: number | null) => Promise<void>) {
    const id = sourceId;
    busy = what; err = ''; check = null;
    try { await f(id); } catch (e) { if (id === sourceId) err = text(e); }
    try { apply(id, await chats.keyGet(id)); } catch { /* shown already */ }
    busy = '';
  }
  /** Try what is in the form. Nothing is saved. */
  async function test() {
    const id = sourceId, what = where === 'keychain' ? { key: k.key } : { reference };
    busy = 'Testing…'; err = ''; check = null;
    try {
      await fetchBackup(id);
      busy = where === 'keychain' ? 'Trying the key on the backup…' : 'Asking 1Password, then trying the key…';
      const r = await chats.keyTry(id, what);
      if (id === sourceId) check = r;
    } catch (e) { if (id === sourceId) err = text(e); }
    busy = '';
  }
  const saveKey = () => run('Saving…', async (id) => { await chats.keySave(id, k.key, keep); typed = ''; show = false; changing = false; await verify(id); });
  const saveRef = () => run('Asking 1Password…', async (id) => {
    const ref = reference;
    await chats.keySet(id, ref, remember);
    const t = await chats.keyTest(id, ref);
    if (id !== sourceId) return;
    check = t;
    if (t.ok) { changing = false; await verify(id); }
  });
  const forget = () => run('Removing…', async (id) => { if (saved?.place === 'onepassword') await chats.keySet(id, '', false); else await chats.keyForget(id); });

  const status = $derived(
    saved?.place === 'keychain' ? 'Saved in this computer’s keychain.'
    : saved?.place === 'memory' ? 'Held until the app closes, for 12 hours at most. It is not saved.'
    : saved?.place === 'onepassword' ? `Read from 1Password${saved.stored ? ', with a copy in this computer’s keychain' : ' when it is needed'}.` : '');
</script>

{#if isWeb}
  <p class="dim t12">The backup key can only be set in the app on the computer itself, never over the network.</p>
{:else}
  <div class="ks">
    {#if saved?.place && !changing}
      <div class="fx ai g8 wrap"><i class="dot ok"></i><span class="grow">{status}</span>
        {#if sourceId !== null}<button class="btn sm" disabled={!!busy} onclick={() => run('', verify)}>Test</button>{/if}
        <button class="btn sm" disabled={!!busy} onclick={() => { changing = true; check = null; }}>Change…</button>
        <button class="btn sm ghost" disabled={!!busy} onclick={forget}>Remove</button></div>
    {:else}
      <div class="seg sm" role="group" aria-label="Where to keep the key" style="align-self:flex-start">
        <button class:on={where === 'keychain'} aria-pressed={where === 'keychain'} onclick={() => { where = 'keychain'; check = null; err = ''; }}>This computer</button>
        <button class:on={where === 'onepassword'} aria-pressed={where === 'onepassword'} onclick={() => { where = 'onepassword'; check = null; err = ''; }}>1Password</button>
      </div>
      {#if where === 'keychain'}
        <form class="col" onsubmit={(e) => { e.preventDefault(); if (k.ok && !busy) void saveKey(); }}>
          <label class="t12 dim" for="{uid}-key">64-digit key from WhatsApp</label>
          <div class="fx ai g8">
            <input id="{uid}-key" class="inp mono" type={show ? 'text' : 'password'} bind:value={typed} spellcheck="false" autocomplete="off" placeholder="Paste or type it; spaces are fine" aria-describedby="{uid}-hint" oninput={() => { err = ''; check = null; }} />
            <button type="button" class="btn sm" aria-pressed={show} onclick={() => (show = !show)}>{show ? 'Hide' : 'Show'}</button>
          </div>
          <span id="{uid}-hint" class="t12" class:faint={!k.ok} style={k.ok ? 'color:var(--success)' : ''} aria-live="polite">{k.hint}</span>
          <label class="fx ai g8 t12"><input type="checkbox" bind:checked={keep} />Save it in this computer’s keychain</label>
          <span class="faint t12 ind">{keep ? 'Encrypted by the system (GNOME Keyring, KWallet, macOS Keychain or Windows Credential Manager) and unlocked with your login.' : 'You will be asked again after the app closes, or after 12 hours.'}</span>
          <div class="fx ai g8"><button class="btn sm" type="button" disabled={!k.ok || !!busy} onclick={test}>Test</button><button class="btn sm pri" type="submit" disabled={!k.ok || !!busy}>{keep ? 'Save key' : 'Use key'}</button>{#if changing}<button type="button" class="btn sm ghost" onclick={() => { changing = false; typed = ''; check = null; err = ''; }}>Cancel</button>{/if}</div>
        </form>
      {:else}
        <form class="col" onsubmit={(e) => { e.preventDefault(); if (reference.trim() && !busy) void saveRef(); }}>
          <label class="t12 dim" for="{uid}-ref">Where it is in 1Password</label>
          <input id="{uid}-ref" class="inp" bind:value={reference} placeholder="op://Personal/WhatsApp key/notesPlain" spellcheck="false" autocomplete="off" oninput={() => { err = ''; check = null; }} />
          <span class="faint t12">A secret reference (op://vault/item/field), or the name of an item whose notes hold the key. Needs 1Password’s command line tool, <code>op</code>, with “Integrate with 1Password CLI” switched on in the 1Password app under Settings → Developer.</span>
          <label class="fx ai g8 t12"><input type="checkbox" bind:checked={remember} />Also keep a copy in this computer’s keychain</label>
          <span class="faint t12 ind">{remember ? '1Password is only asked again when the key no longer fits.' : '1Password is asked at most every 12 hours.'}</span>
          <div class="fx ai g8"><button class="btn sm" type="button" disabled={!reference.trim() || !!busy} onclick={test}>Test</button><button class="btn sm pri" type="submit" disabled={!reference.trim() || !!busy}>Save</button>{#if changing}<button type="button" class="btn sm ghost" onclick={() => { changing = false; reference = saved?.reference ?? ''; check = null; err = ''; }}>Cancel</button>{/if}</div>
        </form>
      {/if}
      {#if guide}<a class="t12" href="/welcome?step=key">How do I get this key?</a>{/if}
    {/if}
    <div class="t12" aria-live="polite">
      {#if busy}<span class="fx ai g8 dim"><span class="spin"></span>{busy}</span>
      {:else if err}<span style="color:var(--danger)">{err}</span>
      {:else if check?.problem === 'noBackup'}<span class="dim">{check.message} {phone && phone.state !== 'ready' ? 'Connect the phone and test again.' : 'It is tried when the phone is synced.'}</span>
      {:else if check}<span style="color:{check.ok ? 'var(--success)' : 'var(--danger)'}">{check.ok ? '✓ ' : ''}{check.message}</span>{/if}
    </div>
  </div>
{/if}

<style>
  .ks, .col { display: flex; flex-direction: column; gap: 8px; }
  .ind { margin-left: 22px; }
  a { color: var(--accent-text); }
  code { font-family: ui-monospace, Menlo, monospace; }
</style>
