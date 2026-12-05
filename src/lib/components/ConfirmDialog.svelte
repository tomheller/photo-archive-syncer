<script lang="ts">
  import { onMount } from 'svelte';
  type Props = { title: string; body: string; confirmLabel: string; danger?: boolean; onconfirm: () => void; oncancel: () => void };
  let { title, body, confirmLabel, danger = false, onconfirm, oncancel }: Props = $props();
  let cancelBtn: HTMLButtonElement;
  // Focus lands on Cancel so Enter never destroys anything by accident.
  onMount(() => cancelBtn.focus());
</script>

<svelte:window onkeydown={(e) => { if (e.key === 'Escape') { e.stopPropagation(); oncancel(); } }} />

<div class="veil" style="position:fixed" role="presentation" onclick={(e) => e.target === e.currentTarget && oncancel()}>
  <div class="dlg" role="alertdialog" aria-modal="true" aria-labelledby="dlg-title" aria-describedby="dlg-body">
    <h3 id="dlg-title">{title}</h3>
    <p id="dlg-body" class="dim" style="margin-top:8px">{body}</p>
    <div class="acts">
      <button class="btn" bind:this={cancelBtn} onclick={oncancel}>Cancel</button>
      <button class="btn" class:dng={danger} class:pri={!danger} onclick={onconfirm}>{confirmLabel}</button>
    </div>
  </div>
</div>
