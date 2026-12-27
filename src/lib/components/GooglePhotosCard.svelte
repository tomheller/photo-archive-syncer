<script lang="ts">
  import { takeout } from '#lib/takeout.svelte';
  import { jobs } from '#lib/jobs.svelte';
  import { dups } from '#lib/dups.svelte';
  import { fmtBytes } from '#lib/format';
  import Icon from './Icon.svelte';
  import { inTauri } from '#lib/api';

  const n = (v: number) => v.toLocaleString('en');
  const st = $derived(takeout.status);
  const progress = $derived.by(() => {
    if (!takeout.running) return null;
    if (!inTauri) return takeout.fake;
    const j = jobs.current;
    return j?.kind === 'takeout_import' && j.state === 'running' ? { done: j.done, total: j.total } : { done: 0, total: 0 };
  });
  const pendingBytes = $derived(takeout.pending.reduce((a, i) => a + i.size, 0));
  const days = $derived(st?.lastImportAt ? Math.floor((Date.now() / 1000 - st.lastImportAt) / 86400) : null);
  const busy = $derived(takeout.running || jobs.current?.state === 'running');
  const out = $derived(takeout.outcome);

  const inbox = $derived(st?.inbox ?? '~/Takeout inbox');
  const q = (s: string) => `"${s.replace(/(["$`\\])/g, '\\$1')}"`;
  const rcloneCmd = $derived(`rclone copy gdrive:Takeout ${q(inbox)} --include "takeout-*.zip" --min-age 2m`);
  const service = $derived(`[Unit]
Description=Fetch Google Takeout exports

[Service]
Type=oneshot
ExecStart=/usr/bin/rclone copy gdrive:Takeout ${q(inbox)} --include "takeout-*.zip" --min-age 2m`);
  const timer = `[Unit]
Description=Weekly Google Takeout fetch

[Timer]
OnCalendar=weekly
Persistent=true

[Install]
WantedBy=timers.target`;
  let copied = $state('');
  async function copy(id: string, text: string) {
    try { await navigator.clipboard.writeText(text); copied = id; setTimeout(() => (copied = ''), 1500); } catch { /* clipboard unavailable */ }
  }
</script>

