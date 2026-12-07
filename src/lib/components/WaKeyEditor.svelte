<script lang="ts">
  import { chats } from '#lib/chats';
  import type { KeyCheck } from '#lib/api';

  // The WhatsApp backup key belongs to the phone it was made on, so each phone keeps its own.
  let { sourceId }: { sourceId: number } = $props();
  let open = $state(false);
  let reference = $state('');
  let saved = $state({ reference: '', remember: false });
  let remember = $state(false);
  let stored = $state(false);
  let test = $state<KeyCheck | null>(null);
  let busy = $state(false);
  let err = $state('');

  async function load() {
    const k = await chats.keyGet(sourceId);
    reference = saved.reference = k.reference ?? '';
    remember = saved.remember = k.remember;
    stored = k.stored;
  }
  $effect(() => { void sourceId; void load(); });

  const dirty = $derived(reference.trim() !== saved.reference || remember !== saved.remember);
  const summary = $derived(stored ? 'Key stored on this computer' : saved.reference ? 'Fetched from 1Password when needed' : 'Not set');

  async function save() {
    busy = true; err = '';
    try {
      await chats.keySet(sourceId, reference, remember);
      await load();
    } catch (e) { err = String(e instanceof Error ? e.message : e); }
    busy = false;
  }
  async function runTest() {
    busy = true; test = null; err = '';
    try {
      if (dirty) await chats.keySet(sourceId, reference, remember);
      test = await chats.keyTest(sourceId, reference);
      await load();
    } catch (e) { err = String(e instanceof Error ? e.message : e); }
    busy = false;
  }
  async function forget() { await chats.keyForget(sourceId); stored = false; test = null; }
</script>

<div class="wk">
  <button class="hd" aria-expanded={open} onclick={() => (open = !open)}>
    <svg class="i" viewBox="0 0 24 24" style="width:12px;height:12px;transform:rotate({open ? 90 : 0}deg)"><path d="M9 5l7 7-7 7" /></svg>
    <span>WhatsApp backup key</span><span class="faint">· {summary}</span>
  </button>
  {#if open}
    <div class="body">
      <input class="in" bind:value={reference} placeholder="op://Personal/WhatsApp key/notesPlain" spellcheck="false" autocomplete="off" aria-label="1Password reference for this phone's WhatsApp key" oninput={() => (test = null)} />
      <label class="fx ai g8 t12"><input type="checkbox" bind:checked={remember} />Remember the key on this computer</label>
      <div class="faint t12">{#if remember}Stored unencrypted in the library database (readable by you only), so 1Password isn't asked again.{:else}Otherwise the key is kept in memory for 12 hours after it is fetched.{/if}</div>
      <div class="fx ai g8">
        <button class="btn sm" disabled={busy || !dirty} onclick={save}>Save</button>
        <button class="btn sm" disabled={busy || !reference.trim()} onclick={runTest}>{busy ? 'Working…' : 'Test'}</button>
        {#if stored}<button class="btn sm ghost" disabled={busy} onclick={forget}>Forget stored key</button>{/if}
      </div>
      <div class="t12" aria-live="polite">
        {#if err}<span style="color:var(--danger)">{err}</span>
        {:else if test}<span style="color:{test.ok ? 'var(--success)' : 'var(--danger)'}">{test.ok ? '✓ ' : ''}{test.message}</span>{/if}
      </div>
    </div>
  {/if}
</div>

<style>
  .wk { border-top: 1px solid var(--border); padding-top: 8px; }
  .hd { display: flex; align-items: center; gap: 6px; background: none; border: 0; padding: 2px 0; color: var(--text-dim); font: inherit; font-size: 12px; cursor: pointer; }
  .hd:hover { color: var(--text); }
  .body { display: flex; flex-direction: column; gap: 8px; margin-top: 8px; }
  .in { height: 30px; padding: 0 10px; border-radius: var(--r-ctl); background: var(--surface-2); border: 1px solid var(--border); color: var(--text); font: inherit; font-size: 12px; }
  .in:focus { outline: none; border-color: var(--accent); }
</style>
