<script lang="ts">
  import Icon from './Icon.svelte';
  import { thumbUrl, type Item } from '#lib/api';
  import { fmtDuration } from '#lib/format';

  type Props = { item?: Item; index: number; x: number; y: number; size: number; selected?: boolean; focused?: boolean; showWa?: boolean };
  let { item, index, x, y, size, selected = false, focused = false, showWa = true }: Props = $props();
  // Chat attribution arrives with M7; the badge is wired for it.
  const wa = $derived(false && showWa);
</script>

<div
  class="tile"
  class:sk={!item}
  class:sel={selected}
  class:wa
  class:focus={focused}
  data-i={index}
  style="position:absolute;left:0;top:0;width:{size}px;height:{size}px;transform:translate({x}px,{y}px)"
  role="gridcell"
  aria-label={item ? (item.kind === 'video' ? 'Video' : 'Photo') : 'Loading'}
  aria-selected={selected}
>
  {#if item}
    {#if item.hasThumb}
      <img class="ph" src={thumbUrl(item.id)} alt="" decoding="async" draggable="false" style="object-fit:cover;width:100%;height:100%" />
    {:else}
      <i class="ph" style="background:{item.bg ?? 'var(--surface-3)'}"></i>
    {/if}
    {#if selected}
      <span class="chk"><Icon name="check" /></span>
    {:else}
      <span class="tl" data-act="select"></span>
    {/if}
    <span class="tr" data-act="favorite" title={item.favorite ? 'Remove from favorites' : 'Add to favorites'}><Icon name="heart" filled={item.favorite} /></span>
    <div class="bl">
      {#if wa}<span class="wab" title="WhatsApp"><Icon name="chat" /><u></u></span>{/if}
      {#if item.favorite}<span class="hrt"><Icon name="heart" filled /></span>{/if}
    </div>
    {#if item.kind === 'video'}<span class="dur"><Icon name="play" filled />{fmtDuration(item.durationMs)}</span>{/if}
  {/if}
</div>
