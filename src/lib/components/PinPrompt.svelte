<script lang="ts">
  import { onMount } from 'svelte';
  import Icon from './Icon.svelte';
  type Props = { title: string; hint?: string; label?: string; submit: (pin: string) => Promise<void>; oncancel: () => void };
  let { title, hint = '', label = 'Unlock', submit, oncancel }: Props = $props();
  let pin = $state('');
  let err = $state('');
  let busy = $state(false);
  let field: HTMLInputElement;
  onMount(() => field.focus());
  async function go() {
    if (!pin || busy) return;
    busy = true; err = '';
    try { await submit(pin); } catch (e) { err = String(e instanceof Error ? e.message : e); pin = ''; field.focus(); }
    busy = false;
  }
</script>

<svelte:window onkeydown={(e) => { if (e.key === 'Escape') { e.stopPropagation(); oncancel(); } }} />

<div class="veil" style="position:fixed" role="presentation" onclick={(e) => e.target === e.currentTarget && oncancel()}>
  <div class="dlg" role="dialog" aria-modal="true" aria-labelledby="pin-title" tabindex="-1">
  <form onsubmit={(e) => { e.preventDefault(); void go(); }}>
    <h3 id="pin-title" class="fx ai g8"><Icon name="lock" />{title}</h3>
    {#if hint}<p class="dim" style="margin-top:8px">{hint}</p>{/if}
    <input bind:this={field} class="inp" type="password" autocomplete="off" inputmode="numeric" placeholder="PIN" aria-label="PIN" bind:value={pin} style="margin-top:12px;width:100%" />
    {#if err}<p class="t12" role="alert" style="color:var(--danger);margin-top:6px">{err}</p>{/if}
    <div class="acts">
      <button type="button" class="btn" onclick={oncancel}>Cancel</button>
      <button type="submit" class="btn pri" disabled={!pin || busy}>{busy ? 'Checking…' : label}</button>
    </div>
  </form>
  </div>
</div>
