<script lang="ts">
  import { onMount, tick } from 'svelte';
  import Icon from '#lib/components/Icon.svelte';
  import { ui } from '#lib/ui.svelte';
  import { jobs } from '#lib/jobs.svelte';
  import { toasts } from '#lib/toasts.svelte';
  import ConfirmDialog from '#lib/components/ConfirmDialog.svelte';
  import { updates, RELEASES } from '#lib/updates.svelte';
  import { features } from '#lib/features.svelte';
  import { people } from '#lib/people.svelte';
  import type { FaceStats } from '#lib/api';
  import { fmtBytes } from '#lib/format';
  import { tagsStatus, tagsSetAuto, tagsInstall, tagsScan, type TagsStatus, healthCheck, healthReport, type HealthReport, inTauri, isWeb, webStatus, webSet, type WebStatus, settingsOverview, backupNow, setLibrary, pickFolder, removedCount, removedAllow, restoreOptions, restoreStart, type RestoreOptions, type SettingsOverview } from '#lib/api';
  import { mockSettings, mockBackup, mockRestoreOptions } from '#lib/mock/settings';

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
  onMount(() => { void loadTags(); void loadHealth(); void loadRemoved(); void loadRestore(); void load().then(async () => { await tick(); if (location.hash) document.querySelector(location.hash)?.scrollIntoView(); }); void loadFaces(); void loadWeb(); });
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
    try { await (inTauri ? backupNow() : mockBackup()); toasts.show('Backed up. Favorites, trips and chats were also exported as plain text.'); await load(); await loadRestore(); }
    catch (e) { toasts.show(String(e instanceof Error ? e.message : e)); }
    busy = false;
  }
  async function toggleCalendar() { try { await features.set('calendar', !features.calendar); } catch (e) { toasts.show(String(e instanceof Error ? e.message : e)); } }
  // ---- restore ----
  let ro = $state<RestoreOptions | null>(null);
  let asking = $state<{ name: string | null; at?: number } | null>(null);
  const running = $derived(jobs.current?.state === 'running');
  const loadRestore = async () => { ro = isWeb ? null : inTauri ? await restoreOptions() : mockRestoreOptions(); };
  async function restore() {
    const a = asking;
    asking = null;
    if (!a) return;
    if (!inTauri) { toasts.show('Restoring only works in the app.'); return; }
    try { await restoreStart(a.name); } catch (e) { toasts.show(String(e instanceof Error ? e.message : e)); }
  }
  // Everything on this page may be different after a restore.
  $effect(() => { if (jobs.revision && (jobs.restored || jobs.current?.kind === 'restore')) { void load(); void loadRestore(); void loadRemoved(); void loadFaces(); void loadTags(); } });
  let removed = $state(0);
  const loadRemoved = async () => { if (inTauri) removed = await removedCount(); };
  async function allowRemoved() {
    try { const c = await removedAllow(); toasts.show(`${c.toLocaleString('en')} deleted ${c === 1 ? 'item' : 'items'} can be imported again.`); await loadRemoved(); }
    catch (e) { toasts.show(String(e instanceof Error ? e.message : e)); }
  }
  async function changeLibrary() {
    const p = await pickFolder();
    if (!p) return;
    try { await setLibrary(p); toasts.show('The library is now in the new folder.'); await load(); await loadRestore(); }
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
          {#if removed}<div class="row"><span class="dim">{removed.toLocaleString('en')} permanently deleted {removed === 1 ? 'item is' : 'items are'} left out when a phone or folder still has {removed === 1 ? 'it' : 'them'}.</span><button class="btn sm" onclick={allowRemoved}>Allow again</button></div>{/if}
          <p class="faint t12">Originals are copied into <code>originals/YYYY/MM</code> inside the library. To move the library, close the app, move the whole folder, then choose its new place here. The app never moves it for you.</p>
        </div>
      </section>

      <section>
        <h2 class="h15" id="backups">Backups</h2>
        <div class="card">
          {#if jobs.restored}
            {@const r = jobs.restored}
            <p class="t13"><b>Library restored.</b>
              {r.added.toLocaleString('en')} {r.added === 1 ? 'photo or video was' : 'photos and videos were'} added from your files.
              {#if r.dropped}{r.dropped.toLocaleString('en')} deleted {r.dropped === 1 ? 'item was' : 'items were'} left out.{/if}
              {#if r.missing}{r.missing.toLocaleString('en')} {r.missing === 1 ? 'original is' : 'originals are'} missing from the library folder; “Library health” below can list {r.missing === 1 ? 'it' : 'them'}.{/if}
              {#if r.failed}{r.failed.toLocaleString('en')} {r.failed === 1 ? 'file' : 'files'} couldn't be read{r.errors.length ? `: ${r.errors.slice(0, 3).join('; ')}` : ''}.{/if}
              {#if r.peopleWaiting}Names of {r.peopleWaiting.toLocaleString('en')} {r.peopleWaiting === 1 ? 'person' : 'people'} return with the next face scan.{/if}
              {#if r.savedAs}The library as it was before is kept as <code>{r.savedAs}</code>.{/if}
            </p>
          {/if}
          {#if ro?.damaged}<p class="t13">The app's database was damaged, so it was put aside as <code>{ro.damaged}</code> and the app started with an empty one. Your photos are still in the library folder. Restore a backup below to get everything else back.</p>{/if}
          {#if ro?.unfinished}
            <div class="row"><span>A restore was stopped before it finished.</span><button class="btn sm pri" disabled={running} onclick={() => { asking = { name: null }; void restore(); }}>Continue</button></div>
          {:else if ro?.canRebuild}
            <div class="row"><span>{ro.backups.length ? 'If none of the backups below works, the library can also be rebuilt from your files.' : 'Your photos are here, but the library is empty and there is no backup. It can be rebuilt from your files.'}</span><button class="btn sm" class:pri={!ro.backups.length} disabled={running} onclick={() => (asking = { name: null })}>Rebuild from files…</button></div>
          {/if}
          <div class="row">
            <span class="dim">A copy of the database is made automatically once a day, and the last 7 are kept in <code>backups/</code> inside the library. Favorites, albums, trips, chats, dates and names are also written as plain text to <code>sidecar/</code>.</span>
            <button class="btn sm pri" disabled={busy || !o.items} onclick={backup}>{busy ? 'Backing up…' : 'Back up now'}</button>
          </div>
          {#each o.backups as b (b.name)}
            <div class="row t12"><span>{b.name}</span><span class="fx ai g8"><span class="dim">{when(b.createdAt)} · {fmtBytes(b.size)}</span>{#if !isWeb}<button class="btn sm" disabled={running} aria-label="Restore the backup from {when(b.createdAt)}" onclick={() => (asking = { name: b.name, at: b.createdAt })}>Restore…</button>{/if}</span></div>
          {:else}
            <p class="faint t12">No backups yet. The first one is made once the library has content.</p>
          {/each}
        </div>
      </section>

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
        <h2 class="h15" id="features">Features</h2>
        <div class="card">
          <div class="row"><span>Calendar<br /><span class="dim t12">Choose a photo for each month and export them for a printed calendar. Switching it off only hides it: your picks and calendar albums are kept.</span></span><button class="sw" class:on={features.calendar} role="switch" aria-checked={features.calendar} aria-label="Calendar" onclick={toggleCalendar}></button></div>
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
          <div class="row"><span>Setup guide: USB debugging, WhatsApp backup key, first sync</span><a class="btn sm" href="/welcome">Open guide</a></div>
          <div class="row"><span>WhatsApp: backup key and chat matching</span><a class="btn sm" href="/chats">Open Chats</a></div>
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

      {#if updates.possible}
        <section>
          <h2 class="h15">Updates</h2>
          <div class="card">
            <div class="row"><span>Version {o.build.version}<br /><span class="dim t12" aria-live="polite">{updates.state === 'checking' ? 'Checking…' : updates.state === 'available' ? `Version ${updates.info?.version} is available.` : updates.state === 'ready' ? 'Restart to use the new version.' : updates.said || 'Releases are listed at ' + RELEASES}</span></span><button class="btn sm" disabled={updates.state === 'checking' || updates.state === 'installing' || updates.state === 'ready'} onclick={() => updates.check()}>Check for updates</button></div>
            <div class="row"><span>Check automatically<br /><span class="dim t12">At start and once a day. Nothing downloads until you choose Install.</span></span><button class="sw" class:on={updates.auto} role="switch" aria-checked={updates.auto} aria-label="Check for updates automatically" onclick={() => updates.setAuto(!updates.auto)}></button></div>
          </div>
        </section>
      {/if}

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

{#if asking?.name}
  <ConfirmDialog title="Go back to {when(asking.at ?? 0)}?" body="Favorites, albums, trips, chats, names, the trash and app settings return to how they were then. What you changed since is undone. Photos imported since are kept, and no photo file is changed or deleted. {ro?.items ? 'Your library as it is now is backed up first, so you can go back.' : ''}" confirmLabel="Restore this backup" onconfirm={restore} oncancel={() => (asking = null)} />
{:else if asking}
  <ConfirmDialog title="Rebuild the library from your files?" body="Every photo and video in the library folder is read again, which can take a while. Favorites, albums, trips, chats and dates come back from the plain-text export if there is one; names return after the next face scan. No photo file is changed." confirmLabel="Rebuild" onconfirm={restore} oncancel={() => (asking = null)} />
{/if}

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
