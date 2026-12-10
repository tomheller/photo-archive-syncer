<script lang="ts">
  import { onMount } from 'svelte';
  import Icon from '#lib/components/Icon.svelte';
  import { ui } from '#lib/ui.svelte';
  import { jobs } from '#lib/jobs.svelte';
  import { toasts } from '#lib/toasts.svelte';
  import ConfirmDialog from '#lib/components/ConfirmDialog.svelte';
  import { people } from '#lib/people.svelte';
  import type { FaceStats } from '#lib/api';
  import { fmtBytes } from '#lib/format';
  import { tagsStatus, tagsSetAuto, tagsInstall, tagsScan, type TagsStatus, healthCheck, healthReport, type HealthReport, inTauri, isWeb, webStatus, webSet, type WebStatus, settingsOverview, backupNow, setLibrary, pickFolder, type SettingsOverview } from '#lib/api';
  import { mockSettings, mockBackup } from '#lib/mock/settings';
  import { chats } from '#lib/chats';
  import type { PinStatus } from '#lib/api';

  let o = $state<SettingsOverview | null>(null);
  let busy = $state(false);
  const load = async () => { o = await (inTauri ? settingsOverview() : mockSettings()); };
  let web = $state<WebStatus | null>(null);
  let webPort = $state(8787);
  async function loadWeb() { if (inTauri && !isWeb) { web = await webStatus(); webPort = web.port; } }
  async function toggleWeb() {
    if (!web) return;
    try { web = await webSet(!web.enabled, webPort); } catch (e) { toasts.show(String(e)); web = await webStatus(); }
  }
  async function copyUrl(u: string) { try { await navigator.clipboard.writeText(u); toasts.show('Address copied'); } catch { /* select it instead */ } }
  let fs = $state<FaceStats | null>(null);
  let confirmFaces = $state(false);
  const loadFaces = async () => { fs = await people.stats(); };
  let tags = $state<TagsStatus | null>(null);
  let tagsErr = $state('');
  const loadTags = async () => { if (inTauri && !isWeb) tags = await tagsStatus(); };
  const tagsBusy = $derived(jobs.current?.state === 'running');
  async function tagsDo(f: () => Promise<unknown>) { tagsErr = ''; try { await f(); } catch (e) { tagsErr = String(e instanceof Error ? e.message : e); } }
  const tagsJobDone = $derived((jobs.current?.kind === 'tag_scan' || jobs.current?.kind === 'tags_install') && jobs.current.state !== 'running');
  $effect(() => { if (tagsJobDone) void loadTags(); });
  let health = $state<HealthReport | null>(null);
  let healthErr = $state('');
  const loadHealth = async () => { if (inTauri) health = await healthReport(); };
  async function runHealth() { healthErr = ''; try { await healthCheck(); } catch (e) { healthErr = String(e instanceof Error ? e.message : e); } }
  const ranHealth = $derived(jobs.current?.kind === 'health_check' && jobs.current.state === 'done');
  $effect(() => { if (ranHealth) void loadHealth(); });
  const problems = $derived(health ? health.missing + health.changed + health.unreadable : 0);
  let pin = $state<PinStatus | null>(null);
  let pinCur = $state('');
  let pinNew = $state('');
  const loadPin = async () => { pin = await chats.pinStatus(); };
  async function pinDo(f: () => Promise<void>, done: string) {
    try { await f(); toasts.show(done); pinCur = ''; pinNew = ''; await loadPin(); }
    catch (e) { toasts.show(String(e instanceof Error ? e.message : e)); }
  }
  onMount(() => { void loadPin(); void loadTags(); void loadHealth(); void load(); void loadFaces(); void loadWeb(); });
  async function opt(key: 'auto' | 'paused') {
    if (!fs) return;
    const v = !fs[key];
    await people.setOption(key, v);
    await loadFaces();
  }
  async function wipeFaces() {
    confirmFaces = false;
    try { await people.deleteAll(); toasts.show('Face data deleted. Your photos were not touched.'); await loadFaces(); }
    catch (e) { toasts.show(String(e instanceof Error ? e.message : e)); }
  }
  const when = (t: number) => new Date(t * 1000).toLocaleString('en', { dateStyle: 'medium', timeStyle: 'short' });

  async function backup() {
    busy = true;
    try { await (inTauri ? backupNow() : mockBackup()); toasts.show('Backed up. Favorites, trips and chats were also exported as plain text.'); await load(); }
    catch (e) { toasts.show(String(e instanceof Error ? e.message : e)); }
    busy = false;
  }
  async function changeLibrary() {
    const p = await pickFolder();
    if (!p) return;
    try { await setLibrary(p); toasts.show('New imports go to the new folder. Existing files are not moved.'); await load(); }
    catch (e) { toasts.show(String(e instanceof Error ? e.message : e)); }
  }
