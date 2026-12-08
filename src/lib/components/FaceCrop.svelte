<script lang="ts">
  import { inTauri, thumbUrl, type FaceRef } from '#lib/api';
  type Props = {
    face: FaceRef | null;
    /** Which thumbnail to cut the crop from. */
    size?: 256 | 1024;
    /** Diameter in px; without it the crop fills its container (a square). */
    px?: number;
    shape?: 'round' | 'sq' | 'r6' | 'flat';
    ring?: boolean;
  };
  let { face, size = 256, px, shape = 'round', ring = false }: Props = $props();

  // A square around the face with some margin: the whole photo is scaled and shifted inside a clipped box.
  const g = $derived.by(() => {
    if (!face) return null;
    // Never wider than the photo, and slid back inside it when the face is near an edge, so no empty margin shows.
    const side = Math.min(Math.max(face.w * face.imgW, face.h * face.imgH) * 1.7, face.imgW, face.imgH);
    const sx = side / face.imgW, sy = side / face.imgH;
    const cx = Math.min(1 - sx / 2, Math.max(sx / 2, face.x + face.w / 2)), cy = Math.min(1 - sy / 2, Math.max(sy / 2, face.y + face.h / 2));
    return { w: 100 / sx, h: 100 / sy, left: (-(cx - sx / 2) / sx) * 100, top: (-(cy - sy / 2) / sy) * 100 };
  });
  // Browser-only mock: the design's drawn stand-in face, coloured from the face id.
  const SK = ['#e0b79a', '#c8957a', '#a9714f', '#f0cfb6', '#8c5a3c'], HR = ['#2b1d16', '#6b4423', '#c9a24c', '#161212', '#8a8a8a', '#a0522d'], BD = ['#4a5568', '#6b4a4a', '#3f5a4a', '#5a4a6b', '#7a6a3a'];
  const mock = $derived.by(() => {
    const id = face?.id ?? 0;
    return `--bgc:hsl(${(id * 47) % 360} 24% ${34 + ((id * 7) % 20)}%);--sk:${SK[id % 5]};--hr:${HR[(id >> 1) % 6]};--bd:${BD[(id >> 2) % 5]}`;
  });
  const sizing = $derived(px ? `--fs:${px}px` : 'width:100%;height:auto;aspect-ratio:1');
</script>

<span class="face fc" class:sq={shape === 'sq' || shape === 'r6'} class:r6={shape === 'r6'} class:flat={shape === 'flat'} class:ring class:none={!face} class:real={inTauri && !!face} style="{sizing};{inTauri ? '' : mock}">
  {#if g && face && inTauri}
    <img src={thumbUrl(face.assetId, size)} alt="" loading="lazy" decoding="async" draggable="false" style="width:{g.w}%;height:{g.h}%;left:{g.left}%;top:{g.top}%" />
  {/if}
</span>

<style>
  .fc { display: block; }
  .fc.flat { border-radius: 0; }
  .fc.real { background: var(--surface-3); }
  .fc.real::before, .fc.real::after { display: none; }
  img { position: absolute; max-width: none; display: block; user-select: none; }
</style>
