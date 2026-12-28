<script lang="ts">
  import { jobs } from '#lib/jobs.svelte';
  const j = $derived(jobs.current);
  const n = (v: number) => v.toLocaleString('en');
</script>

{#if j || jobs.error}
  <div class="tray open" role="status" style="width:340px">
    {#if jobs.error}
      <div class="fx jb ai"><span class="err-t">Import failed</span><button class="btn ghost sm" onclick={() => jobs.dismiss()}>Dismiss</button></div>
      <div class="dim t12">{jobs.error}</div>
    {:else if j?.state === 'running'}
      <div class="fx jb ai"><span class="fx ai g8"><span class="spin"></span>{j.kind === 'face_scan' ? 'Looking for faces' : j.kind === 'dup_scan' ? 'Looking for duplicates' : j.kind === 'device_sync' ? 'Copying from phone' : j.kind === 'restore' ? (j.total ? 'Reading your photos' : 'Restoring your library') : j.kind === 'export' ? 'Making a zip' : j.kind === 'tag_scan' ? 'Tagging photos' : j.kind === 'tags_install' ? 'Downloading the tagging model' : j.kind === 'health_check' ? 'Checking your originals' : j.kind === 'takeout_import' ? 'Importing Google Photos' : 'Importing'}{#if j.total || j.kind !== 'restore'} {n(j.done)} of {n(j.total)}{j.kind === 'tags_install' ? ' MB' : ''}{:else}…{/if}</span><button class="btn ghost sm" onclick={() => jobs.cancel()}>{j.kind === 'face_scan' || j.kind === 'restore' ? 'Stop' : 'Cancel'}</button></div>
      <div class="prog"><i style="width:{j.total ? (j.done / j.total) * 100 : 0}%"></i></div>
    {:else if j}
      {@const s = j.summary}
      <div class="fx jb ai">
        <span class={j.state === 'failed' ? 'err-t' : 'b'}>{j.kind === 'face_scan' ? (j.state === 'done' ? 'Face scan finished' : j.state === 'cancelled' ? 'Face scan stopped (progress is kept)' : 'Face scan failed') : j.kind === 'dup_scan' ? (j.state === 'done' ? 'Duplicate check finished' : j.state === 'cancelled' ? 'Duplicate check stopped' : 'Duplicate check failed') : j.kind === 'takeout_import' ? (j.state === 'done' ? 'Google Photos import finished' : j.state === 'cancelled' ? 'Google Photos import stopped' : 'Google Photos import failed') : j.kind === 'health_check' ? (j.state === 'done' ? 'Check finished' : j.state === 'cancelled' ? 'Check stopped' : 'Check failed') : j.kind === 'tag_scan' ? (j.state === 'done' ? 'Tagging finished' : j.state === 'cancelled' ? 'Tagging stopped (progress is kept)' : 'Tagging failed') : j.kind === 'tags_install' ? (j.state === 'done' ? 'Model installed' : j.state === 'cancelled' ? 'Download stopped' : 'Download failed') : j.kind === 'export' ? (j.state === 'done' ? 'Zip is ready' : j.state === 'cancelled' ? 'Export stopped' : 'Export failed') : j.kind === 'device_sync' ? (j.state === 'done' ? 'Phone sync finished' : j.state === 'cancelled' ? 'Phone sync stopped' : 'Phone sync failed') : j.kind === 'restore' ? (j.state === 'done' ? 'Library restored' : j.state === 'cancelled' ? 'Restore stopped' : 'Restore failed') : j.state === 'done' ? 'Import finished' : j.state === 'cancelled' ? 'Import stopped' : 'Import failed'}</span>
        <button class="btn ghost sm" onclick={() => jobs.dismiss()}>Dismiss</button>
      </div>
      {#if s && j.kind === 'face_scan'}
        <div class="dim t12">{n(s.faces)} {s.faces === 1 ? 'face' : 'faces'} found in {n(s.scanned)} items · <a href="/people" class="acc">See people</a></div>
      {:else if s && j.kind === 'dup_scan'}
        <div class="dim t12">{s.groups ? `${n(s.groups)} ${s.groups === 1 ? 'group' : 'groups'} to review` : 'No duplicates found'}{#if s.groups} · <a href="/duplicates" class="acc">Review</a>{/if}</div>
      {:else if s && j.kind === 'tag_scan'}
        <div class="dim t12">{n(s.tagged)} {s.tagged === 1 ? 'picture' : 'pictures'} looked at{#if s.failed} · {n(s.failed)} couldn't be read{/if}</div>
      {:else if s && j.kind === 'tags_install'}
        {#if j.state === 'done'}<div class="dim t12">Next: <a href="/welcome?step=find" class="acc">look at your pictures</a></div>{/if}
      {:else if s && j.kind === 'health_check'}
        <div class="dim t12">{s.missing + s.changed + s.unreadable ? `${n(s.missing + s.changed + s.unreadable)} to look at` : `All ${n(s.checked)} originals are intact`} · <a href="/settings" class="acc">Details</a></div>
      {:else if s && j.kind === 'restore'}
        {#if j.state === 'cancelled'}<div class="dim t12">{s.mode ? 'You can continue it in' : 'Nothing was changed.'} {#if s.mode}<a href="/settings" class="acc">Settings</a>.{/if}</div>
        {:else}<div class="dim t12">{n(s.added)} {s.added === 1 ? 'photo or video' : 'photos and videos'} added from your files{#if s.missing} · {n(s.missing)} originals missing{/if}{#if s.failed} · {n(s.failed)} couldn't be read{/if}{#if s.peopleWaiting} · names of {n(s.peopleWaiting)} {s.peopleWaiting === 1 ? 'person' : 'people'} return with the next face scan{/if}</div>{/if}
      {:else if s && j.kind === 'export'}
        <div class="dim t12" style="word-break:break-all">{n(s.files)} {s.files === 1 ? 'file' : 'files'}{#if s.missing} · {n(s.missing)} missing{/if}{#if s.path} · {s.path}{/if}</div>
      {:else if s}
        <div class="dim t12">{n(s.newAssets)} new · {n(s.alreadyInLibrary)} already in library{#if s.skippedUnchanged} · {n(s.skippedUnchanged)} unchanged{/if}{#if s.skippedRemoved} · {n(s.skippedRemoved)} deleted before, left out{/if}{#if s.failed} · {n(s.failed)} couldn't be read{/if}</div>
      {:else if j.error}
        <div class="dim t12">{j.error}</div>
      {/if}
    {/if}
  </div>
{/if}
