<script lang="ts">
  import { thumbUrl } from '#lib/api';
  type Props = { id: number; hasThumb: boolean; bg?: string; size?: 256 | 1024; fit?: 'cover' | 'contain' };
  let { id, hasThumb, bg, size = 256, fit = 'cover' }: Props = $props();
</script>

{#if hasThumb}
  <img src={thumbUrl(id, size)} alt="" loading="lazy" decoding="async" draggable="false" style="position:absolute;inset:0;width:100%;height:100%;object-fit:{fit}" />
{:else}
  <i class="ph" style="background:{bg ?? 'var(--surface-3)'}"></i>
{/if}
