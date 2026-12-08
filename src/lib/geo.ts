// Country outlines for the map backdrop: Natural Earth (public domain) via the world-atlas TopoJSON, shipped with
// the app so the map works offline. 50 m is used zoomed out, 10 m once you get close.
// Each ring is a Path2D in lon/lat units, so panning and zooming is a canvas transform, not a loop over vertices.
type Box = [number, number, number, number];
export type Land = { bbox: Box; rings: { bbox: Box; path: Path2D }[] }[];

type Topo = { transform: { scale: [number, number]; translate: [number, number] }; arcs: number[][][]; objects: { countries: { geometries: { type: string; arcs: any }[] } } };

function decode(t: Topo): Land {
  const { scale: [kx, ky], translate: [tx, ty] } = t.transform;
  const arcs = t.arcs.map((a) => {
    let x = 0, y = 0;
    return a.map(([dx, dy]) => [(x += dx) * kx + tx, (y += dy) * ky + ty] as [number, number]);
  });
  const ring = (idx: number[]) => {
    const pts: [number, number][] = [];
    for (const i of idx) {
      const a = i < 0 ? [...arcs[~i]].reverse() : arcs[i];
      for (let j = pts.length ? 1 : 0; j < a.length; j++) pts.push(a[j]);
    }
    return pts;
  };
  return t.objects.countries.geometries.map((g) => {
    const polys: number[][][] = g.type === 'Polygon' ? [g.arcs] : g.type === 'MultiPolygon' ? g.arcs : [];
    const rings: Land[number]['rings'] = [];
    const bbox: Box = [180, 90, -180, -90];
    for (const p of polys) for (const r of p) {
      const pts = ring(r), path = new Path2D(), b: Box = [180, 90, -180, -90];
      pts.forEach(([x, y], i) => {
        if (i) path.lineTo(x, y); else path.moveTo(x, y);
        b[0] = Math.min(b[0], x); b[1] = Math.min(b[1], y); b[2] = Math.max(b[2], x); b[3] = Math.max(b[3], y);
      });
      path.closePath();
      rings.push({ bbox: b, path });
      bbox[0] = Math.min(bbox[0], b[0]); bbox[1] = Math.min(bbox[1], b[1]); bbox[2] = Math.max(bbox[2], b[2]); bbox[3] = Math.max(bbox[3], b[3]);
    }
    return { bbox, rings };
  });
}

const cache: Record<string, Promise<Land>> = {};
export const loadLand = (res: '50m' | '10m'): Promise<Land> =>
  (cache[res] ??= fetch(`/geo/countries-${res}.json`).then((r) => r.json()).then(decode));
