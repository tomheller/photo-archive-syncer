<script lang="ts">
  import { inTauri, thumbUrl, type FaceRef } from '#lib/api';
  type Props = { face: FaceRef | null; size?: 256 | 1024; round?: boolean };
  let { face, size = 1024, round = false }: Props = $props();

  // Show a square around the face with some margin: the whole photo is scaled and shifted inside a clipped box.
  const g = $derived.by(() => {
    if (!face) return null;
    const side = Math.max(face.w * face.imgW, face.h * face.imgH) * 1.7;
    const sx = side / face.imgW, sy = side / face.imgH;
    const cx = face.x + face.w / 2, cy = face.y + face.h / 2;
    return { w: 100 / sx, h: 100 / sy, left: (-(cx - sx / 2) / sx) * 100, top: (-(cy - sy / 2) / sy) * 100 };
  });
  const hue = $derived(face ? (face.id * 47) % 360 : 0);
</script>

<div class="fc" class:round>
  {#if g && face}
    {#if inTauri}
      <img src={thumbUrl(face.assetId, size)} alt="" loading="lazy" decoding="async" draggable="false" style="width:{g.w}%;height:{g.h}%;left:{g.left}%;top:{g.top}%" />
    {:else}
      <i class="ph" style="background:radial-gradient(circle at 50% 42%,hsl({hue} 40% 62%) 0 30%,hsl({hue} 30% 30%) 31%)"></i>
    {/if}
  {/if}
</div>

<style>
  .fc { position: relative; width: 100%; aspect-ratio: 1; overflow: hidden; background: var(--surface-3); border-radius: var(--r-tile); }
  .fc.round { border-radius: 50%; }
  img { position: absolute; max-width: none; display: block; user-select: none; }
</style>