<article class="dcard gp">
  <div class="fx ai" style="gap:20px">
    <div class="devic"><svg class="i xl" viewBox="0 0 24 24"><path d="M7 18a4 4 0 0 1-.5-8A6 6 0 0 1 18 9a4.5 4.5 0 0 1 0 9z" /></svg></div>
    <div class="fx col grow" style="gap:3px;min-width:0">
      <h2 class="h20">Google Photos (Pixel)</h2>
      <span class="t12 dim">Inbox <span class="mono">{inbox}</span>{#if days !== null} · Last import {days === 0 ? 'today' : `${days} ${days === 1 ? 'day' : 'days'} ago`}{/if}</span>
      {#if days !== null && days > 100}
        <span class="t12 warn-t fx ai g8"><Icon name="map" />Nothing imported for {days} days. Exports run every two months and the schedule has to be renewed once a year in Google Takeout.</span>
      {/if}
    </div>
    <div class="fx col" style="align-items:flex-end;gap:2px">
      {#if progress}
        <span class="m fx ai g8"><span class="spin"></span>{progress.total ? `Importing ${n(progress.done)} of ${n(progress.total)}` : 'Reading the export…'}</span>
      {:else if takeout.pending.length}
        <span class="m">New export ready</span><span class="t12 dim">{takeout.pending.length} {takeout.pending.length === 1 ? 'file' : 'files'} · {fmtBytes(pendingBytes)}</span>
      {:else if st?.exists}
        <span class="t12 dim">No new exports</span>
      {/if}
    </div>
    {#if takeout.pending.length && !busy}<button class="btn pri lg" onclick={() => takeout.start()}>Import</button>{/if}
    {#if progress}<button class="btn" onclick={() => takeout.cancel()}>Stop</button>{/if}
  </div>

  {#if progress}
    <div class="prog" role="progressbar" aria-label="Import progress" aria-valuenow={progress.total ? Math.round((progress.done / progress.total) * 100) : 0} aria-valuemin="0" aria-valuemax="100"><i style="width:{progress.total ? (progress.done / progress.total) * 100 : 3}%"></i></div>
  {/if}

  {#if takeout.error}<div class="cr err"><Icon name="phone" /><span>{takeout.error}</span></div>{/if}
  {#if st && !st.exists}
    <div class="cr warn"><Icon name="phone" /><span>The inbox folder does not exist yet.</span><button class="btn sm" style="margin-left:auto" onclick={() => takeout.setInbox(st.inbox)}>Create it</button></div>
  {/if}
  {#if takeout.unfinished.length}
    <div class="cr"><span class="spin"></span><span>{takeout.unfinished.map((i) => i.name).join(', ')} {takeout.unfinished.length === 1 ? 'is' : 'are'} still being copied. It is picked up when it stops growing.</span></div>
  {/if}

  {#if out && !progress}
    {#if out.error}
      <div class="cr err"><Icon name="phone" /><span>{out.error}</span></div>
    {:else if out.summary}
      {@const s = out.summary}
      <div class="fx g16" style="padding:12px 0 2px;border-top:1px solid var(--border)">
        <div class="stat"><b>{n(s.newAssets)}</b><span class="t12 dim">new</span></div>
        <div class="stat"><b>{n(s.alreadyInLibrary)}</b><span class="t12 dim">already in library</span></div>
        <div class="stat"><b>{n(s.favorites)}</b><span class="t12 dim">favorites imported</span></div>
        {#if s.skippedRemoved}<div class="stat"><b>{n(s.skippedRemoved)}</b><span class="t12 dim">deleted before, left out</span></div>{/if}
      </div>
      {#if s.failed}<div class="cr warn"><Icon name="phone" /><span>{n(s.failed)} files could not be read. Import again to retry them.</span></div>{/if}
      {#if s.withoutSidecar}<p class="t12 dim">{n(s.withoutSidecar)} files had no info file from Google, so their dates come from the photo itself.</p>{/if}
      <div class="fx ai jb">
        <span class="t12" class:ok-t={!out.cancelled}>{out.cancelled ? 'Stopped. Import again to carry on.' : 'Import finished just now'}</span>
        {#if dups.total > 0}<a class="btn sm" href="/duplicates">Review {n(dups.total)} duplicate {dups.total === 1 ? 'group' : 'groups'}</a>{/if}
      </div>
    {/if}
  {/if}

  <div class="fx ai jb wrap g12">
    <label class="fx ai g8"><button class="sw" class:on={st?.autoImport} role="switch" aria-checked={st?.autoImport ?? false} aria-label="Import new exports automatically" onclick={() => takeout.setAuto(!st?.autoImport)}></button><span>Import new exports automatically</span></label>
    {#if inTauri}<button class="btn sm" onclick={() => takeout.chooseInbox()}>Change inbox folder…</button>{/if}
  </div>

  <details class="guide">
    <summary>How to get exports here automatically</summary>
    <ol>
      <li>Open <b>takeout.google.com</b>, select <b>Google Photos only</b>, choose <b>Export every 2 months for 1 year</b>, and set the destination to <b>Add to Drive</b>. Pick incremental exports if you are offered them. The schedule has to be renewed by hand each year, and Google does not offer monthly.</li>
      <li>Install <b>rclone</b> and run <code>rclone config</code> once to add your Google Drive as a remote called <code>gdrive</code>.</li>
      <li>Test the download. Your photos are only copied out of Drive, nothing is deleted:
        <div class="code"><pre>{rcloneCmd}</pre><button class="btn sm" onclick={() => copy('cmd', rcloneCmd)}>{copied === 'cmd' ? 'Copied' : 'Copy'}</button></div>
      </li>
      <li>Make it weekly with a systemd user timer. Save these as <code>~/.config/systemd/user/takeout-fetch.service</code> and <code>takeout-fetch.timer</code>, then run <code>systemctl --user enable --now takeout-fetch.timer</code>.
        <div class="code"><pre>{service}</pre><button class="btn sm" onclick={() => copy('svc', service)}>{copied === 'svc' ? 'Copied' : 'Copy'}</button></div>
        <div class="code"><pre>{timer}</pre><button class="btn sm" onclick={() => copy('tmr', timer)}>{copied === 'tmr' ? 'Copied' : 'Copy'}</button></div>
      </li>
      <li>This app only reads the inbox, so a zip you download by hand into the same folder works just as well.</li>
    </ol>
    <p class="t12 dim">Photos in the Trash folder of an export are skipped. Edited copies and Pixel motion-photo videos are not linked to their originals; edited copies show up as possible duplicates.</p>
  </details>
</article>

<style>
  .gp { gap: 14px; }
  .mono { font-family: ui-monospace, Menlo, monospace; }
  .stat { display: flex; flex-direction: column; gap: 2px; flex: 1; }
  .stat b { font: 400 24px/1.1 var(--serif); }
  .guide summary { cursor: pointer; color: var(--accent-text); font-weight: 500; }
  .guide ol { margin: 12px 0 8px; padding-left: 20px; display: flex; flex-direction: column; gap: 10px; line-height: 1.5; }
  .guide code { font-family: ui-monospace, Menlo, monospace; background: var(--surface-2); padding: 1px 5px; border-radius: 4px; }
  .code { display: flex; align-items: flex-start; gap: 8px; margin-top: 6px; }
  .code pre { flex: 1; margin: 0; padding: 8px 10px; background: var(--surface-2); border-radius: var(--r-ctl); font: 12px/1.45 ui-monospace, Menlo, monospace; overflow-x: auto; white-space: pre; }
</style>
