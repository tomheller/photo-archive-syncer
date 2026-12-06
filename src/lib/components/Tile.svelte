<script lang="ts">
  import Icon from './Icon.svelte';
  import { thumbUrl, type Item } from '#lib/api';
  import { fmtDuration } from '#lib/format';

  type Props = { item?: Item; index: number; x: number; y: number; size: number; selected?: boolean; focused?: boolean; showWa?: boolean };
  let { item, index, x, y, size, selected = false, focused = false, showWa = true }: Props = $props();
  const wa = $derived(!!item?.whatsapp && showWa);
  // An entry that stands for several possible duplicates is drawn as a small pile, with the copy count on it.
  const stack = $derived(item?.stackId != null && (item.stackCount ?? 0) >= 2);
</script>

<div
  class="tw"
  data-i={index}
  style="position:absolute;left:0;top:0;width:{size}px;height:{size}px;transform:translate({x}px,{y}px)"
  role="gridcell"
  aria-selected={selected}
  aria-label={!item ? 'Loading' : stack ? `${item.kind === 'video' ? 'Video' : 'Photo'}, ${item.stackCount} possible duplicates` : item.kind === 'video' ? 'Video' : 'Photo'}
>
  {#if stack}<i class="lay l2"></i><i class="lay l1"></i>{/if}
  <div class="tile fill" class:stk={stack} class:sk={!item} class:sel={selected} class:wa class:focus={focused}>
    {#if item}
      {#if item.hasThumb}
        <img class="ph" src={thumbUrl(item.id)} alt="" decoding="async" draggable="false" style="object-fit:cover;width:100%;height:100%" />
      {:else}
        <i class="ph" style="background:{item.bg ?? 'var(--surface-3)'}"></i>
      {/if}
      {#if item.inferred}<span class="infm" title="Placed in this trip by its date, no location of its own"></span>{/if}
      {#if selected}
        <span class="chk"><Icon name="check" /></span>
      {:else}
        <span class="tl" data-act="select"></span>
      {/if}
      <span class="tr" data-act="favorite" title={item.favorite ? 'Remove from favorites' : 'Add to favorites'}><Icon name="heart" filled={item.favorite} /></span>
      <div class="bl">
        {#if wa}<span class="wab" title={`WhatsApp${item.direction === 'sent' ? ' · sent by me' : item.direction === 'received' ? ' · received' : ''} · ${item.chat ?? 'no chat yet'}`}><Icon name="chat" /><u></u></span>{/if}
        {#if item.favorite}<span class="hrt"><Icon name="heart" filled /></span>{/if}
      </div>
      {#if stack || item.kind === 'video'}
        <div class="br">
          {#if item.kind === 'video'}<span class="dur"><Icon name="play" filled />{fmtDuration(item.durationMs)}</span>{/if}
          {#if stack}
            <button class="stkb" data-act="stack" title="{item.stackCount} possible duplicates. Review them" aria-label="Review {item.stackCount} possible duplicates"><Icon name="copy" />{item.stackCount}</button>
          {/if}
        </div>
      {/if}
    {/if}
  </div>
</div>

<style>
  .tw { contain: layout; }
  .fill { position: relative; width: 100%; height: 100%; aspect-ratio: auto; }
  /* pile: the front card shrinks a little and two cards peek out behind it, up and to the right */
  .tw > .tile.stk { position: absolute; left: 0; bottom: 0; width: calc(100% - 6px); height: calc(100% - 6px); }
  .lay { position: absolute; width: calc(100% - 6px); height: calc(100% - 6px); background: var(--surface-3); border-radius: var(--r-tile); box-shadow: inset 0 0 0 1px var(--border), 0 0 0 1px var(--bg); }
  .lay.l1 { left: 3px; bottom: 3px; background: var(--surface-2); }
  .lay.l2 { left: 6px; bottom: 6px; }
  .br { position: absolute; right: 4px; bottom: 4px; z-index: 3; display: flex; gap: 3px; align-items: center; }
  .br :global(.dur) { position: static; }
  .stkb { display: inline-flex; align-items: center; gap: 3px; height: 18px; padding: 0 6px 0 5px; border-radius: 999px; background: rgba(10,10,10,.72); color: #fff; font-size: 11px; font-weight: 600; border: 1px solid rgba(255,255,255,.28); cursor: pointer; }
  .stkb:hover { background: var(--accent); color: var(--accent-contrast); border-color: transparent; }
  .stkb :global(.i) { width: 11px; height: 11px; }
</style>
