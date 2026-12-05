<script lang="ts">
  import { inTauri, thumbUrl } from '#lib/api';
  import { mockItem } from '#lib/mock/library';
  let { id, size = 1024 }: { id: number | null; size?: 256 | 1024 } = $props();
</script>

{#if id === null}
  <i class="ph" style="background:var(--surface-3)"></i>
{:else if inTauri}
  <img src={thumbUrl(id, size)} alt="" loading="lazy" decoding="async" draggable="false" style="position:absolute;inset:0;width:100%;height:100%;object-fit:cover" />
{:else}
  <i class="ph" style="background:{mockItem(id - 1).bg}"></i>
{/if}
