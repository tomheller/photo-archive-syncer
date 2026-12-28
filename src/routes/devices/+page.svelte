<script lang="ts">
  import Loading from '#lib/components/Loading.svelte';
  import Icon from '#lib/components/Icon.svelte';
  import GooglePhotosCard from '#lib/components/GooglePhotosCard.svelte';
  import { devices } from '#lib/devices.svelte';
  import { dups } from '#lib/dups.svelte';
  import WaKeyEditor from '#lib/components/WaKeyEditor.svelte';
  import type { DeviceInfo, DeviceRoot } from '#lib/api';

  const n = (v: number) => v.toLocaleString('en');
  const plural = (c: number, one: string) => `${n(c)} ${one}${c === 1 ? '' : 's'}`;

  function ago(ts: number | null) {
    if (!ts) return 'Never synced';
    const m = Math.round((Date.now() / 1000 - ts) / 60);
    if (m < 1) return 'Synced just now';
    if (m < 60) return `Synced ${plural(m, 'minute')} ago`;
    if (m < 1440) return `Synced ${plural(Math.round(m / 60), 'hour')} ago`;
    return `Synced ${plural(Math.round(m / 1440), 'day')} ago`;
  }
  // How the phone is reached: now if plugged in, otherwise how the last sync did it.
  const how = (d: DeviceInfo) => {
    const t = d.transport ?? d.lastTransport;
    if (!t) return null;
    const now = !!d.transport;
    return t === 'mtp'
      ? { label: 'File transfer', tip: (now ? 'Connected' : 'Last synced') + ' over plain USB file transfer (MTP). No USB debugging; SD card not included.' }
      : { label: 'USB debugging', tip: (now ? 'Connected' : 'Last synced') + ' through adb (USB debugging).' };
  };
  const status = (d: DeviceInfo) =>
    d.state === 'ready' ? { dot: 'ok', text: d.transport === 'mtp' ? 'Connected (file transfer)' : 'Connected' }
    : d.state === 'unauthorized' ? { dot: 'warn', text: 'Waiting for you to allow this computer on the phone' }
    : d.state === 'disconnected' ? { dot: '', text: 'Not connected' }
    : { dot: 'warn', text: 'Not responding' };

  let names = $state<Record<string, string>>({});
  let editing = $state<number | null>(null);
  let draft = $state('');

  async function toggle(d: DeviceInfo, r: DeviceRoot) {
    if (d.sourceId === null || devices.syncing) return;
    await devices.setRoots(d.sourceId, d.roots.map((x) => (x.id === r.id ? { ...x, enabled: !x.enabled } : x)));
  }
  async function saveName(d: DeviceInfo) {
    if (editing === null) return;
    const id = editing;
    editing = null;
    if (draft.trim() && draft.trim() !== d.name) await devices.rename(id, draft);
  }
  const dateOf = (t: number) => new Date(t * 1000).toLocaleDateString('en-CA'); // YYYY-MM-DD, also what <input type=date> wants
  const fromDate = (v: string) => (v ? Math.floor(new Date(v + 'T00:00:00').getTime() / 1000) : null);
  const human = (t: number) => new Date(t * 1000).toLocaleDateString('en', { day: 'numeric', month: 'short', year: 'numeric' });
  const syncable = $derived(devices.ready.filter((d) => d.sourceId !== null));
</script>

