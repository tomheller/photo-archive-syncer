<script lang="ts">
  import { page } from '$app/state';
  // The default error page hides the reason. This one shows it, so a failure can be reported with its message.
  const e = $derived(page.error as (App.Error & { stack?: string; detail?: string }) | null);
</script>

<div class="content">
  <div class="page-in" style="max-width:640px;margin:12vh auto;padding:0 24px">
    <h2 class="h20">Something went wrong ({page.status})</h2>
    <p class="dim" style="margin:8px 0 16px">{e?.message ?? 'Unknown error'}</p>
    {#if e?.detail}<pre class="det">{e.detail}</pre>{/if}
    <div class="fx g8"><a class="btn" href="/">Back to the library</a><button class="btn" onclick={() => history.back()}>Go back</button></div>
  </div>
</div>

<style>
  .det { max-height: 240px; overflow: auto; padding: 12px; margin: 0 0 16px; border-radius: var(--r-ctl); background: var(--surface-2); font-size: 11px; white-space: pre-wrap; user-select: text; }
</style>