</script>

<header class="top"><div class="ttl"><h1 class="h20">Settings</h1></div></header>

<div class="content">
  <div class="sscroll">
    {#if o}
      <section>
        <h2 class="h15">Library</h2>
        <div class="card">
          <div class="row"><span class="dim">Location</span><span class="val">{o.libraryPath}</span>{#if inTauri}<button class="btn sm" onclick={changeLibrary}>Change…</button>{/if}</div>
          <div class="row"><span class="dim">Items</span><span class="val">{o.items.toLocaleString('en')}</span></div>
          <div class="row"><span class="dim">Database</span><span class="val">{o.dataDir} · {fmtBytes(o.dbBytes)}</span></div>
          <p class="faint t12">Originals are copied into <code>originals/YYYY/MM</code> inside the library. Changing the location only affects new imports; nothing is moved or deleted.</p>
        </div>
      </section>

      <section>
        <h2 class="h15">Backups</h2>
        <div class="card">
          <div class="row">
            <span class="dim">A copy of the database is made automatically once a day, and the last 7 are kept in <code>backups/</code> inside the library. Favorites, trips and chat choices are also written as plain text to <code>sidecar/</code>.</span>
            <button class="btn sm pri" disabled={busy} onclick={backup}>{busy ? 'Backing up…' : 'Back up now'}</button>
          </div>
          {#each o.backups as b (b.name)}
            <div class="row t12"><span>{b.name}</span><span class="dim">{when(b.createdAt)} · {fmtBytes(b.size)}</span></div>
          {:else}
            <p class="faint t12">No backups yet. The first one is made once the library has content.</p>
          {/each}
        </div>
      </section>

      {#if pin}
      <section>
        <h2 class="h15">Private chats</h2>
        <div class="card">
          <p class="dim t12">Protect a chat with a PIN from the chat's own page. Its photos and videos then stay out of the library, search, map and the photo calendar, and the chat only opens after the PIN. This hides them from whoever shares this computer; it does not encrypt the files.</p>
          {#if pin.set}
            <div class="row"><span class="dim">{pin.protectedChats === 1 ? '1 chat is protected' : `${pin.protectedChats} chats are protected`}</span></div>
            <div class="row"><span>Current PIN</span><input class="inp" type="password" autocomplete="off" bind:value={pinCur} aria-label="Current PIN" style="width:140px" /></div>
            <div class="row"><span>New PIN</span><span class="fx ai g8"><input class="inp" type="password" autocomplete="off" bind:value={pinNew} aria-label="New PIN" style="width:140px" /><button class="btn sm pri" disabled={!pinCur || !pinNew} onclick={() => pinDo(() => chats.pinSet(pinNew, pinCur), 'PIN changed.')}>Change PIN</button></span></div>
            <div class="row"><span class="dim t12">Removing the PIN also ends the protection of every chat.</span><button class="btn sm out-d" disabled={!pinCur} onclick={() => pinDo(() => chats.pinClear(pinCur), 'PIN removed. No chat is protected any more.')}>Remove PIN</button></div>
          {:else}
            <div class="row"><span>PIN (4 or more characters)</span><span class="fx ai g8"><input class="inp" type="password" autocomplete="off" bind:value={pinNew} aria-label="New PIN" style="width:140px" /><button class="btn sm pri" disabled={pinNew.length < 4} onclick={() => pinDo(() => chats.pinSet(pinNew, null), 'PIN set. Protect a chat from its page.')}>Set PIN</button></span></div>
          {/if}
        </div>
      </section>
      {/if}

      {#if inTauri && !isWeb}
      <section>
        <h2 class="h15">Web access</h2>
        <div class="card">
          <p class="dim t12">Open your library in a browser on this network, such as a phone on the home Wi-Fi. Anyone on the network can view it and make changes (favorites, trash, names), with no password, so only switch this on at home. It only works while this app is open.</p>
          <div class="row"><span>Let other devices open the library</span><button class="sw" class:on={web?.enabled} role="switch" aria-checked={web?.enabled ?? false} aria-label="Web access" onclick={toggleWeb}></button></div>
          <div class="row"><span>Port</span><input class="inp" type="number" min="1024" max="65535" bind:value={webPort} disabled={web?.enabled} style="width:90px" aria-label="Port" /></div>
          {#if web?.enabled}
            <div class="row"><span class="dim t12">Open on your phone</span><span class="fx ai g8">{#each web.urls as u (u)}<code>{u}</code><button class="btn sm" onclick={() => copyUrl(u)}>Copy</button>{:else}<span class="dim t12">No network address found. Is this computer on Wi-Fi?</span>{/each}</span></div>
          {/if}
          {#if web?.enabled && web.qr}
            <div class="row" style="align-items:flex-start"><span class="dim t12" style="max-width:34ch">Point a phone camera at this code to open the library. The phone has to be on the same Wi-Fi.</span><span class="qr" aria-label="QR code for {web.urls[0]}">{@html web.qr}</span></div>
          {/if}
          {#if web?.error}<div class="row"><span class="t12" style="color:var(--danger)">{web.error}</span></div>{/if}
        </div>
      </section>
      {/if}

      {#if inTauri && !isWeb && tags}
      <section>
        <h2 class="h15">Tags and content search</h2>
        <div class="card">
          <p class="dim t12">A small image model (CLIP) runs on this computer to describe each picture in plain words, like “beach” or “dog”, and to find pictures by what is in them. Nothing is uploaded.</p>
          {#if !tags.installed}
            <p class="t13" style="margin:10px 0 0">The model is not installed yet. It is a one-time download of about 155 MB from huggingface.co.</p>
            <div class="fx g8" style="margin-top:12px"><button class="btn pri" disabled={tagsBusy} onclick={() => tagsDo(tagsInstall)}>Download model</button></div>
          {:else}
            <p class="t13" style="margin:10px 0 0">{tags.embedded.toLocaleString('en')} of {tags.total.toLocaleString('en')} pictures looked at.</p>
            <label class="fx ai g8 t13" style="margin-top:10px"><input type="checkbox" checked={tags.auto} onchange={(e) => tagsDo(async () => { await tagsSetAuto(e.currentTarget.checked); await loadTags(); })} /> Look at new pictures after each import</label>
            <div class="fx g8" style="margin-top:12px"><button class="btn" disabled={tagsBusy || tags.embedded >= tags.total} onclick={() => tagsDo(tagsScan)}>{tags.embedded ? 'Continue tagging' : 'Start tagging'}</button></div>
          {/if}
          {#if tagsErr}<p class="err-t t12" style="margin:8px 0 0">{tagsErr}</p>{/if}
        </div>
      </section>
      {/if}

      {#if inTauri && !isWeb}
      <section>
        <h2 class="h15">Library health</h2>
        <div class="card">
          <p class="dim t12">Reads every original again and compares it with the fingerprint taken when it was imported. This finds files that were deleted, damaged or edited outside the app. It reads your whole library, so it can take a while.</p>
          {#if health}
            <p class="t13" style="margin:10px 0 0">
              {#if problems === 0}All {health.checked.toLocaleString('en')} originals ({fmtBytes(health.bytes)}) are intact.{:else}{problems.toLocaleString('en')} of {health.checked.toLocaleString('en')} originals need a look.{/if}
              <span class="dim t12">Checked {new Date(health.at * 1000).toLocaleString('en', { dateStyle: 'medium', timeStyle: 'short' })}.</span>
            </p>
            {#if health.thumbsMissing}<p class="dim t12" style="margin:4px 0 0">{health.thumbsMissing.toLocaleString('en')} previews are missing and will show as blank until the photo is imported again.</p>{/if}
            {#if problems}
              <ul class="hp">
                {#each health.problems as p (p.id)}<li><span class="chip" class:warn={p.problem !== 'missing'}>{p.problem === 'missing' ? 'Missing' : p.problem === 'changed' ? 'Changed' : 'Unreadable'}</span><span class="t12 dim hpath">{p.path}</span></li>{/each}
              </ul>
              {#if problems > health.problems.length}<p class="dim t12" style="margin:4px 0 0">Showing the first {health.problems.length.toLocaleString('en')}.</p>{/if}
              <p class="dim t12" style="margin:8px 0 0">Missing or damaged files can be restored from a backup of your library folder; the app never deletes or rewrites originals itself.</p>
            {/if}
          {/if}
          {#if healthErr}<p class="err-t t12" style="margin:8px 0 0">{healthErr}</p>{/if}
          <div class="fx g8" style="margin-top:12px"><button class="btn" onclick={runHealth} disabled={jobs.current?.state === 'running'}>{health ? 'Check again' : 'Check now'}</button></div>
        </div>
      </section>
      {/if}

      <section>
        <h2 class="h15">Face recognition</h2>
        <div class="card">
          <p class="dim t12">Faces are found and grouped on this computer. Nothing is uploaded, and no one is named unless you name them.</p>
          {#if fs}
            <div class="row"><span>Scan automatically after an import</span><button class="sw" class:on={fs.auto} role="switch" aria-checked={fs.auto} aria-label="Scan automatically after an import" onclick={() => opt('auto')}></button></div>
            <div class="row"><span>Pause scanning</span><button class="sw" class:on={fs.paused} role="switch" aria-checked={fs.paused} aria-label="Pause scanning" onclick={() => opt('paused')}></button></div>
            <div class="row"><span class="dim t12">{fs.faces.toLocaleString('en')} faces · {fs.people.toLocaleString('en')} people · {fmtBytes(fs.bytes)}</span><button class="btn out-d" disabled={fs.faces === 0} onclick={() => (confirmFaces = true)}>Delete all face data…</button></div>
          {/if}
        </div>
      </section>

      <section>
        <h2 class="h15">Tools</h2>
        <div class="card">
          {#each o.tools as t (t.name)}
            <div class="row"><span class="fx ai g8"><i class="dot" class:ok={t.found} class:warn={!t.found}></i><code>{t.name}</code></span><span class="dim t12">{t.found ? 'Found' : t.hint}</span></div>
          {/each}
        </div>
      </section>

      <section>
        <h2 class="h15">Elsewhere</h2>
        <div class="card">
          <div class="row"><span>Trips: how far from home and how long a gap</span><a class="btn sm" href="/trips">Open Trips</a></div>
          <div class="row"><span>WhatsApp: backup key (1Password) and chat matching</span><a class="btn sm" href="/chats">Open Chats</a></div>
          <div class="row"><span>Phones: owners, folders to sync</span><a class="btn sm" href="/devices">Open Devices</a></div>
        </div>
      </section>

      <section>
        <h2 class="h15">Appearance</h2>
        <div class="card">
          <div class="row"><span>Theme</span>
            <div class="seg sm" role="group" aria-label="Theme">
              <button class:on={ui.theme === 'light'} aria-pressed={ui.theme === 'light'} onclick={() => ui.theme !== 'light' && ui.toggleTheme()}>Light</button>
              <button class:on={ui.theme === 'dark'} aria-pressed={ui.theme === 'dark'} onclick={() => ui.theme !== 'dark' && ui.toggleTheme()}>Dark</button>
            </div>
          </div>
        </div>
      </section>

      <section class="build" aria-label="About this build">
        <p class="faint t12"><Icon name="grid" /> Photo Archive Syncer {o.build.version}</p>
        <dl class="faint t12 bk">
          <dt>Commit</dt><dd><code>{o.build.commit}</code>{#if o.build.dirty} <span title="Built with uncommitted changes">+ local changes</span>{/if}{#if o.build.branch} · {o.build.branch}{/if}</dd>
          <dt>Built</dt><dd>{new Date(o.build.builtAt).toLocaleString()} · {o.build.profile}</dd>
        </dl>
      </section>
    {/if}
  </div>
</div>

{#if confirmFaces}
  <ConfirmDialog title="Delete all face data?" body="This removes every found face, group and name from People. Your photos are not touched. You can scan again whenever you like." confirmLabel="Delete face data" danger onconfirm={wipeFaces} oncancel={() => (confirmFaces = false)} />
{/if}

<style>
  .hp { list-style: none; margin: 10px 0 0; padding: 0; max-height: 220px; overflow: auto; display: flex; flex-direction: column; gap: 4px; }
  .hp li { display: flex; gap: 8px; align-items: center; }
  .hpath { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .qr { display: block; width: 176px; height: 176px; border-radius: 8px; overflow: hidden; flex: none; }
  .qr :global(svg) { width: 100%; height: 100%; display: block; }
  .build { margin-top: 24px; }
  .bk { display: grid; grid-template-columns: 56px 1fr; gap: 2px 12px; margin: 6px 0 0; }
  .bk dd { margin: 0; }
  .sscroll { position: absolute; inset: 0; overflow-y: auto; padding: 20px max(28px, calc(100% - 788px)) 48px 28px; }
  section { margin-bottom: 28px; }
  h2 { margin-bottom: 10px; }
  .card { background: var(--surface-1); border: 1px solid var(--border); border-radius: var(--r-card); padding: 6px 16px; }
  .row { display: flex; align-items: center; gap: 12px; padding: 9px 0; border-bottom: 1px solid var(--border); justify-content: space-between; }
  .row:last-child, .card > p { border-bottom: 0; }
  .row .val { flex: 1; word-break: break-all; text-align: right; }
  .card > p { margin: 8px 0 10px; }
  code { font-family: ui-monospace, monospace; font-size: 12px; }
</style>
