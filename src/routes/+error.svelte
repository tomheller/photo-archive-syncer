<script lang="ts">
  import { page } from '$app/state';
  import Icon from '#lib/components/Icon.svelte';
  import { toasts } from '#lib/toasts.svelte';
  // The reason stays one click away, so a failure can be reported with its message.
  const e = $derived(page.error as (App.Error & { detail?: string }) | null);
  const details = $derived([`${page.status} ${e?.message ?? 'Unknown error'}`, e?.detail ?? ''].filter(Boolean).join('\n'));
  async function copy() {
    try { await navigator.clipboard.writeText(details); toasts.show('Details copied'); } catch { toasts.show('Could not copy. Select the text instead.'); }
  }
</script>

<header class="top"><div class="ttl"><h1 class="h20">Photo Archive</h1></div></header>
<div class="content" style="display:grid;place-items:center">
  <div class="errp" style="max-width:520px;width:100%;padding:24px">
    <div class="ico"><Icon name="warn" size="xl" /></div>
    <h2 class="serif" style="font-size:26px;font-weight:400;margin:4px 0 0">Something went wrong on this page</h2>
    <p class="dim" style="margin:0">Your photos are safe. Nothing was changed or deleted. You can go back to the library and carry on.</p>
    <div class="fx g8" style="margin-top:8px"><a class="btn pri lg" href="/">Back to the library</a><button class="btn lg" onclick={copy}>Copy details</button></div>
    <details style="width:100%;margin-top:16px;text-align:left">
      <summary class="t12 dim" style="cursor:pointer">Technical details</summary>
      <pre class="stack">{details}</pre>
    </details>
  </div>
</div>

<style>
  .ico { width: 56px; height: 56px; border-radius: 50%; background: var(--danger-soft); color: var(--danger); display: grid; place-items: center; }
  .stack { max-height: 240px; overflow: auto; white-space: pre-wrap; margin-top: 8px; }
</style>
