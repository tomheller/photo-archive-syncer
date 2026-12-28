<script lang="ts">
  import { updates, RELEASES } from '#lib/updates.svelte';
  const v = $derived(updates.info?.version ?? '');
  const show = $derived(updates.state === 'installing' || updates.state === 'ready' || ((updates.state === 'available' || updates.state === 'failed') && updates.later !== v));
</script>

{#if show}
  <div class="upd" role="status">
    <div class="fx ai g8 wrap">
      {#if updates.state === 'available'}<b>Version {v} is available.</b>
      {:else if updates.state === 'installing'}<span class="spin"></span>Downloading and installing {v}…
      {:else if updates.state === 'ready'}<b>Version {v} is installed.</b> Restart to use it.
      {:else}<b>Version {v} was not installed.</b>{/if}
      <div class="grow"></div>
      {#if updates.state === 'available' || updates.state === 'failed'}
        <button class="btn sm ghost" onclick={() => (updates.later = v)}>Later</button>
        <button class="btn sm pri" onclick={() => updates.install()}>{updates.state === 'failed' ? 'Try again' : 'Install'}</button>
      {:else if updates.state === 'ready'}<button class="btn sm pri" onclick={() => updates.restart()}>Restart now</button>{/if}
    </div>
    {#if updates.error}<div class="t12">{updates.error}{#if updates.state === 'failed'}{' '}<span class="sel">{RELEASES}</span>{/if}</div>{/if}
    {#if updates.state === 'available' && updates.info?.notes}<details><summary class="t12">What changed</summary><pre>{updates.info.notes.replace(/^#+ /gm, "").replaceAll("**", "")}</pre></details>{/if}
  </div>
{/if}

<style>
  .upd { flex: none; padding: 8px 16px; background: var(--accent-soft); border-bottom: 1px solid var(--border); display: flex; flex-direction: column; gap: 4px; }
  summary { cursor: pointer; }
  pre { margin: 6px 0; max-height: 220px; overflow: auto; white-space: pre-wrap; font: inherit; font-size: 12px; }
  .sel { user-select: all; }
</style>
