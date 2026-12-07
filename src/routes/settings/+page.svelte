<script lang="ts">
  import { onMount } from 'svelte';
  import Icon from '#lib/components/Icon.svelte';
  import { ui } from '#lib/ui.svelte';
  import { toasts } from '#lib/toasts.svelte';
  import { fmtBytes } from '#lib/format';
  import { inTauri, settingsOverview, backupNow, setLibrary, pickFolder, type SettingsOverview } from '#lib/api';
  import { mockSettings, mockBackup } from '#lib/mock/settings';

  let o = $state<SettingsOverview | null>(null);
  let busy = $state(false);
  const load = async () => { o = await (inTauri ? settingsOverview() : mockSettings()); };
  onMount(() => void load());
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

<style>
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
