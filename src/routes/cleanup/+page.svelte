<script lang="ts">
  import Loading from '#lib/components/Loading.svelte';
  import { onMount } from 'svelte';
  import Icon from '#lib/components/Icon.svelte';
  import { cleanup } from '#lib/cleanup.svelte';
  import { dups } from '#lib/dups.svelte';
  import { thumbUrl, inTauri } from '#lib/api';
  import { fmtBytes } from '#lib/format';

  onMount(() => { void cleanup.load(); void dups.load(); });
  const INFO: Record<string, { title: string; text: string }> = {
    screenshots: { title: 'Screenshots', text: 'Screen grabs and very tall images with no camera data.' },
    memes: { title: 'Memes and graphics', text: 'Quote cards, cartoons and colouring pages on a white background.' },
    animated: { title: 'GIFs and stickers', text: 'Short silent clips and sticker images from chats.' },
    black: { title: 'Black frames', text: 'Photos that are almost entirely black, like a shot taken in a pocket.' },
    small: { title: 'Very small images', text: 'Thumbnails and icons under a quarter of a megapixel, with no camera data.' }
  };
  const n = (v: number) => v.toLocaleString('en');
  const exact = $derived(dups.overview?.counts.exact ?? 0);
</script>

<header class="top"><div class="ttl"><h1 class="h20">Clean-up</h1>{#if cleanup.total}<span class="dim t12">{n(cleanup.total)} to look at</span>{/if}</div></header>
<div class="content">
  <div class="cscroll2">
    <p class="dim lead">Things that are probably not photos you want to keep. Nothing is deleted: you choose what goes to Trash, and what to keep, which stops it being suggested again.</p>
    {#if !cleanup.kinds.length}<Loading />{/if}
    <div class="grid">
      {#each cleanup.kinds as k (k.kind)}
        <a class="card cc" class:empty={k.count === 0} href={k.count ? `/cleanup/${k.kind}` : undefined} aria-disabled={k.count === 0}>
          <div class="strip">
            {#each k.sample as id (id)}{#if inTauri}<img src={thumbUrl(id)} alt="" loading="lazy" />{/if}{:else}<span class="faint t12">{k.count ? '' : 'Nothing here'}</span>{/each}
          </div>
          <div class="b">{INFO[k.kind]?.title}</div>
          <div class="dim t12">{INFO[k.kind]?.text}</div>
          <div class="fx ai g8" style="margin-top:6px"><span class="chip">{n(k.count)} {k.count === 1 ? 'item' : 'items'}</span>{#if k.bytes}<span class="dim t12">{fmtBytes(k.bytes)}</span>{/if}</div>
        </a>
      {/each}
      <a class="card cc" href="/duplicates">
        <div class="strip"><Icon name="copy" size="xl" /></div>
        <div class="b">Duplicates</div>
        <div class="dim t12">Exact and near copies of the same photo.</div>
        <div class="fx ai g8" style="margin-top:6px"><span class="chip">{n(exact)} exact</span><span class="dim t12">Review →</span></div>
      </a>
    </div>
  </div>
</div>

<style>
  .cscroll2 { position: absolute; inset: 0; overflow-y: auto; padding: 20px 28px 48px; }
  .lead { margin: 0 0 20px; max-width: 70ch; }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(260px, 1fr)); gap: 16px; }
  .cc { display: flex; flex-direction: column; gap: 4px; padding: 14px; cursor: pointer; }
  .cc:hover { background: var(--surface-2); }
  .cc.empty { opacity: .55; cursor: default; }
  .strip { height: 84px; display: flex; gap: 4px; align-items: center; margin-bottom: 8px; overflow: hidden; border-radius: 6px; color: var(--text-faint); }
  .strip img { height: 84px; width: 84px; object-fit: cover; border-radius: 4px; flex: none; }
  @media (max-width: 760px) { .cscroll2 { padding: 14px 12px 48px; } }
</style>