<header class="top">
  <div class="ttl"><h1 class="h20">Devices</h1><span class="dim t12">Syncing is manual. Plugging in a phone never starts anything.</span></div>
  <div class="grow"></div>
  <a class="btn ghost" href="/welcome?step=phone">Setup guide</a>
  {#if syncable.length > 1}
    <button class="btn" disabled={devices.syncing} onclick={() => devices.syncAll(syncable.map((d) => d.sourceId!))}>Sync all phones</button>
  {/if}
</header>

<div class="content">
  <div class="dscroll">
    {#if devices.error}
      <div class="banner warn" role="alert"><Icon name="phone" size="l" /><span>{devices.error}</span><div class="grow"></div><button class="btn sm ghost" onclick={() => (devices.error = null)}>Dismiss</button></div>
    {/if}

    {#if !devices.loaded}<Loading kind="rows" label="Looking for phones" />{/if}
    {#if devices.loaded && devices.view.adb === null}
      <div class="banner warn" role="status">
        <Icon name="phone" size="l" />
        <span><b>The adb tool is not installed.</b> It is how this app talks to Android phones.</span>
      </div>
      <p class="dim t12" style="margin:-4px 0 0">Install it with your package manager (on Debian or Ubuntu: <code>sudo apt install adb</code>), then plug the phone in.</p>
    {/if}

    {#if devices.loaded && devices.view.devices.length === 0 && devices.view.adb !== null}
      <div class="page-in" style="max-width:520px;margin:10vh auto;text-align:center">
        <h2 class="h20">No phone connected</h2>
        <p class="dim" style="margin:8px 0 14px">Plug in the phone with a USB cable, unlock it and choose <b>File transfer</b> for USB. That is enough. With Developer options and USB debugging turned on, syncing is faster and also reaches the SD card.</p>
        <p style="margin:0 0 14px"><a class="btn" href="/welcome?step=phone">Show me how</a></p>
        <p class="dim t12">Your files are only read. Nothing on the phone is changed or deleted.</p>
      </div>
    {/if}

    <div class="dgrid">
      {#each devices.view.devices as d (d.serial)}
        {@const st = status(d)}
        {@const p = d.sourceId !== null ? devices.progress(d.sourceId) : null}
        {@const out = d.sourceId !== null ? devices.outcomes[d.sourceId] : undefined}
        <article class="dcard">
          <div class="fx ai g16">
            <div class="devic"><Icon name="phone" size="xl" /></div>
            <div class="fx col grow" style="gap:2px;min-width:0">
              {#if editing !== null && editing === d.sourceId}
                <!-- svelte-ignore a11y_autofocus -->
                <input class="nm" bind:value={draft} aria-label="Phone name" autofocus onblur={() => saveName(d)} onkeydown={(e) => { if (e.key === 'Enter') void saveName(d); else if (e.key === 'Escape') editing = null; }} />
              {:else}
                <div class="fx ai g8">
                  <h2 class="h20">{d.name}</h2>
                  {#if d.registered}<button class="btn ghost icon sm" aria-label="Rename phone" title="Rename" onclick={() => { editing = d.sourceId; draft = d.name; }}><svg class="i" viewBox="0 0 24 24"><path d="M4 20l4-1 11-11-3-3L5 16zM14 7l3 3" /></svg></button>{/if}
                </div>
              {/if}
              {#if d.registered && d.sourceId !== null}
                {@const sid = d.sourceId}
                <label class="fx ai g8 t12 dim">Belongs to
                  <input class="owner" value={d.owner ?? ''} placeholder="Who uses this phone?" maxlength="40" aria-label="Owner of {d.name}"
                    onchange={(e) => void devices.setOwner(sid, e.currentTarget.value)} />
                </label>
              {/if}
              <div class="fx ai g8 t12 dim"><i class="dot {st.dot}"></i><span>{st.text}</span>{#if d.model}<span class="faint">·</span><span>{d.model}</span>{/if}
                {#if how(d)}<span class="via" title={how(d)!.tip}>{how(d)!.label}</span>{/if}</div>
            </div>
            {#if d.registered}<div class="fx col" style="align-items:flex-end"><span class="m">{plural(d.items, 'item')}</span><span class="t11 dim">{ago(d.lastSyncAt)}</span></div>{/if}
          </div>

          {#if !d.registered}
            {#if d.state === 'ready'}
              <p class="t12 dim">This phone has not been set up yet. Give it a name you will recognise.</p>
              <form class="fx ai g8" onsubmit={(e) => { e.preventDefault(); void devices.register(d, names[d.serial] ?? d.name); }}>
                <input class="nm grow" placeholder={d.name} bind:value={names[d.serial]} aria-label="Name for this phone" />
                <button class="btn pri" type="submit">Set up</button>
              </form>
            {:else if d.state === 'unauthorized'}
              <p class="t12 dim">Unlock the phone and tap <b>Allow</b> on the USB debugging prompt. Tick “Always allow from this computer” to skip it next time.</p>
            {/if}
          {:else}
            <div class="fx wrap g8" role="group" aria-label="Folders to copy">
              {#each d.roots as r (r.id)}
                <button class="chip" class:on={r.enabled} aria-pressed={r.enabled} title={r.path} disabled={devices.syncing} onclick={() => toggle(d, r)}>
                  {#if r.enabled}<svg class="i" viewBox="0 0 24 24" style="width:12px;height:12px"><path d="M5 12.5l4.5 4.5L19 7.5" /></svg>{/if}{r.label}
                </button>
              {/each}
            </div>

            {#if d.transport === 'mtp' && d.state === 'ready' && !p}
              <p class="t12 dim" style="margin:0">Connected in file-transfer mode. Keep the phone unlocked while it copies. The SD card is not included; USB debugging would add it and make syncing faster.</p>
            {/if}

            <WaKeyEditor sourceId={d.sourceId!} />

            {#if p}
              <div class="fx col g8">
                <div class="fx ai jb"><span class="fx ai g8 m"><span class="spin"></span>{p.total ? `Copying ${n(p.done)} of ${n(p.total)}` : 'Looking at what is on the phone…'}</span></div>
                <div class="prog" role="progressbar" aria-label="Sync progress" aria-valuenow={p.total ? Math.round((p.done / p.total) * 100) : 0} aria-valuemin="0" aria-valuemax="100"><i style="width:{p.total ? (p.done / p.total) * 100 : 3}%"></i></div>
                <div class="fx ai jb"><span class="t12 dim">Files are only read from the phone. Stopping is safe: the next sync carries on.</span><button class="btn sm" onclick={() => devices.cancel()}>Stop</button></div>
              </div>
            {:else if out}
              {@const s = out.summary}
              {#if out.error}
                <div class="cr err"><Icon name="phone" /><span>{out.error}</span></div>
              {:else if s}
                <div class="fx g16" style="padding:12px 0 2px;border-top:1px solid var(--border)">
                  {#if s.skippedOlder}<div class="stat"><b>{n(s.skippedOlder)}</b><span class="t12 dim">older, left alone</span></div>{/if}
                  <div class="stat"><b>{n(s.newAssets)}</b><span class="t12 dim">new</span></div>
                  <div class="stat"><b>{n(s.alreadyInLibrary)}</b><span class="t12 dim">already in library</span></div>
                  <div class="stat"><b>{n(s.skippedUnchanged)}</b><span class="t12 dim">unchanged</span></div>
                  {#if s.skippedRemoved}<div class="stat"><b>{n(s.skippedRemoved)}</b><span class="t12 dim">deleted before, left out</span></div>{/if}
                </div>
                {#if s.failed}<div class="cr warn"><Icon name="phone" /><span>{plural(s.failed, 'file')} could not be copied. Run the sync again to retry them.</span></div>{/if}
                {#if s.whatsappDb}
                  <div class="cr"><Icon name="phone" /><span>
                    WhatsApp database {s.whatsappDb.pulled ? 'copied from the phone' : 'is up to date'} (backup from {human(s.whatsappDb.remoteMtime)}).
                    {#if !s.whatsappMatch && !s.whatsappMatchError}<a href="/chats">Match chats</a> to sort the new WhatsApp items.{/if}
                  </span></div>
                {/if}
                {#if s.whatsappMatch}
                  <div class="cr"><Icon name="chat" /><span>
                    Chats matched: {plural(s.whatsappMatch.matched + s.whatsappMatch.matchedByName, 'item')} sorted{#if s.whatsappMatch.chatsCreated}, {plural(s.whatsappMatch.chatsCreated, 'new chat')}{/if}.
                    {#if s.whatsappMatch.stillUnsorted}{n(s.whatsappMatch.stillUnsorted)} still unsorted (newer than WhatsApp's last backup).{/if}
                  </span></div>
                {:else if s.whatsappMatchError}
                  <div class="cr warn"><Icon name="chat" /><span>{s.whatsappMatchError} <a href="/chats">Match chats by hand</a></span></div>
                {/if}
                {#each (s.roots ?? []).filter((r) => r.missing) as r (r.path)}
                  <div class="cr"><Icon name="phone" /><span>{r.label}: this folder does not exist on the phone, so it was skipped.</span></div>
                {/each}
                <div class="fx ai jb">
                  <span class="t12 fx ai g8" class:ok-t={!out.cancelled}>{out.cancelled ? 'Stopped. Run it again to carry on.' : 'Finished just now'}</span>
                  {#if dups.total > 0}<a class="btn sm" href="/duplicates">Review {plural(dups.total, 'duplicate group')}</a>{/if}
                </div>
              {/if}
            {:else}
              <div class="fx ai g12">
                <button class="btn pri lg" disabled={d.state !== 'ready' || devices.syncing || !d.roots.some((r) => r.enabled)} onclick={() => d.sourceId !== null && devices.sync(d.sourceId)}>
                  <svg class="i" viewBox="0 0 24 24"><path d="M20 11a8 8 0 0 0-14-4L4 9M4 4v5h5M4 13a8 8 0 0 0 14 4l2-2M20 20v-5h-5" /></svg>Sync this phone
                </button>
                <span class="t12 dim">{d.state !== 'ready' ? 'Connect the phone to sync.' : !d.roots.some((r) => r.enabled) ? 'Choose at least one folder.' : d.lastSyncAt ? 'Only files newer than the last sync are looked at.' : d.since ? `Only files from ${human(d.since)} on.` : 'The first sync can take a while.'}</span>
              </div>
              <div class="fx ai wrap g8 t12 dim">
                <label class="fx ai g8">Only files newer than
                  <input type="date" class="nm" value={d.since ? dateOf(d.since) : ''} disabled={devices.syncing}
                    onchange={(e) => d.sourceId !== null && devices.setSince(d.sourceId, fromDate(e.currentTarget.value))} />
                </label>
                {#if !d.since && d.suggestedSince}
                  <button class="btn sm" disabled={devices.syncing} title="The newest WhatsApp file already in the library"
                    onclick={() => d.sourceId !== null && devices.setSince(d.sourceId, d.suggestedSince!)}>Use {human(d.suggestedSince)}</button>
                {/if}
                {#if d.since || d.lastSyncAt}
                  <button class="btn sm" disabled={d.state !== 'ready' || devices.syncing} title="Ignore the date and the last sync; files already in the library are still skipped"
                    onclick={() => d.sourceId !== null && devices.sync(d.sourceId, true)}>Sync everything</button>
                {/if}
              </div>
            {/if}
          {/if}
        </article>
      {/each}
    </div>

    <GooglePhotosCard />
  </div>
</div>

<style>
  .via { padding: 1px 8px; border-radius: 999px; background: var(--surface-2); border: 1px solid var(--border); font-size: 11px; color: var(--text-dim); }
  .owner { height: 24px; padding: 0 8px; border-radius: var(--r-ctl); background: var(--surface-2); border: 1px solid var(--border); color: var(--text); font: inherit; width: 160px; }
  .owner::placeholder { color: var(--text-faint); }
  .dscroll { position: absolute; inset: 0; overflow-y: auto; padding: 24px 28px; display: flex; flex-direction: column; gap: 16px; }
  .dgrid { display: grid; grid-template-columns: repeat(auto-fill, minmax(380px, 1fr)); gap: 16px; align-items: start; }
  .stat { display: flex; flex-direction: column; gap: 2px; flex: 1; }
  .stat b { font: 400 24px/1.1 var(--serif); }
  .nm { height: 30px; padding: 0 8px; border-radius: var(--r-ctl); background: var(--surface-2); border: 1px solid var(--border); color: var(--text); font: inherit; min-width: 0; }
  code { font-family: ui-monospace, Menlo, monospace; background: var(--surface-2); padding: 1px 5px; border-radius: 4px; }
  .chip { cursor: pointer; } .chip:disabled { cursor: default; opacity: .7; }
</style>
