<script lang="ts">
  // The optional model for tags and content search: download it, then let it look at the pictures. Used in Settings and the guide.
  import { onMount } from 'svelte';
  import { inTauri, isWeb, tagsStatus, tagsInstall, tagsScan, tagsSetAuto, type TagsStatus } from '#lib/api';
  import { mockTags } from '#lib/mock/settings';
  import { jobs } from '#lib/jobs.svelte';

  let tags = $state<TagsStatus | null>(null);
  let error = $state('');
  const n = (v: number) => v.toLocaleString('en');
  const job = $derived(jobs.current);
  const running = $derived(job?.state === 'running');
  const mine = $derived(job?.kind === 'tags_install' || job?.kind === 'tag_scan' ? job : null);
  const load = async () => { if (isWeb) return; try { tags = await (inTauri ? tagsStatus() : Promise.resolve(mockTags())); } catch (e) { error = String(e); } };
  onMount(load);
  const finished = $derived(!!job && job.state !== 'running'); // an import may have tagged or added pictures too
  $effect(() => { if (finished) void load(); });
  async function run(f: () => Promise<unknown>) { error = ''; try { await f(); } catch (e) { error = String(e instanceof Error ? e.message : e); } }
</script>

{#if isWeb}
  <p class="dim t12">Set this up in the app on the computer that holds the library.</p>
{:else if tags}
  <div class="fx col" style="gap:12px" aria-live="polite">
    {#if mine?.state === 'running'}
      <span class="fx ai g8"><span class="spin"></span>{mine.kind === 'tags_install' ? `Downloading: ${n(mine.done)} of ${n(mine.total)} MB` : `Looking at picture ${n(mine.done)} of ${n(mine.total)}`}</span>
      <div class="prog"><i style="width:{mine.total ? (mine.done / mine.total) * 100 : 0}%"></i></div>
      <div class="fx ai g8"><button class="btn" onclick={() => jobs.cancel()}>Stop</button><span class="dim t12">You can leave this page; it carries on.</span></div>
    {:else if !tags.installed}
      <span class="t13">Not installed yet. It is a one-time download of about 155 MB from huggingface.co.</span>
      <div class="fx ai g8 wrap"><button class="btn pri" disabled={running} onclick={() => run(tagsInstall)}>Download model</button>{#if running}<span class="dim t12">Available when the running job is done.</span>{/if}</div>
    {:else}
      <span class="t13"><b style="color:var(--success)">✓ Installed.</b> {n(tags.embedded)} of {n(tags.total)} pictures looked at.</span>
      <label class="fx ai g8 t13"><input type="checkbox" checked={tags.auto} onchange={(e) => { const on = e.currentTarget.checked; void run(async () => { await tagsSetAuto(on); await load(); }); }} /> Look at new pictures after each import</label>
      {#if tags.embedded < tags.total}<div class="fx ai g8 wrap"><button class="btn" disabled={running} onclick={() => run(tagsScan)}>{tags.embedded ? 'Continue tagging' : 'Start tagging'}</button>{#if running}<span class="dim t12">Available when the running job is done.</span>{/if}</div>{/if}
    {/if}
    {#if mine?.state === 'failed' && mine.error}<span class="t12" style="color:var(--danger)" role="alert">{mine.error}</span>{/if}
  </div>
{/if}
{#if error}<p class="t12" style="color:var(--danger);margin:8px 0 0" role="alert">{error}</p>{/if}
