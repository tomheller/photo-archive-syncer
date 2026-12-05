<script lang="ts">
  import Icon from './Icon.svelte';
  import type { MockTile } from '#lib/mock/media';
  let { tile, selected = false, showWa = true }: { tile: MockTile; selected?: boolean; showWa?: boolean } = $props();
  const wa = $derived(tile.wa && showWa);
</script>

<div class="tile" class:wa class:sel={selected} role="button" tabindex="0" aria-label={tile.vid ? 'Video' : 'Photo'}>
  {#if tile.src}
    <img class="ph" src={tile.src} alt="" loading="lazy" decoding="async" style="object-fit:cover;width:100%;height:100%" />
  {:else}
    <i class="ph" style="background: {tile.bg}"></i>
  {/if}
  <span class="tl"></span>
  <span class="tr"><Icon name="heart" /></span>
  <div class="bl">
    {#if wa}<span class="wab" title="WhatsApp"><Icon name="chat" /><u></u></span>{/if}
    {#if tile.fav}<span class="hrt"><Icon name="heart" filled /></span>{/if}
  </div>
  {#if tile.vid}<span class="dur"><Icon name="play" filled />{tile.dur}</span>{/if}
</div>
